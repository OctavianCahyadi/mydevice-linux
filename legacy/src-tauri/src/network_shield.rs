//! DNS Speed Switcher & Hosts File Shield
//! - Pure-Rust parallel UDP DNS latency benchmark (no `ping.exe` spawning or locale fragility)
//! - Hosts file hijack detector (`local`, `adblock`, `suspicious` redirects & AV/update blocks)
//! - Safe 1-click Admin DNS switching via `netsh` + automatic DNS cache flush

use crate::i18n::{is_en, tr};
use crate::models::{
    ActionResponse, DnsPresetBenchmark, DnsStatusReport, HostsEntry, HostsReport,
    NetworkAdapterDns,
};
use crate::monitor::{check_is_admin, run_hidden_powershell};
use chrono::Local;
use serde::Deserialize;
use std::fs;
use std::net::{IpAddr, UdpSocket};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct DnsPresetDef {
    id: &'static str,
    name: &'static str,
    tagline_id: &'static str,
    tagline_en: &'static str,
    primary: &'static str,
    secondary: &'static str,
}

const DNS_PRESETS: &[DnsPresetDef] = &[
    DnsPresetDef {
        id: "cloudflare",
        name: "Cloudflare Fast",
        tagline_id: "Tercepat di dunia & ramah privasi",
        tagline_en: "World's fastest public DNS & privacy-first",
        primary: "1.1.1.1",
        secondary: "1.0.0.1",
    },
    DnsPresetDef {
        id: "cloudflare_security",
        name: "Cloudflare Malware Shield",
        tagline_id: "Cepat + otomatis blokir situs malware",
        tagline_en: "Fast + automatically blocks malware domains",
        primary: "1.1.1.2",
        secondary: "1.0.0.2",
    },
    DnsPresetDef {
        id: "adguard",
        name: "AdGuard Block Ads",
        tagline_id: "Blokir iklan, tracker & popup di seluruh sistem",
        tagline_en: "System-wide ad, tracker & popup blocking",
        primary: "94.140.14.14",
        secondary: "94.140.15.15",
    },
    DnsPresetDef {
        id: "quad9",
        name: "Quad9 Threat Block",
        tagline_id: "Blokir phishing, ransomware & botnet",
        tagline_en: "Blocks phishing, ransomware & botnets",
        primary: "9.9.9.9",
        secondary: "149.112.112.112",
    },
    DnsPresetDef {
        id: "google",
        name: "Google Public DNS",
        tagline_id: "Stabil global & sangat andal",
        tagline_en: "Globally stable & highly reliable",
        primary: "8.8.8.8",
        secondary: "8.8.4.4",
    },
    DnsPresetDef {
        id: "dhcp",
        name: "Automatic (ISP / DHCP)",
        tagline_id: "Kembalikan DNS bawaan router / ISP",
        tagline_en: "Restore default router / ISP DNS",
        primary: "",
        secondary: "",
    },
];

pub fn resolve_hosts_path() -> PathBuf {
    let sys_root = std::env::var("SystemRoot")
        .or_else(|_| std::env::var("WINDIR"))
        .unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(sys_root.trim_end_matches('\\'))
        .join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts")
}

fn is_loopback_or_sinkhole(ip: &str) -> bool {
    matches!(ip, "127.0.0.1" | "0.0.0.0" | "::1" | "::" | "0:0:0:0:0:0:0:0")
}

fn is_local_dev_domain(domain: &str) -> bool {
    let d = domain.to_ascii_lowercase();
    matches!(
        d.as_str(),
        "localhost"
            | "localhost.localdomain"
            | "local"
            | "broadcasthost"
            | "ip6-localhost"
            | "ip6-loopback"
            | "host.docker.internal"
            | "gateway.docker.internal"
            | "kubernetes.docker.internal"
    ) || d.ends_with(".local")
        || d.ends_with(".localhost")
        || d.ends_with(".test")
        || d.ends_with(".internal")
        || d.ends_with(".lan")
        || d.ends_with(".home.arpa")
}

fn is_sensitive_security_or_banking_domain(domain: &str) -> bool {
    let d = domain.to_ascii_lowercase();
    const SENSITIVE_KEYWORDS: &[&str] = &[
        "windowsupdate",
        "update.microsoft.com",
        "defender",
        "virustotal",
        "malwarebytes",
        "kaspersky",
        "bitdefender",
        "avast",
        "avg.com",
        "eset.com",
        "norton.com",
        "mcafee.com",
        "sophos.com",
        "klikbca",
        "mybca",
        "livin.bankmandiri",
        "livinby",
        "bankmandiri",
        "bri.co.id",
        "bni.co.id",
        "paypal.com",
        "steampowered.com",
        "steamcommunity.com",
        "accounts.google.com",
        "login.microsoftonline.com",
        "github.com",
    ];
    SENSITIVE_KEYWORDS.iter().any(|k| d.contains(k))
}

fn classify_hosts_mapping(ip: &str, domains: &[String]) -> (&'static str, String) {
    if !is_loopback_or_sinkhole(ip) {
        return (
            "suspicious",
            tr(
                "Mengarahkan domain ke alamat IP eksternal/non-lokal (potensi pembajakan/phishing).",
                "Redirects domain(s) to a non-local external IP address (potential hijack/phishing).",
            )
            .to_string(),
        );
    }

    if domains
        .iter()
        .any(|d| is_sensitive_security_or_banking_domain(d))
    {
        return (
            "suspicious",
            tr(
                "Memblokir situs keamanan, antivirus, update Windows, atau layanan penting (ciri khas malware).",
                "Blocks security, antivirus, Windows Update, or critical service domains (common malware tactic).",
            )
            .to_string(),
        );
    }

    if domains.iter().all(|d| is_local_dev_domain(d)) {
        return (
            "local",
            tr(
                "Pemetaan lokal standar / pengembangan lokal (Docker, Laragon, localhost).",
                "Standard local / local development mapping (Docker, Laragon, localhost).",
            )
            .to_string(),
        );
    }

    (
        "adblock",
        tr(
            "Sinkhole lokal (0.0.0.0 / 127.0.0.1) — umumnya dipakai pemblokir iklan atau tracker.",
            "Local sinkhole (0.0.0.0 / 127.0.0.1) — typically used by ad or tracker blockers.",
        )
        .to_string(),
    )
}

pub fn parse_hosts_content(content: &str) -> Vec<HostsEntry> {
    let mut entries = Vec::new();
    // Strip UTF-8 BOM if written by Notepad / PowerShell
    let clean_content = content.strip_prefix('\u{FEFF}').unwrap_or(content);

    for (idx, raw_line) in clean_content.lines().enumerate() {
        let code_part = raw_line.split('#').next().unwrap_or("").trim();
        if code_part.is_empty() {
            continue;
        }
        let mut parts = code_part.split_whitespace();
        let Some(ip_str) = parts.next() else {
            continue;
        };
        if ip_str.parse::<IpAddr>().is_err() {
            continue;
        }
        let domains: Vec<String> = parts.map(|s| s.to_string()).collect();
        if domains.is_empty() {
            continue;
        }

        let (classification, reason) = classify_hosts_mapping(ip_str, &domains);
        entries.push(HostsEntry {
            line_number: idx + 1,
            ip: ip_str.to_string(),
            domains,
            classification: classification.to_string(),
            reason,
        });
    }

    entries
}

pub fn inspect_hosts_file() -> Result<HostsReport, String> {
    let path = resolve_hosts_path();
    let raw_bytes = fs::read(&path).map_err(|e| {
        if is_en() {
            format!("Failed to read Windows hosts file: {}", e)
        } else {
            format!("Gagal membaca file hosts Windows: {}", e)
        }
    })?;
    let content = String::from_utf8_lossy(&raw_bytes);

    let mut entries = parse_hosts_content(&content);
    let mut local_count = 0usize;
    let mut adblock_count = 0usize;
    let mut suspicious_count = 0usize;

    for e in &entries {
        match e.classification.as_str() {
            "suspicious" => suspicious_count += 1,
            "adblock" => adblock_count += 1,
            _ => local_count += 1,
        }
    }

    // Prioritize suspicious entries first so users spot hijacks immediately
    entries.sort_by(|a, b| {
        let rank = |c: &str| match c {
            "suspicious" => 0u8,
            "adblock" => 1u8,
            _ => 2u8,
        };
        rank(&a.classification)
            .cmp(&rank(&b.classification))
            .then_with(|| a.line_number.cmp(&b.line_number))
    });

    let total_entries = entries.len();
    // Cap returned rows at 200 to keep UI snappy on systems with huge StevenBlack adblock hosts files
    entries.truncate(200);

    Ok(HostsReport {
        hosts_path: path.to_string_lossy().to_string(),
        total_entries,
        local_count,
        adblock_count,
        suspicious_count,
        is_admin: check_is_admin(),
        entries,
    })
}

fn flush_dns_quiet() {
    let mut cmd = Command::new("ipconfig");
    cmd.arg("/flushdns");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.output();
}

pub fn clean_suspicious_hosts() -> Result<ActionResponse, String> {
    if !check_is_admin() {
        return Err(tr(
            "Membersihkan file hosts memerlukan hak Administrator. Klik 'Jalankan sebagai Admin' di sidebar terlebih dahulu.",
            "Cleaning the hosts file requires Administrator privileges. Click 'Run as Admin' in the sidebar first.",
        )
        .into());
    }

    let path = resolve_hosts_path();
    let raw_bytes = fs::read(&path).map_err(|e| {
        if is_en() {
            format!("Failed to read hosts file: {}", e)
        } else {
            format!("Gagal membaca file hosts: {}", e)
        }
    })?;
    let content_cow = String::from_utf8_lossy(&raw_bytes);
    let content = content_cow.strip_prefix('\u{FEFF}').unwrap_or(&content_cow);

    let parsed = parse_hosts_content(&content);
    let suspicious_lines: std::collections::HashSet<usize> = parsed
        .iter()
        .filter(|e| e.classification == "suspicious")
        .map(|e| e.line_number)
        .collect();

    if suspicious_lines.is_empty() {
        return Ok(ActionResponse {
            ok: true,
            message: tr(
                "Tidak ada entri mencurigakan di file hosts — tidak ada yang diubah.",
                "No suspicious entries found in hosts file — nothing changed.",
            )
            .into(),
            output: None,
        });
    }

    // Create timestamped backup in %LOCALAPPDATA%\MyDevice\backups
    let backup_dir = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("MyDevice")
        .join("backups");
    let _ = fs::create_dir_all(&backup_dir);
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let backup_path = backup_dir.join(format!("hosts-backup-{}.txt", stamp));
    // Write exact original bytes to backup
    fs::write(&backup_path, &raw_bytes).map_err(|e| {
        if is_en() {
            format!("Failed to create hosts backup before cleaning: {}", e)
        } else {
            format!("Gagal membuat backup file hosts sebelum membersihkan: {}", e)
        }
    })?;

    // Comment out suspicious lines cleanly so restoration is trivial
    let mut new_lines: Vec<String> = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let ln = idx + 1;
        if suspicious_lines.contains(&ln) {
            new_lines.push(format!("# [MyDevice Hosts Shield {}] {}", stamp, line));
        } else {
            new_lines.push(line.to_string());
        }
    }
    let updated = format!("{}\r\n", new_lines.join("\r\n"));

    fs::write(&path, updated).map_err(|e| {
        if is_en() {
            format!(
                "Failed to write hosts file (antivirus may lock hosts): {}",
                e
            )
        } else {
            format!(
                "Gagal menulis file hosts (antivirus mungkin mengunci file hosts): {}",
                e
            )
        }
    })?;

    flush_dns_quiet();

    Ok(ActionResponse {
        ok: true,
        message: if is_en() {
            format!(
                "Neutralized {} suspicious hosts entries & flushed DNS! Backup saved to {}",
                suspicious_lines.len(),
                backup_path.to_string_lossy()
            )
        } else {
            format!(
                "{} entri hosts mencurigakan berhasil dinonaktifkan & DNS di-flush! Backup tersimpan di {}",
                suspicious_lines.len(),
                backup_path.to_string_lossy()
            )
        },
        output: Some(backup_path.to_string_lossy().to_string()),
    })
}

/// Sends a minimal standard RFC 1035 UDP DNS query (`A` record for `example.com`)
/// directly to `<dns_ip>:53` and measures real resolver round-trip time in milliseconds.
fn probe_dns_udp_latency_ms(dns_ip: &str) -> Option<u32> {
    if dns_ip.is_empty() {
        return None;
    }
    // 29-byte DNS query: TXID=0x4D44, RD=1, QDCOUNT=1, QNAME=example.com, QTYPE=A, QCLASS=IN
    const QUERY: [u8; 29] = [
        0x4D, 0x44, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, b'e', b'x',
        b'a', b'm', b'p', b'l', b'e', 0x03, b'c', b'o', b'm', 0x00, 0x00, 0x01, 0x00, 0x01,
    ];

    let target = format!("{}:53", dns_ip);
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(900)))
        .ok()?;
    socket
        .set_write_timeout(Some(Duration::from_millis(900)))
        .ok()?;

    let mut best_ms: Option<u32> = None;
    let mut recv_buf = [0u8; 512];

    for attempt in 0u8..2 {
        // Distinct TXID per attempt so a late response from attempt 0 is never mistaken for attempt 1
        let mut query = QUERY;
        query[1] = 0x44u8.wrapping_add(attempt);
        let start = Instant::now();
        if socket.send_to(&query, &target).is_err() {
            continue;
        }
        if let Ok((n, _)) = socket.recv_from(&mut recv_buf) {
            if n >= 12 && recv_buf[0] == query[0] && recv_buf[1] == query[1] {
                let elapsed = start.elapsed().as_millis().max(1) as u32;
                best_ms = Some(best_ms.map_or(elapsed, |prev| prev.min(elapsed)));
            }
        }
    }

    best_ms
}

pub fn identify_dns_preset(current_dns: &[String], is_dhcp: bool) -> String {
    if is_dhcp || current_dns.is_empty() {
        return "dhcp".to_string();
    }
    let first = current_dns[0].trim();
    for preset in DNS_PRESETS {
        if !preset.primary.is_empty()
            && (first == preset.primary || first == preset.secondary)
        {
            return preset.id.to_string();
        }
    }
    "custom".to_string()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAdapterDns {
    alias: String,
    description: String,
    current_dns: Vec<String>,
    #[serde(default)]
    is_dhcp: bool,
}

fn fetch_active_dns_adapters() -> Vec<NetworkAdapterDns> {
    let script = r#"
$up = @(Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object { $_.Status -eq 'Up' -and $_.InterfaceDescription -notmatch 'Loopback|Pseudo' })
$out = @()
foreach ($a in $up) {
    $dnsObj = Get-DnsClientServerAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue
    $servers = @()
    if ($dnsObj -and $dnsObj.ServerAddresses) {
        $servers = @($dnsObj.ServerAddresses | ForEach-Object { [string]$_ })
    }
    $regPath = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\" + $a.InterfaceGuid
    $staticNs = (Get-ItemProperty -Path $regPath -Name NameServer -ErrorAction SilentlyContinue).NameServer
    $isDhcp = [string]::IsNullOrWhiteSpace([string]$staticNs)
    $out += [PSCustomObject]@{
        alias = [string]$a.Name
        description = [string]$a.InterfaceDescription
        currentDns = $servers
        isDhcp = $isDhcp
    }
}
if ($out.Count -eq 0) { Write-Output "[]" } else { ConvertTo-Json -Compress -InputObject @($out) }
"#;

    let Ok(raw) = run_hidden_powershell(script) else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[]" || trimmed == "null" {
        return Vec::new();
    }
    let parsed: Vec<RawAdapterDns> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).unwrap_or_default()
    } else {
        serde_json::from_str::<RawAdapterDns>(trimmed)
            .map(|single| vec![single])
            .unwrap_or_default()
    };

    parsed
        .into_iter()
        .map(|a| {
            let active_preset_id = identify_dns_preset(&a.current_dns, a.is_dhcp);
            NetworkAdapterDns {
                alias: a.alias,
                description: a.description,
                current_dns: a.current_dns,
                active_preset_id,
            }
        })
        .collect()
}

pub fn get_dns_status_and_benchmark(run_benchmark: bool) -> DnsStatusReport {
    let start = Instant::now();
    let is_admin = check_is_admin();

    let (adapters, latencies) = std::thread::scope(|s| {
        let h_adapters = s.spawn(fetch_active_dns_adapters);
        let h_bench: Vec<_> = DNS_PRESETS
            .iter()
            .map(|p| {
                let ip = p.primary;
                s.spawn(move || {
                    if run_benchmark && !ip.is_empty() {
                        probe_dns_udp_latency_ms(ip)
                    } else {
                        None
                    }
                })
            })
            .collect();

        let adapters = h_adapters.join().unwrap_or_default();
        let latencies: Vec<Option<u32>> = h_bench
            .into_iter()
            .map(|h| h.join().ok().flatten())
            .collect();
        (adapters, latencies)
    });

    let fastest_ms = latencies.iter().flatten().copied().min();
    let en = is_en();

    let presets: Vec<DnsPresetBenchmark> = DNS_PRESETS
        .iter()
        .zip(latencies)
        .map(|(p, lat)| DnsPresetBenchmark {
            id: p.id.to_string(),
            name: p.name.to_string(),
            tagline: if en {
                p.tagline_en.to_string()
            } else {
                p.tagline_id.to_string()
            },
            primary: p.primary.to_string(),
            secondary: p.secondary.to_string(),
            latency_ms: lat,
            is_fastest: fastest_ms.is_some() && lat == fastest_ms,
        })
        .collect();

    DnsStatusReport {
        is_admin,
        elapsed_ms: start.elapsed().as_millis(),
        adapters,
        presets,
    }
}

pub fn is_valid_adapter_alias(alias: &str) -> bool {
    let trimmed = alias.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 128
        && !trimmed
            .chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\'' | '&' | '|' | ';' | '<' | '>'))
}

pub fn apply_dns_preset(interface_alias: &str, preset_id: &str) -> Result<ActionResponse, String> {
    if !check_is_admin() {
        return Err(tr(
            "Mengubah DNS adapter jaringan memerlukan hak Administrator. Klik 'Jalankan sebagai Admin' di sidebar terlebih dahulu.",
            "Changing network adapter DNS requires Administrator privileges. Click 'Run as Admin' in the sidebar first.",
        )
        .into());
    }

    let alias = interface_alias.trim();
    if !is_valid_adapter_alias(alias) {
        return Err(tr("Nama adapter jaringan tidak valid.", "Invalid network adapter name.").into());
    }

    let Some(preset) = DNS_PRESETS.iter().find(|p| p.id == preset_id) else {
        return Err(tr("Preset DNS tidak dikenal.", "Unknown DNS preset.").into());
    };

    if preset.id == "dhcp" {
        let mut cmd = Command::new("netsh");
        cmd.args([
            "interface",
            "ip",
            "set",
            "dns",
            &format!("name={}", alias),
            "source=dhcp",
        ]);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let out = cmd.output().map_err(|e| format!("netsh error: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            return Err(if !err.is_empty() { err } else { stdout });
        }
    } else {
        let mut set_cmd = Command::new("netsh");
        set_cmd.args([
            "interface",
            "ip",
            "set",
            "dns",
            &format!("name={}", alias),
            "source=static",
            &format!("address={}", preset.primary),
            "validate=no",
        ]);
        #[cfg(windows)]
        set_cmd.creation_flags(CREATE_NO_WINDOW);
        let out1 = set_cmd.output().map_err(|e| format!("netsh error: {e}"))?;
        if !out1.status.success() {
            let err = String::from_utf8_lossy(&out1.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out1.stdout).trim().to_string();
            return Err(if !err.is_empty() { err } else { stdout });
        }

        if !preset.secondary.is_empty() {
            let mut add_cmd = Command::new("netsh");
            add_cmd.args([
                "interface",
                "ip",
                "add",
                "dns",
                &format!("name={}", alias),
                &format!("address={}", preset.secondary),
                "index=2",
                "validate=no",
            ]);
            #[cfg(windows)]
            add_cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = add_cmd.output();
        }
    }

    flush_dns_quiet();

    Ok(ActionResponse {
        ok: true,
        message: if is_en() {
            format!(
                "DNS for '{}' switched to {} & DNS cache flushed!",
                alias, preset.name
            )
        } else {
            format!(
                "DNS '{}' berhasil diganti ke {} & cache DNS di-flush!",
                alias, preset.name
            )
        },
        output: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_hosts_entries_into_local_adblock_and_suspicious() {
        let sample = "\u{FEFF}127.0.0.1       localhost\n\
::1             localhost\n\
127.0.0.1       myapp.local host.docker.internal\n\
0.0.0.0         ads.doubleclick.net livingsocial.com\n\
127.0.0.1       virustotal.com\n\
185.220.101.4   mybca.bca.co.id\n";
        let entries = parse_hosts_content(sample);
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[0].classification, "local");
        assert_eq!(entries[1].classification, "local");
        assert_eq!(entries[2].classification, "local");
        assert_eq!(entries[3].classification, "adblock");
        assert_eq!(entries[4].classification, "suspicious");
        assert_eq!(entries[5].classification, "suspicious");
    }

    #[test]
    fn identifies_known_dns_presets_accurately() {
        assert_eq!(identify_dns_preset(&["1.1.1.1".into()], false), "cloudflare");
        assert_eq!(identify_dns_preset(&["1.1.1.2".into()], false), "cloudflare_security");
        assert_eq!(identify_dns_preset(&["94.140.14.14".into()], false), "adguard");
        assert_eq!(identify_dns_preset(&["9.9.9.9".into()], false), "quad9");
        assert_eq!(identify_dns_preset(&["8.8.8.8".into()], false), "google");
        assert_eq!(identify_dns_preset(&["192.168.1.1".into()], true), "dhcp");
        assert_eq!(identify_dns_preset(&[], false), "dhcp");
        assert_eq!(identify_dns_preset(&["192.168.1.1".into()], false), "custom");
    }

    #[test]
    fn validates_adapter_aliases_strictly() {
        assert!(is_valid_adapter_alias("Wi-Fi"));
        assert!(is_valid_adapter_alias("Ethernet 2"));
        assert!(!is_valid_adapter_alias(""));
        assert!(!is_valid_adapter_alias("Wi-Fi & calc"));
        assert!(!is_valid_adapter_alias("Ethernet\";whoami"));
    }
}
