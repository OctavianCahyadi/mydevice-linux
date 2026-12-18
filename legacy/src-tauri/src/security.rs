use crate::i18n::{is_en, tr};
use crate::models::{
    AppBandwidthEntry, FileSecurityReport, FirewallRuleItem, LanDevice, NetworkConnection,
    NetworkDiagnostics, PrivacyAccessEntry, ScheduledTaskItem, SecurityAuditReport,
    SecurityCheckItem, StartupItem, SuspiciousProcess, SystemEventItem, VirusTotalSummary,
};
use crate::monitor::{
    check_is_admin, run_hidden_powershell, run_hidden_powershell_with_stdin, MonitorState,
};
use crate::win_telemetry::get_process_other_io_bytes;
use chrono::{DateTime, Local, TimeZone, Utc};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use sysinfo::ProcessesToUpdate;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use winreg::enums::*;
#[cfg(windows)]
use winreg::RegKey;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn run_security_audit() -> SecurityAuditReport {
    let is_admin = check_is_admin();
    let mut checks: Vec<SecurityCheckItem> = Vec::new();
    let mut score: i32 = 100;

    // Batch all 5 PowerShell-based checks into ONE single PowerShell invocation
    // (cuts 5 separate .NET cold starts down to 1 — ~80% faster and dramatically lower CPU!)
    let batch_script = format!(
        r#"
try {{
    $mp = Get-MpComputerStatus -ErrorAction Stop
    Write-Output ("DEFENDER|OK|" + $mp.AntivirusEnabled + "|" + $mp.RealTimeProtectionEnabled + "|" + $mp.AntivirusSignatureAge + "|" + $mp.AMProductVersion)
}} catch {{
    Write-Output "DEFENDER|ERR"
}}
try {{
    $avs = @(Get-CimInstance -Namespace root\SecurityCenter2 -ClassName AntiVirusProduct -ErrorAction Stop)
    $active3p = @()
    foreach ($av in $avs) {{
        $n = [string]$av.displayName
        $st = [uint32]$av.productState
        $enabled = (($st -band 0x1000) -ne 0)
        if ($enabled -and $n -and $n -notmatch 'Windows Defender|Microsoft Defender') {{
            $active3p += $n
        }}
    }}
    if ($active3p.Count -gt 0) {{
        Write-Output ("AV3P|OK|" + ($active3p -join ", "))
    }} else {{
        Write-Output "AV3P|NONE"
    }}
}} catch {{
    Write-Output "AV3P|ERR"
}}
try {{
    $profiles = Get-NetFirewallProfile -ErrorAction Stop | ForEach-Object {{ $_.Name + "=" + $_.Enabled }}
    Write-Output ("FIREWALL|OK|" + ($profiles -join ";"))
}} catch {{
    Write-Output "FIREWALL|ERR"
}}
if ({check_bl}) {{
    try {{
        $v = Get-BitLockerVolume -MountPoint "C:" -ErrorAction Stop
        Write-Output ("BITLOCKER|OK|" + $v.ProtectionStatus + "|" + $v.VolumeStatus + "|" + $v.EncryptionPercentage)
    }} catch {{
        $res = manage-bde -status C: 2>&1 | Out-String
        if ($res -match "Protection On") {{
            Write-Output "BITLOCKER|OK|On|FullyEncrypted|100"
        }} elseif ($res -match "Protection Off") {{
            $vol = if ($res -match "Fully Encrypted") {{ "EncryptedSuspended" }} else {{ "FullyDecrypted" }}
            Write-Output ("BITLOCKER|OK|Off|" + $vol + "|0")
        }} else {{
            Write-Output "BITLOCKER|NEED_ADMIN"
        }}
    }}
}} else {{
    Write-Output "BITLOCKER|NEED_ADMIN"
}}
try {{
    $hf = Get-HotFix -ErrorAction Stop | Where-Object {{ $_.InstalledOn }} | Sort-Object InstalledOn -Descending | Select-Object -First 1
    if ($hf) {{
        $days = [int]((Get-Date) - $hf.InstalledOn).TotalDays
        Write-Output ("WU|OK|" + $hf.HotFixID + "|" + $hf.InstalledOn.ToString("yyyy-MM-dd") + "|" + $days)
    }} else {{
        Write-Output "WU|NONE"
    }}
}} catch {{
    Write-Output "WU|ERR"
}}
try {{
    $p = Get-MpPreference -ErrorAction Stop
    Write-Output ("CFA|OK|" + $p.EnableControlledFolderAccess)
}} catch {{
    Write-Output "CFA|ERR"
}}
"#,
        check_bl = if is_admin { "$true" } else { "$false" }
    );

    let batch_out = run_hidden_powershell(&batch_script).unwrap_or_default();
    let mut defender_line = String::new();
    let mut av3p_line = String::new();
    let mut firewall_line = String::new();
    let mut bitlocker_line = String::new();
    let mut wu_line = String::new();
    let mut cfa_line = String::new();

    for line in batch_out.lines().map(|l| l.trim()) {
        if let Some(rest) = line.strip_prefix("DEFENDER|") {
            defender_line = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("AV3P|") {
            av3p_line = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("FIREWALL|") {
            firewall_line = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("BITLOCKER|") {
            bitlocker_line = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("WU|") {
            wu_line = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("CFA|") {
            cfa_line = rest.to_string();
        }
    }

    let third_party_av = av3p_line
        .strip_prefix("OK|")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let en = is_en();
    let mut unknown_critical_count = 0u32;
    // 1. Windows Defender / Third-Party Antivirus
    if defender_line.starts_with("OK|") {
        let parts: Vec<&str> = defender_line.split('|').collect();
        let av_on = parts.get(1).copied().unwrap_or("False").eq_ignore_ascii_case("True");
        let rtp_on = parts.get(2).copied().unwrap_or("False").eq_ignore_ascii_case("True");
        let sig_age = parts.get(3).and_then(|s| s.parse::<u32>().ok()).unwrap_or(99);
        let ver = parts.get(4).copied().unwrap_or("-");

        if av_on && rtp_on && sig_age <= 7 {
            checks.push(SecurityCheckItem {
                id: "defender".into(),
                title: "Windows Defender Antivirus".into(),
                status: "ok".into(),
                summary: tr(
                    "Proteksi real-time aktif & definisi terbaru",
                    "Real-time protection active & definitions up to date",
                )
                .into(),
                detail: if en {
                    format!("Engine v{}, virus definition age: {} days.", ver, sig_age)
                } else {
                    format!("Engine v{}, usia definisi virus: {} hari.", ver, sig_age)
                },
            });
        } else if av_on && rtp_on {
            score -= 10;
            checks.push(SecurityCheckItem {
                id: "defender".into(),
                title: "Windows Defender Antivirus".into(),
                status: "warning".into(),
                summary: if en {
                    format!("Active, but definitions are {} days old", sig_age)
                } else {
                    format!("Aktif, tetapi definisi sudah {} hari lalu", sig_age)
                },
                detail: if en {
                    format!("Engine v{}. Updating Windows Defender definitions is recommended.", ver)
                } else {
                    format!("Engine v{}. Disarankan update definisi Windows Defender.", ver)
                },
            });
        } else if let Some(ref av_name) = third_party_av {
            checks.push(SecurityCheckItem {
                id: "defender".into(),
                title: tr("Antivirus & Proteksi Real-Time", "Antivirus & Real-Time Protection").into(),
                status: "ok".into(),
                summary: if en {
                    format!("Protected by {}", av_name)
                } else {
                    format!("Dilindungi oleh {}", av_name)
                },
                detail: tr(
                    "Windows Defender otomatis nonaktif karena antivirus pihak ketiga aktif di Security Center.",
                    "Windows Defender is automatically deferred because a third-party antivirus is active in Security Center.",
                )
                .into(),
            });
        } else {
            score -= 30;
            checks.push(SecurityCheckItem {
                id: "defender".into(),
                title: "Windows Defender Antivirus".into(),
                status: "critical".into(),
                summary: tr(
                    "Real-Time Protection tidak aktif!",
                    "Real-Time Protection is disabled!",
                )
                .into(),
                detail: tr(
                    "Pastikan antivirus aktif atau gunakan antivirus pihak ketiga yang terpercaya.",
                    "Make sure antivirus is enabled or use a trusted third-party antivirus.",
                )
                .into(),
            });
        }
    } else if let Some(ref av_name) = third_party_av {
        checks.push(SecurityCheckItem {
            id: "defender".into(),
            title: tr("Antivirus & Proteksi Real-Time", "Antivirus & Real-Time Protection").into(),
            status: "ok".into(),
            summary: if en {
                format!("Protected by {}", av_name)
            } else {
                format!("Dilindungi oleh {}", av_name)
            },
            detail: tr(
                "Antivirus pihak ketiga terdeteksi aktif melalui Windows Security Center.",
                "Third-party antivirus detected as active via Windows Security Center.",
            )
            .into(),
        });
    } else {
        unknown_critical_count += 1;
        checks.push(SecurityCheckItem {
            id: "defender".into(),
            title: "Windows Defender Antivirus".into(),
            status: "unknown".into(),
            summary: tr(
                "Tidak dapat membaca status Defender",
                "Unable to read Defender status",
            )
            .into(),
            detail: tr(
                "Mungkin antivirus pihak ketiga aktif atau layanan Defender dibatasi.",
                "A third-party antivirus may be active or Defender service is restricted.",
            )
            .into(),
        });
    }

    // 2. Windows Firewall
    if firewall_line.starts_with("OK|") {
        let body = firewall_line.trim_start_matches("OK|");
        let mut disabled = Vec::new();
        let mut enabled = Vec::new();
        for item in body.split(';') {
            if let Some((k, v)) = item.split_once('=') {
                if v.eq_ignore_ascii_case("True") {
                    enabled.push(k.to_string());
                } else {
                    disabled.push(k.to_string());
                }
            }
        }
        if disabled.is_empty() && !enabled.is_empty() {
            checks.push(SecurityCheckItem {
                id: "firewall".into(),
                title: "Windows Defender Firewall".into(),
                status: "ok".into(),
                summary: tr("Semua profil firewall aktif", "All firewall profiles enabled").into(),
                detail: if en {
                    format!("Active profiles: {}", enabled.join(", "))
                } else {
                    format!("Profil aktif: {}", enabled.join(", "))
                },
            });
        } else if !enabled.is_empty() {
            score -= 15;
            checks.push(SecurityCheckItem {
                id: "firewall".into(),
                title: "Windows Defender Firewall".into(),
                status: "warning".into(),
                summary: if en {
                    format!("Disabled profiles: {}", disabled.join(", "))
                } else {
                    format!("Profil nonaktif: {}", disabled.join(", "))
                },
                detail: if en {
                    format!("Enabled: {} | Disabled: {}", enabled.join(", "), disabled.join(", "))
                } else {
                    format!("Aktif: {} | Nonaktif: {}", enabled.join(", "), disabled.join(", "))
                },
            });
        } else {
            score -= 25;
            checks.push(SecurityCheckItem {
                id: "firewall".into(),
                title: "Windows Defender Firewall".into(),
                status: "critical".into(),
                summary: tr(
                    "Firewall nonaktif di semua profil!",
                    "Firewall is disabled on all profiles!",
                )
                .into(),
                detail: tr(
                    "Aktifkan Windows Firewall untuk melindungi port jaringan laptop.",
                    "Enable Windows Firewall to protect your device network ports.",
                )
                .into(),
            });
        }
    } else {
        unknown_critical_count += 1;
        checks.push(SecurityCheckItem {
            id: "firewall".into(),
            title: "Windows Defender Firewall".into(),
            status: "unknown".into(),
            summary: tr("Status firewall tidak dapat dibaca", "Unable to read firewall status").into(),
            detail: tr(
                "Coba jalankan aplikasi sebagai Administrator.",
                "Try running the app as Administrator.",
            )
            .into(),
        });
    }

    // 3. UAC (Pure Registry — checks both EnableLUA and ConsentPromptBehaviorAdmin)
    #[cfg(windows)]
    {
        let uac_key = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System");
        let uac_status = uac_key
            .as_ref()
            .ok()
            .and_then(|k| k.get_value::<u32, _>("EnableLUA").ok());
        let consent_admin: u32 = uac_key
            .as_ref()
            .ok()
            .and_then(|k| k.get_value::<u32, _>("ConsentPromptBehaviorAdmin").ok())
            .unwrap_or(5);
        match uac_status {
            Some(1) if consent_admin == 0 => {
                score -= 10;
                checks.push(SecurityCheckItem {
                    id: "uac".into(),
                    title: "User Account Control (UAC)".into(),
                    status: "warning".into(),
                    summary: tr(
                        "UAC disetel 'Never Notify' (konfirmasi otomatis)",
                        "UAC is set to 'Never Notify' (auto-elevate)",
                    )
                    .into(),
                    detail: tr(
                        "ConsentPromptBehaviorAdmin = 0. Naikkan level UAC di Control Panel agar aplikasi tidak bisa elevasi tanpa konfirmasi.",
                        "ConsentPromptBehaviorAdmin = 0. Raise the UAC slider in Control Panel so apps cannot elevate silently.",
                    )
                    .into(),
                });
            }
            Some(1) => checks.push(SecurityCheckItem {
                id: "uac".into(),
                title: "User Account Control (UAC)".into(),
                status: "ok".into(),
                summary: tr(
                    "UAC aktif melindungi perubahan sistem",
                    "UAC active protecting system changes",
                )
                .into(),
                detail: tr(
                    "EnableLUA = 1. Aplikasi tidak bisa diam-diam mengambil hak Administrator.",
                    "EnableLUA = 1. Apps cannot silently elevate to Administrator privileges.",
                )
                .into(),
            }),
            Some(_) => {
                score -= 20;
                checks.push(SecurityCheckItem {
                    id: "uac".into(),
                    title: "User Account Control (UAC)".into(),
                    status: "critical".into(),
                    summary: tr("UAC dalam kondisi nonaktif!", "UAC is disabled!").into(),
                    detail: tr(
                        "Disarankan mengaktifkan UAC agar program mencurigakan tidak otomatis mendapat akses admin.",
                        "Enable UAC so untrusted programs cannot silently gain Administrator access.",
                    )
                    .into(),
                });
            }
            None => checks.push(SecurityCheckItem {
                id: "uac".into(),
                title: "User Account Control (UAC)".into(),
                status: "unknown".into(),
                summary: tr("Gagal membaca registry UAC", "Failed to read UAC registry").into(),
                detail: tr(
                    "Tidak dapat mengakses HKLM Policies\\System.",
                    "Unable to access HKLM Policies\\System.",
                )
                .into(),
            }),
        }
    }

    // 4. BitLocker
    if bitlocker_line.starts_with("OK|") {
        let parts: Vec<&str> = bitlocker_line.split('|').collect();
        let prot = parts.get(1).copied().unwrap_or("Off");
        let vol = parts.get(2).copied().unwrap_or("-");
        let pct = parts.get(3).copied().unwrap_or("0");
        if prot.eq_ignore_ascii_case("On") || prot == "1" {
            checks.push(SecurityCheckItem {
                id: "bitlocker".into(),
                title: tr("Enkripsi Drive C: (BitLocker)", "Drive C: Encryption (BitLocker)").into(),
                status: "ok".into(),
                summary: if en {
                    format!("Drive C: encrypted ({}%)", pct)
                } else {
                    format!("Drive C: terenkripsi ({}%)", pct)
                },
                detail: if en {
                    format!("Status: {} ({}). Data stays protected if the laptop is lost.", prot, vol)
                } else {
                    format!("Status: {} ({}). Data aman jika laptop hilang.", prot, vol)
                },
            });
        } else {
            score -= 10;
            checks.push(SecurityCheckItem {
                id: "bitlocker".into(),
                title: tr("Enkripsi Drive C: (BitLocker)", "Drive C: Encryption (BitLocker)").into(),
                status: "warning".into(),
                summary: tr("Drive C: belum terenkripsi", "Drive C: is not encrypted").into(),
                detail: if en {
                    format!("Status: {}. Consider enabling Device Encryption / BitLocker.", vol)
                } else {
                    format!("Status: {}. Pertimbangkan mengaktifkan Device Encryption / BitLocker.", vol)
                },
            });
        }
    } else {
        checks.push(SecurityCheckItem {
            id: "bitlocker".into(),
            title: tr("Enkripsi Drive C: (BitLocker)", "Drive C: Encryption (BitLocker)").into(),
            status: "unknown".into(),
            summary: tr(
                "Perlu hak Administrator untuk cek BitLocker",
                "Administrator rights needed to check BitLocker",
            )
            .into(),
            detail: tr(
                "Klik 'Jalankan sebagai Admin' di sidebar untuk memeriksa status enkripsi disk.",
                "Click 'Run as Admin' in the sidebar to inspect disk encryption status.",
            )
            .into(),
        });
    }

    // 5. Windows Update Recency
    if wu_line.starts_with("OK|") {
        let parts: Vec<&str> = wu_line.split('|').collect();
        let kb = parts.get(1).copied().unwrap_or("-");
        let date = parts.get(2).copied().unwrap_or("-");
        let days = parts.get(3).and_then(|d| d.parse::<i64>().ok()).unwrap_or(0);
        if days <= 45 {
            checks.push(SecurityCheckItem {
                id: "windows_update".into(),
                title: "Windows Security Update".into(),
                status: "ok".into(),
                summary: if en {
                    format!("Latest update {} ({} days ago)", kb, days)
                } else {
                    format!("Update terakhir {} ({} hari lalu)", kb, days)
                },
                detail: if en {
                    format!("Patch {} installed on {}.", kb, date)
                } else {
                    format!("Patch {} terpasang pada {}.", kb, date)
                },
            });
        } else {
            score -= 10;
            checks.push(SecurityCheckItem {
                id: "windows_update".into(),
                title: "Windows Security Update".into(),
                status: "warning".into(),
                summary: if en {
                    format!("Last update was {} days ago ({})", days, date)
                } else {
                    format!("Update terakhir sudah {} hari lalu ({})", days, date)
                },
                detail: if en {
                    format!("Last patch: {}. Open Windows Update to check for newer patches.", kb)
                } else {
                    format!("Patch terakhir: {}. Buka Windows Update untuk mengecek patch terbaru.", kb)
                },
            });
        }
    } else {
        checks.push(SecurityCheckItem {
            id: "windows_update".into(),
            title: "Windows Security Update".into(),
            status: "unknown".into(),
            summary: tr("Riwayat patch tidak terbaca", "Patch history unavailable").into(),
            detail: tr(
                "Periksa langsung di menu Settings > Windows Update.",
                "Check directly in Settings > Windows Update.",
            )
            .into(),
        });
    }

    // 6. Windows SmartScreen Filter (Pure Registry — checks Explorer, Group Policy & AppHost)
    #[cfg(windows)]
    {
        let ss_policy_off = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Policies\\Microsoft\\Windows\\System")
            .and_then(|k| k.get_value::<u32, _>("EnableSmartScreen"))
            .map(|v| v == 0)
            .unwrap_or(false);
        let ss_apphost_off = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\AppHost")
            .and_then(|k| k.get_value::<u32, _>("EnableWebContentEvaluation"))
            .map(|v| v == 0)
            .unwrap_or(false);
        let ss = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer")
            .and_then(|k| k.get_value::<String, _>("SmartScreenEnabled"));
        if ss_policy_off || ss_apphost_off || matches!(ss.as_deref(), Ok(v) if v.eq_ignore_ascii_case("Off")) {
            score -= 10;
            checks.push(SecurityCheckItem {
                id: "smartscreen".into(),
                title: "Windows SmartScreen Filter".into(),
                status: "warning".into(),
                summary: tr("SmartScreen dalam kondisi nonaktif", "SmartScreen is disabled").into(),
                detail: tr(
                    "Aktifkan SmartScreen di Windows Security untuk memblokir file unduhan berbahaya.",
                    "Enable SmartScreen in Windows Security to block malicious downloads.",
                )
                .into(),
            });
        } else if let Ok(val) = ss {
            checks.push(SecurityCheckItem {
                id: "smartscreen".into(),
                title: "Windows SmartScreen Filter".into(),
                status: "ok".into(),
                summary: if en {
                    format!("SmartScreen active ({})", val)
                } else {
                    format!("SmartScreen aktif ({})", val)
                },
                detail: tr(
                    "Melindungi sistem dari aplikasi asing dan file unduhan tidak dikenal.",
                    "Protects your system from unrecognized apps and downloaded files.",
                )
                .into(),
            });
        } else {
            checks.push(SecurityCheckItem {
                id: "smartscreen".into(),
                title: "Windows SmartScreen Filter".into(),
                status: "ok".into(),
                summary: tr(
                    "SmartScreen menggunakan pengaturan bawaan Windows",
                    "SmartScreen uses Windows default protection",
                )
                .into(),
                detail: tr(
                    "Tidak ditemukan override yang menonaktifkan SmartScreen.",
                    "No override disabling SmartScreen was found.",
                )
                .into(),
            });
        }
    }

    // 7. Remote Desktop (RDP) Exposure Check (Pure Registry)
    #[cfg(windows)]
    {
        let rdp = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SYSTEM\\CurrentControlSet\\Control\\Terminal Server")
            .and_then(|k| k.get_value::<u32, _>("fDenyTSConnections"));
        match rdp {
            Ok(1) => checks.push(SecurityCheckItem {
                id: "rdp".into(),
                title: "Remote Desktop (RDP) Exposure".into(),
                status: "ok".into(),
                summary: tr(
                    "Remote Desktop nonaktif (port 3389 tertutup)",
                    "Remote Desktop disabled (port 3389 closed)",
                )
                .into(),
                detail: tr(
                    "Mengurangi permukaan serangan jarak jauh pada jaringan publik/Wi-Fi.",
                    "Reduces remote attack surface on public networks and Wi-Fi.",
                )
                .into(),
            }),
            Ok(0) => {
                score -= 10;
                checks.push(SecurityCheckItem {
                    id: "rdp".into(),
                    title: "Remote Desktop (RDP) Exposure".into(),
                    status: "warning".into(),
                    summary: tr(
                        "Remote Desktop aktif — pastikan hanya dipakai jika perlu",
                        "Remote Desktop is enabled — keep on only if needed",
                    )
                    .into(),
                    detail: tr(
                        "Jika tidak menggunakan RDP, nonaktifkan di Settings > System > Remote Desktop.",
                        "If you do not use RDP, disable it in Settings > System > Remote Desktop.",
                    )
                    .into(),
                });
            }
            _ => {}
        }
    }

    // 8. Ransomware Protection (Controlled Folder Access) — always show card even if unreadable
    if let Some(val) = cfa_line.strip_prefix("OK|") {
        let v = val.trim();
        if v == "1" {
            checks.push(SecurityCheckItem {
                id: "ransomware_cfa".into(),
                title: "Ransomware Protection (Controlled Folder)".into(),
                status: "ok".into(),
                summary: tr(
                    "Controlled Folder Access aktif",
                    "Controlled Folder Access enabled",
                )
                .into(),
                detail: tr(
                    "Folder penting (Documents, Pictures, Desktop) terlindungi dari enkripsi aplikasi asing.",
                    "Key folders (Documents, Pictures, Desktop) are protected against unauthorized encryption.",
                )
                .into(),
            });
        } else {
            checks.push(SecurityCheckItem {
                id: "ransomware_cfa".into(),
                title: "Ransomware Protection (Controlled Folder)".into(),
                status: "unknown".into(),
                summary: tr(
                    "Controlled Folder Access belum diaktifkan (opsional)",
                    "Controlled Folder Access is not enabled (optional)",
                )
                .into(),
                detail: tr(
                    "Dapat diaktifkan di Windows Security > Virus & threat protection > Ransomware protection.",
                    "Can be enabled in Windows Security > Virus & threat protection > Ransomware protection.",
                )
                .into(),
            });
        }
    } else {
        checks.push(SecurityCheckItem {
            id: "ransomware_cfa".into(),
            title: "Ransomware Protection (Controlled Folder)".into(),
            status: "unknown".into(),
            summary: tr(
                "Status Controlled Folder Access tidak terbaca (perlu hak Admin / Defender)",
                "Controlled Folder Access status unavailable (requires Admin / Defender)",
            )
            .into(),
            detail: tr(
                "Jalankan sebagai Administrator atau periksa langsung di Windows Security > Ransomware protection.",
                "Run as Administrator or check directly in Windows Security > Ransomware protection.",
            )
            .into(),
        });
    }

    // Never report a misleading 100/100 green score if core Defender & Firewall queries failed
    if unknown_critical_count >= 2 {
        score = score.min(70);
    } else if unknown_critical_count == 1 {
        score = score.min(85);
    }

    SecurityAuditReport {
        score: score.clamp(0, 100) as u8,
        is_admin,
        checked_at: Local::now().format("%H:%M:%S").to_string(),
        checks,
    }
}

fn parse_ps_json_array<T: serde::de::DeserializeOwned>(raw: &str) -> Result<Vec<T>, serde_json::Error> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[]" || trimmed == "null" {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<T>>(trimmed)
    } else {
        serde_json::from_str::<T>(trimmed).map(|single| vec![single])
    }
}

fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().map(|s| s.to_string())
    } else {
        // Strictly ASCII lowercase preserves 1:1 byte lengths even on non-ASCII Unicode paths
        let lower = trimmed.to_ascii_lowercase();
        if let Some(idx) = lower.find(".exe") {
            Some(trimmed[..idx + 4].to_string())
        } else {
            trimmed.split_whitespace().next().map(|s| s.to_string())
        }
    }
}

fn estimate_startup_impact(name: &str, command: &str) -> (String, String) {
    let combined = format!("{} {}", name, command).to_lowercase();
    let heavy_keywords = [
        "discord", "steam", "epicgames", "teams", "onedrive", "spotify", "docker", "adobe",
        "creative cloud", "brave", "chrome", "msedge", "slack", "whatsapp", "telegram", "bluestacks",
        "mumu", "vanguard", "riot", "origin", "ea app", "dropbox", "google drive",
    ];
    if heavy_keywords.iter().any(|k| combined.contains(k)) {
        return (
            "High".into(),
            tr(
                "Aplikasi berat / Electron / sync background",
                "Heavy app / Electron / background sync",
            )
            .into(),
        );
    }

    let medium_keywords = [
        "update", "updater", "helper", "launcher", "tray", "cloud", "antivirus", "security",
        "realtek", "intel", "nvidia", "amd", "synaptics", "logitech", "razer", "corsair",
    ];
    if let Some(exe) = extract_exe_from_command(command) {
        if let Ok(meta) = fs::metadata(&exe) {
            let size_mb = meta.len() as f64 / 1_048_576.0;
            if size_mb >= 40.0 {
                return (
                    "High".into(),
                    if is_en() {
                        format!("Large binary ({:.0} MB)", size_mb)
                    } else {
                        format!("Binary besar ({:.0} MB)", size_mb)
                    },
                );
            }
            if size_mb >= 8.0 {
                return (
                    "Medium".into(),
                    if is_en() {
                        format!("Medium binary ({:.1} MB)", size_mb)
                    } else {
                        format!("Binary menengah ({:.1} MB)", size_mb)
                    },
                );
            }
        }
    }

    if medium_keywords.iter().any(|k| combined.contains(k)) {
        return (
            "Medium".into(),
            tr("Service / updater sistem", "System service / updater").into(),
        );
    }

    ("Low".into(), tr("Utilitas ringan", "Lightweight utility").into())
}

#[cfg(windows)]
fn is_startup_disabled_in_taskmgr(hive: winreg::HKEY, approved_subkey: &str, name: &str) -> bool {
    if let Ok(key) = RegKey::predef(hive).open_subkey(approved_subkey) {
        if let Ok(raw) = key.get_raw_value(name) {
            if let Some(&first) = raw.bytes.first() {
                // Windows Task Manager marks disabled startup entries with an odd first byte (0x03, 0x07, etc.)
                return first % 2 == 1;
            }
        }
    }
    false
}

pub fn list_startup_items() -> Vec<StartupItem> {
    let mut items: Vec<StartupItem> = Vec::new();
    let is_admin = check_is_admin();

    #[cfg(windows)]
    {
        let reg_sources: Vec<(winreg::HKEY, &str, &str, &str, &str, bool)> = vec![
            (
                HKEY_CURRENT_USER,
                "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
                "HKCU\\...\\Run",
                "User",
                true,
            ),
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run",
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
                "HKLM\\...\\Run",
                "Machine",
                is_admin,
            ),
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run32",
                "HKLM\\WOW6432Node\\...\\Run",
                "Machine",
                is_admin,
            ),
        ];

        for (hive, subkey, approved_key, loc_label, scope, can_delete) in reg_sources {
            if let Ok(key) = RegKey::predef(hive).open_subkey(subkey) {
                for (name, val) in key.enum_values().flatten() {
                    if is_startup_disabled_in_taskmgr(hive, approved_key, &name) {
                        continue;
                    }
                    let cmd = val.to_string();
                    let (impact, impact_reason) = estimate_startup_impact(&name, &cmd);
                    let id = format!("REG|{}|{}|{}", scope, subkey, name);
                    items.push(StartupItem {
                        id,
                        name,
                        command: cmd,
                        location: loc_label.to_string(),
                        scope: scope.to_string(),
                        can_delete,
                        impact,
                        impact_reason,
                    });
                }
            }
        }
    }

    let mut folder_sources: Vec<(String, &str, bool)> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        folder_sources.push((
            format!("{}\\Microsoft\\Windows\\Start Menu\\Programs\\Startup", appdata),
            "User Folder",
            true,
        ));
    }
    folder_sources.push((
        "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Startup".to_string(),
        "Common Folder",
        is_admin,
    ));

    for (folder, scope, can_delete) in folder_sources {
        if let Ok(entries) = fs::read_dir(&folder) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let fname = entry.file_name().to_string_lossy().to_string();
                    if fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    #[cfg(windows)]
                    {
                        let hive = if scope == "User Folder" {
                            HKEY_CURRENT_USER
                        } else {
                            HKEY_LOCAL_MACHINE
                        };
                        if is_startup_disabled_in_taskmgr(
                            hive,
                            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder",
                            &fname,
                        ) {
                            continue;
                        }
                    }
                    let full = path.to_string_lossy().to_string();
                    let (impact, impact_reason) = estimate_startup_impact(&fname, &full);
                    items.push(StartupItem {
                        id: format!("FILE|{}", full),
                        name: fname,
                        command: full,
                        location: folder.clone(),
                        scope: scope.to_string(),
                        can_delete,
                        impact,
                        impact_reason,
                    });
                }
            }
        }
    }

    items.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "High" => 0,
            "Medium" => 1,
            _ => 2,
        };
        rank(&a.impact)
            .cmp(&rank(&b.impact))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    items
}

pub fn remove_startup_item(id: &str) -> Result<String, String> {
    if let Some(file_path) = id.strip_prefix("FILE|") {
        let p = Path::new(file_path);
        if !p.exists() {
            return Err(tr("File startup tidak ditemukan.", "Startup file not found.").into());
        }
        crate::storage::delete_to_recycle_bin_safe(p)?;
        return Ok(if is_en() {
            format!("Startup shortcut '{}' moved to Recycle Bin.", file_path)
        } else {
            format!("Startup shortcut '{}' dipindahkan ke Recycle Bin.", file_path)
        });
    }

    #[cfg(windows)]
    if let Some(rest) = id.strip_prefix("REG|") {
        let parts: Vec<&str> = rest.splitn(3, '|').collect();
        if parts.len() != 3 {
            return Err(tr("Format ID startup tidak valid.", "Invalid startup ID format.").into());
        }
        let scope = parts[0];
        let subkey = parts[1];
        let value_name = parts[2];

        let hive = if scope == "User" {
            HKEY_CURRENT_USER
        } else {
            HKEY_LOCAL_MACHINE
        };
        let key = RegKey::predef(hive)
            .open_subkey_with_flags(subkey, KEY_SET_VALUE)
            .map_err(|e| {
                if is_en() {
                    format!(
                        "Failed to open Registry to remove '{}': {}. Run as Administrator for Machine startups.",
                        value_name, e
                    )
                } else {
                    format!(
                        "Gagal membuka Registry untuk menghapus '{}': {}. Jalankan sebagai Administrator jika ini startup Machine.",
                        value_name, e
                    )
                }
            })?;
        key.delete_value(value_name).map_err(|e| {
            if is_en() {
                format!("Failed to delete entry '{}': {e}", value_name)
            } else {
                format!("Gagal menghapus entry '{}': {e}", value_name)
            }
        })?;
        return Ok(if is_en() {
            format!("Startup entry '{}' removed from Registry.", value_name)
        } else {
            format!("Entry startup '{}' berhasil dihapus dari Registry.", value_name)
        });
    }

    Err(tr("Tipe item startup tidak dikenali.", "Unrecognized startup item type.").into())
}

fn split_host_port(addr: &str) -> (String, String) {
    if addr.starts_with('[') {
        if let Some(idx) = addr.rfind("]:") {
            return (addr[..=idx].to_string(), addr[idx + 2..].to_string());
        }
    }
    if let Some(idx) = addr.rfind(':') {
        return (addr[..idx].to_string(), addr[idx + 1..].to_string());
    }
    (addr.to_string(), "-".to_string())
}

fn normalize_tcp_state(raw: &str) -> String {
    let upper = raw.trim().to_uppercase();
    match upper.as_str() {
        "ESTABLISHED" | "TERHUBUNG" | "HERGESTELLT" | "ÉTABLI" | "ETABLI" | "ESTABLECIDO" => {
            "ESTABLISHED".to_string()
        }
        "LISTENING" | "MENDENGARKAN" | "ABHÖREN" | "ABHOREN" | "ÉCOUTE" | "ECOUTE" | "ESCUCHANDO" => {
            "LISTENING".to_string()
        }
        _ => upper,
    }
}

/// Returns true only for public routable internet IP addresses (excludes loopback, link-local,
/// unspecified, and RFC1918 / IPv6 ULA private LAN ranges).
fn is_external_ip(addr: &str) -> bool {
    let clean = addr.trim().trim_start_matches('[').trim_end_matches(']');
    if clean.is_empty() || clean == "*" {
        return false;
    }
    if let Ok(ip) = clean.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                !(v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_multicast())
            }
            std::net::IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                let is_ula = (seg0 & 0xfe00) == 0xfc00;
                let is_link_local = (seg0 & 0xffc0) == 0xfe80;
                !(v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || is_ula
                    || is_link_local)
            }
        }
    } else {
        false
    }
}

pub fn list_network_connections(state: &Mutex<MonitorState>) -> Result<Vec<NetworkConnection>, String> {
    let mut pid_map: HashMap<u32, String> = HashMap::new();
    {
        let mut guard = state
            .lock()
            .map_err(|_| "Gagal mengunci state monitor".to_string())?;
        guard.ensure_initialized();
        guard
            .sys
            .refresh_processes(ProcessesToUpdate::All, true);
        for (pid, proc_) in guard.sys.processes() {
            pid_map.insert(pid.as_u32(), proc_.name().to_string_lossy().to_string());
        }
    }

    let mut cmd = Command::new("netstat");
    cmd.args(["-ano"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Gagal menjalankan netstat: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);

    let mut conns: Vec<NetworkConnection> = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !(trimmed.starts_with("TCP") || trimmed.starts_with("UDP")) {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols[0] == "TCP" && cols.len() >= 5 {
            let (l_host, l_port) = split_host_port(cols[1]);
            let (r_host, r_port) = split_host_port(cols[2]);
            let state_str = normalize_tcp_state(cols[3]);
            let pid = cols[4].parse::<u32>().unwrap_or(0);
            let proc_name = pid_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| if pid == 0 { "System Idle".into() } else { "System".into() });
            conns.push(NetworkConnection {
                protocol: "TCP".into(),
                local_address: l_host,
                local_port: l_port,
                remote_address: r_host,
                remote_port: r_port,
                state: state_str,
                pid,
                process_name: proc_name,
            });
        } else if cols[0] == "UDP" && cols.len() >= 4 {
            let (l_host, l_port) = split_host_port(cols[1]);
            let (r_host, r_port) = split_host_port(cols[2]);
            let pid = cols[3].parse::<u32>().unwrap_or(0);
            let proc_name = pid_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| if pid == 0 { "System Idle".into() } else { "System".into() });
            conns.push(NetworkConnection {
                protocol: "UDP".into(),
                local_address: l_host,
                local_port: l_port,
                remote_address: r_host,
                remote_port: r_port,
                state: "LISTEN/OPEN".into(),
                pid,
                process_name: proc_name,
            });
        }
    }

    conns.sort_by(|a, b| {
        let rank = |s: &str| match s {
            "ESTABLISHED" => 0,
            "LISTENING" => 1,
            "LISTEN/OPEN" => 2,
            _ => 3,
        };
        rank(&a.state)
            .cmp(&rank(&b.state))
            .then_with(|| a.process_name.cmp(&b.process_name))
    });

    Ok(conns)
}

/// Measures per-application live network/socket throughput using Win32 GetProcessIoCounters
/// combined with active TCP/UDP connections, grouped by application name for 1-click Firewall blocking.
pub fn get_app_bandwidth(state: &Mutex<MonitorState>) -> Result<Vec<AppBandwidthEntry>, String> {
    let conns = list_network_connections(state)?;

    // Collect PIDs with active connections (ESTABLISHED TCP or open UDP)
    let mut pid_conns: HashMap<u32, (usize, HashSet<String>)> = HashMap::new();
    for c in &conns {
        if c.pid <= 4 {
            continue;
        }
        let is_active = c.state == "ESTABLISHED" || c.protocol == "UDP";
        if !is_active {
            continue;
        }
        let entry = pid_conns.entry(c.pid).or_insert_with(|| (0, HashSet::new()));
        entry.0 += 1;
        if !c.remote_address.is_empty()
            && c.remote_address != "*"
            && c.remote_address != "0.0.0.0"
            && c.remote_address != "[::]"
            && !c.remote_address.starts_with("127.")
            && c.remote_address != "::1"
            && c.remote_address != "[::1]"
        {
            entry.1.insert(c.remote_address.clone());
        }
    }

    let mut guard = state
        .lock()
        .map_err(|_| "Gagal mengunci state monitor".to_string())?;
    guard.ensure_initialized();

    let elapsed = guard.last_bandwidth_sample.elapsed().as_secs_f64().max(0.5);
    guard.last_bandwidth_sample = std::time::Instant::now();

    let mut grouped: HashMap<String, AppBandwidthEntry> = HashMap::new();
    let mut next_prev_io: HashMap<u32, u64> = HashMap::new();

    // Sample all network-active PIDs + any siblings sharing the same app name (for multi-process browsers)
    let mut active_app_names: HashSet<String> = HashSet::new();
    for pid_u32 in pid_conns.keys() {
        if let Some(p) = guard.sys.process(sysinfo::Pid::from_u32(*pid_u32)) {
            active_app_names.insert(p.name().to_string_lossy().to_lowercase());
        }
    }

    for (pid, proc_) in guard.sys.processes() {
        let pid_u32 = pid.as_u32();
        let name = proc_.name().to_string_lossy().to_string();
        let key = name.to_lowercase();
        let has_conn = pid_conns.contains_key(&pid_u32);
        if !has_conn && !active_app_names.contains(&key) {
            continue;
        }

        let total_other = get_process_other_io_bytes(pid_u32).unwrap_or(0);
        let prev = guard.prev_pid_other_io.get(&pid_u32).copied();
        next_prev_io.insert(pid_u32, total_other);

        let delta_bps = match prev {
            Some(p) => ((total_other.saturating_sub(p) as f64) / elapsed) as u64,
            None => 0,
        };

        let exe_path = proc_
            .exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        let (conn_count, remotes) = pid_conns
            .get(&pid_u32)
            .map(|(cnt, set)| (*cnt, set.clone()))
            .unwrap_or((0, HashSet::new()));

        let entry = grouped.entry(key).or_insert_with(|| AppBandwidthEntry {
            name: name.clone(),
            exe_path: exe_path.clone(),
            pids: Vec::new(),
            active_connections: 0,
            bytes_per_sec: 0,
            total_bytes: 0,
            remote_hosts: Vec::new(),
        });

        entry.pids.push(pid_u32);
        entry.active_connections += conn_count;
        entry.bytes_per_sec = entry.bytes_per_sec.saturating_add(delta_bps);
        entry.total_bytes = entry.total_bytes.saturating_add(total_other);
        if entry.exe_path.is_empty() && !exe_path.is_empty() {
            entry.exe_path = exe_path;
        }
        for host in remotes {
            if entry.remote_hosts.len() < 4 && !entry.remote_hosts.contains(&host) {
                entry.remote_hosts.push(host);
            }
        }
    }

    guard.prev_pid_other_io = next_prev_io;

    let mut list: Vec<AppBandwidthEntry> = grouped.into_values().collect();
    list.sort_by(|a, b| {
        b.bytes_per_sec
            .cmp(&a.bytes_per_sec)
            .then_with(|| b.active_connections.cmp(&a.active_connections))
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });
    Ok(list)
}

/// Scans running processes for risky execution paths (%TEMP%, Downloads, Public) or unsigned executables with external connections.
pub fn scan_suspicious_processes(state: &Mutex<MonitorState>) -> Result<Vec<SuspiciousProcess>, String> {
    let conns = list_network_connections(state)?;
    let external_pids: HashSet<u32> = conns
        .iter()
        .filter(|c| c.state == "ESTABLISHED" && is_external_ip(&c.remote_address))
        .map(|c| c.pid)
        .collect();

    // Deduplicate by exe path while MERGING external connection flags (never drop a PID with external net!)
    let candidates: Vec<(u32, String, String, bool)> = {
        let mut guard = state
            .lock()
            .map_err(|_| "Gagal mengunci state monitor".to_string())?;
        guard.ensure_initialized();
        guard.sys.refresh_processes(ProcessesToUpdate::All, true);

        let mut merged: HashMap<String, (u32, String, String, bool)> = HashMap::new();
        for (pid, proc_) in guard.sys.processes() {
            let Some(exe_os) = proc_.exe() else {
                continue;
            };
            let exe = exe_os.to_string_lossy().to_string();
            if exe.is_empty() {
                continue;
            }
            let pid_u32 = pid.as_u32();
            let name = proc_.name().to_string_lossy().to_string();
            let lower = exe.to_lowercase();
            let is_temp_or_dl = lower.contains("\\appdata\\local\\temp\\")
                || lower.contains("\\windows\\temp\\")
                || lower.contains("\\users\\public\\")
                || lower.contains("\\downloads\\");
            let has_ext = external_pids.contains(&pid_u32);
            if !(is_temp_or_dl || has_ext) {
                continue;
            }
            merged
                .entry(lower)
                .and_modify(|e| {
                    if has_ext && !e.3 {
                        e.0 = pid_u32;
                        e.3 = true;
                    }
                })
                .or_insert((pid_u32, name, exe, has_ext));
        }
        merged.into_values().collect()
    };

    let unique_paths: Vec<String> = candidates.iter().map(|c| c.2.clone()).collect();

    let mut sig_map: HashMap<String, String> = HashMap::new();
    if !unique_paths.is_empty() {
        // Safely pass paths via UTF-8 Base64 stdin (zero injection, full Unicode support, zero deadlock)
        let stdin_payload = unique_paths.join("\n");
        let script = r#"
foreach ($raw in $__md_lines) {
    $p = $raw.Trim()
    if ($p.Length -gt 0) {
        $s = Get-AuthenticodeSignature -LiteralPath $p -ErrorAction SilentlyContinue
        $st = if ($s) { $s.Status.ToString() } else { 'Unknown' }
        Write-Output ($p + '|' + $st)
    }
}
"#;
        if let Ok(out) = run_hidden_powershell_with_stdin(script, &stdin_payload) {
            for line in out.lines() {
                if let Some((p, st)) = line.rsplit_once('|') {
                    sig_map.insert(p.trim().to_lowercase(), st.trim().to_string());
                }
            }
        }
    }

    let mut results: Vec<SuspiciousProcess> = Vec::new();

    for (pid, name, exe, has_ext) in candidates {
        let lower = exe.to_lowercase();
        let sig = sig_map
            .get(&lower)
            .cloned()
            .unwrap_or_else(|| "Unknown".into());
        let mut reasons: Vec<String> = Vec::new();

        if lower.contains("\\appdata\\local\\temp\\") || lower.contains("\\windows\\temp\\") {
            reasons.push(
                tr(
                    "Berjalan dari folder Temp (lokasi umum dropper/skrip sementara)",
                    "Running from Temp folder (common location for temporary scripts/droppers)",
                )
                .into(),
            );
        }
        if lower.contains("\\downloads\\") {
            reasons.push(
                tr(
                    "Berjalan langsung dari folder Downloads",
                    "Running directly from Downloads folder",
                )
                .into(),
            );
        }
        if lower.contains("\\users\\public\\") {
            reasons.push(
                tr(
                    "Berjalan dari folder Users\\Public",
                    "Running from Users\\Public folder",
                )
                .into(),
            );
        }
        let is_unsigned = sig != "Valid" && sig != "Unknown";
        if is_unsigned && has_ext {
            reasons.push(if is_en() {
                format!(
                    "Active external internet connection without a valid digital signature ({})",
                    sig
                )
            } else {
                format!(
                    "Memiliki koneksi internet aktif tanpa tanda tangan digital valid ({})",
                    sig
                )
            });
        } else if is_unsigned && !reasons.is_empty() {
            reasons.push(if is_en() {
                format!("Invalid or missing digital signature ({})", sig)
            } else {
                format!("Tanda tangan digital tidak valid ({})", sig)
            });
        }

        if !reasons.is_empty() {
            let risk_level = if (lower.contains("\\temp\\") || lower.contains("\\public\\"))
                && (is_unsigned || has_ext)
            {
                "high".to_string()
            } else {
                "medium".to_string()
            };
            results.push(SuspiciousProcess {
                pid,
                name,
                exe_path: exe,
                risk_level,
                reasons,
                signature_status: sig,
                has_external_connection: has_ext,
            });
        }
    }

    results.sort_by(|a, b| a.risk_level.cmp(&b.risk_level));
    Ok(results)
}

pub fn list_scheduled_tasks() -> Result<Vec<ScheduledTaskItem>, String> {
    let script = r#"
$tasks = Get-ScheduledTask -ErrorAction SilentlyContinue | Where-Object {
    $_.State -ne 'Disabled' -and $_.TaskPath -notlike '\Microsoft\Windows\*' -and $_.TaskPath -notlike '\Microsoft\Office\*'
} | Select-Object -First 80 | ForEach-Object {
    $act = $_.Actions | Select-Object -First 1
    [PSCustomObject]@{
        name = [string]$_.TaskName
        taskPath = [string]$_.TaskPath
        state = [string]$_.State
        execute = [string]$act.Execute
        arguments = [string]$act.Arguments
        author = [string]$_.Author
    }
}
if ($null -eq $tasks) { Write-Output "[]" } else { ConvertTo-Json -Compress -InputObject @($tasks) }
"#;
    let out = run_hidden_powershell(script)?;
    parse_ps_json_array::<ScheduledTaskItem>(&out)
        .map_err(|e| format!("Gagal mem-parsing Scheduled Tasks: {e}"))
}

fn filetime_to_unix_secs(ft: u64) -> Option<i64> {
    if ft == 0 {
        return None;
    }
    // Windows FILETIME: 100-nanosecond intervals since 1601-01-01
    const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
    let total_secs = ft / 10_000_000;
    if total_secs < EPOCH_DIFF_SECS {
        return None;
    }
    Some((total_secs - EPOCH_DIFF_SECS) as i64)
}

fn filetime_to_local_string(ft: u64) -> String {
    if ft == 0 {
        return tr("Belum pernah", "Never").into();
    }
    let Some(unix_secs) = filetime_to_unix_secs(ft) else {
        return "-".into();
    };
    match Utc.timestamp_opt(unix_secs, 0).single() {
        Some(dt) => {
            let local_dt: DateTime<Local> = dt.into();
            local_dt.format("%Y-%m-%d %H:%M").to_string()
        }
        None => "-".into(),
    }
}

/// Validates whether a CapabilityAccessManager Registry entry is genuinely active right now.
/// Rejects stale Windows Registry entries where LastUsedTimeStop remained 0 after a crash/unclean exit
/// or before the current Windows boot session.
fn is_privacy_entry_truly_active(
    start_ft: u64,
    stop_ft: u64,
    boot_unix_secs: i64,
    require_running_exe: bool,
    app_name_lower: &str,
    decoded_path_lower: &str,
    running_names: &HashSet<String>,
    running_paths: &HashSet<String>,
) -> bool {
    if stop_ft != 0 {
        return false;
    }
    let Some(start_unix) = filetime_to_unix_secs(start_ft) else {
        return false;
    };
    // A session started before the current Windows boot cannot still be active now
    if start_unix < boot_unix_secs.saturating_sub(10) {
        return false;
    }
    if require_running_exe {
        return running_names.contains(app_name_lower) || running_paths.contains(decoded_path_lower);
    }
    // Packaged UWP apps: verify at least one running process belongs to this package or shares its token
    // so crashed UWP apps (Teams/WhatsApp/Camera) don't stay stuck "ACTIVE NOW" until reboot
    let pkg_prefix = decoded_path_lower.split('_').next().unwrap_or(app_name_lower);
    let short_token = pkg_prefix.rsplit('.').next().unwrap_or(pkg_prefix);
    running_paths.iter().any(|p| p.contains(pkg_prefix))
        || running_names
            .iter()
            .any(|n| n.starts_with(short_token) || n.contains(short_token))
}

pub fn list_privacy_access(state: &Mutex<MonitorState>) -> Vec<PrivacyAccessEntry> {
    let mut entries: Vec<(u64, PrivacyAccessEntry)> = Vec::new();

    // Snapshot currently running process names & paths to eliminate stale Registry false positives
    let (running_names, running_paths) = {
        let mut names = HashSet::new();
        let mut paths = HashSet::new();
        if let Ok(mut guard) = state.lock() {
            guard.ensure_initialized();
            // Reuse fresh process snapshot from capture_snapshot (< 3s old) to avoid redundant Watchdog rescans
            if guard.last_process_refresh.elapsed().as_secs() >= 3 {
                guard.sys.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    sysinfo::ProcessRefreshKind::nothing()
                        .with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
                );
                guard.last_process_refresh = std::time::Instant::now();
            }
            for proc_ in guard.sys.processes().values() {
                names.insert(proc_.name().to_string_lossy().to_lowercase());
                if let Some(exe) = proc_.exe() {
                    paths.insert(exe.to_string_lossy().to_lowercase());
                }
            }
        }
        (names, paths)
    };

    let boot_unix_secs = Utc::now().timestamp() - (sysinfo::System::uptime() as i64);

    #[cfg(windows)]
    {
        let devices = [("Camera", "webcam"), ("Microphone", "microphone")];
        for (label, key_name) in devices {
            let base = format!(
                "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\{}",
                key_name
            );
            if let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(&base) {
                // Packaged UWP apps
                for sub_name in root.enum_keys().flatten() {
                    if sub_name.eq_ignore_ascii_case("NonPackaged") {
                        continue;
                    }
                    if let Ok(sub) = root.open_subkey(&sub_name) {
                        let start: u64 = sub.get_value("LastUsedTimeStart").unwrap_or(0);
                        let stop: u64 = sub.get_value("LastUsedTimeStop").unwrap_or(0);
                        if start > 0 {
                            let app_name = sub_name.split('_').next().unwrap_or(&sub_name).to_string();
                            let is_active = is_privacy_entry_truly_active(
                                start,
                                stop,
                                boot_unix_secs,
                                false,
                                &app_name.to_lowercase(),
                                &sub_name.to_lowercase(),
                                &running_names,
                                &running_paths,
                            );
                            entries.push((
                                start,
                                PrivacyAccessEntry {
                                    device: label.into(),
                                    app_name,
                                    app_path: sub_name,
                                    is_active_now: is_active,
                                    last_used_at: filetime_to_local_string(start),
                                },
                            ));
                        }
                    }
                }
                // Desktop Win32 (NonPackaged) apps
                if let Ok(np) = root.open_subkey("NonPackaged") {
                    for sub_name in np.enum_keys().flatten() {
                        if let Ok(sub) = np.open_subkey(&sub_name) {
                            let start: u64 = sub.get_value("LastUsedTimeStart").unwrap_or(0);
                            let stop: u64 = sub.get_value("LastUsedTimeStop").unwrap_or(0);
                            if start > 0 {
                                let decoded_path = sub_name.replace('#', "\\");
                                let app_name = Path::new(&decoded_path)
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| decoded_path.clone());
                                let is_active = is_privacy_entry_truly_active(
                                    start,
                                    stop,
                                    boot_unix_secs,
                                    true,
                                    &app_name.to_lowercase(),
                                    &decoded_path.to_lowercase(),
                                    &running_names,
                                    &running_paths,
                                );
                                entries.push((
                                    start,
                                    PrivacyAccessEntry {
                                        device: label.into(),
                                        app_name,
                                        app_path: decoded_path,
                                        is_active_now: is_active,
                                        last_used_at: filetime_to_local_string(start),
                                    },
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    // Active now first, then newest timestamp
    entries.sort_by(|a, b| {
        b.1.is_active_now
            .cmp(&a.1.is_active_now)
            .then_with(|| b.0.cmp(&a.0))
    });
    entries.into_iter().take(60).map(|(_, e)| e).collect()
}

fn parse_ping_latency_ms(text: &str) -> Option<u32> {
    // Locale-independent parser: matches English ("time=14ms", "time<1ms"),
    // Indonesian ("waktu=14md", "waktu<1md"), German ("Zeit=14ms"), French ("temps=14 ms"), etc.
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' || bytes[i] == b'<' {
            let is_lt = bytes[i] == b'<';
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            let num_start = j;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > num_start {
                let mut u = j;
                while u < bytes.len() && bytes[u] == b' ' {
                    u += 1;
                }
                let rem = &lower[u..];
                if rem.starts_with("ms") || rem.starts_with("md") {
                    if let Ok(val) = lower[num_start..j].parse::<u32>() {
                        return Some(if is_lt && val <= 1 { 1 } else { val });
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn ping_host_ms(host: &str) -> Option<u32> {
    let mut cmd = Command::new("ping");
    cmd.args(["-n", "1", "-w", "1500", host]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    parse_ping_latency_ms(&text)
}

pub fn get_network_diagnostics() -> NetworkDiagnostics {
    let mut wifi_connected = false;
    let mut ssid = String::new();
    let mut signal_percent: Option<u8> = None;
    let mut radio_type = String::new();
    let mut rx_mbps = String::new();
    let mut tx_mbps = String::new();

    let mut wlan_cmd = Command::new("netsh");
    wlan_cmd.args(["wlan", "show", "interfaces"]);
    #[cfg(windows)]
    wlan_cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(out) = wlan_cmd.output() {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_lowercase();
                let val = v.trim().to_string();
                let val_low = val.to_lowercase();
                if matches!(key.as_str(), "state" | "status" | "keadaan" | "état" | "estado" | "zustand") {
                    if (val_low.contains("connected")
                        || val_low.contains("terhubung")
                        || val_low.contains("verbunden")
                        || val_low.contains("connecté")
                        || val_low.contains("conectado"))
                        && !(val_low.contains("disconnected")
                            || val_low.contains("terputus")
                            || val_low.contains("tidak terhubung")
                            || val_low.contains("getrennt")
                            || val_low.contains("déconnecté")
                            || val_low.contains("desconectado"))
                    {
                        wifi_connected = true;
                    }
                } else if key == "ssid" && ssid.is_empty() && !val.is_empty() {
                    ssid = val;
                } else if matches!(key.as_str(), "signal" | "sinyal" | "señal" | "stärke") {
                    signal_percent = val.trim_end_matches('%').trim().parse::<u8>().ok();
                } else if key.contains("radio") || key.contains("tipe radio") || key.contains("jenis radio") {
                    radio_type = val;
                } else if key.starts_with("receive rate") || key.contains("kecepatan terima") || key.contains("empfangsrate") {
                    rx_mbps = format!("{} Mbps", val);
                } else if key.starts_with("transmit rate") || key.contains("kecepatan kirim") || key.contains("übertragungsrate") {
                    tx_mbps = format!("{} Mbps", val);
                }
            }
        }
        // Fallback: if SSID + signal were parsed even on an unknown locale's State label, treat as connected
        if !wifi_connected && !ssid.is_empty() && signal_percent.is_some() {
            wifi_connected = true;
        }
    }

    let gw_script = r#"
$cfg = Get-NetIPConfiguration -ErrorAction SilentlyContinue | Where-Object { $_.IPv4DefaultGateway -ne $null } | Select-Object -First 1
$gw = if ($cfg) { [string]$cfg.IPv4DefaultGateway.NextHop } else { "-" }
$dns = if ($cfg) { ($cfg.DNSServer.ServerAddresses | Where-Object { $_ -match '^\d+\.' } | Select-Object -Unique) -join "," } else { "" }
Write-Output "$gw|$dns"
"#;
    let mut gateway = "-".to_string();
    let mut dns_servers: Vec<String> = Vec::new();
    if let Ok(out) = run_hidden_powershell(gw_script) {
        if let Some((g, d)) = out.trim().split_once('|') {
            if !g.is_empty() {
                gateway = g.to_string();
            }
            dns_servers = d
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }

    let ping_cloudflare_ms = ping_host_ms("1.1.1.1");
    let ping_google_ms = ping_host_ms("8.8.8.8");

    NetworkDiagnostics {
        wifi_connected,
        ssid,
        signal_percent,
        radio_type,
        rx_mbps,
        tx_mbps,
        gateway,
        dns_servers,
        ping_cloudflare_ms,
        ping_google_ms,
    }
}

pub fn list_system_events() -> Result<Vec<SystemEventItem>, String> {
    let script = r#"
$events = Get-WinEvent -FilterHashtable @{ LogName='System','Application'; Level=1,2 } -MaxEvents 25 -ErrorAction SilentlyContinue | ForEach-Object {
    $msg = if ($_.Message) { ($_.Message -replace '\r?\n', ' ').Trim() } else { "" }
    [PSCustomObject]@{
        time = $_.TimeCreated.ToString("yyyy-MM-dd HH:mm:ss")
        logName = [string]$_.LogName
        level = if ($_.Level -eq 1) { "Critical" } else { "Error" }
        provider = [string]$_.ProviderName
        eventId = [uint32]$_.Id
        message = $msg
    }
}
if ($null -eq $events) { Write-Output "[]" } else { ConvertTo-Json -Compress -InputObject @($events) }
"#;
    let out = run_hidden_powershell(script)?;
    let mut items = parse_ps_json_array::<SystemEventItem>(&out)
        .map_err(|e| format!("Gagal membaca Event Log Windows: {e}"))?;
    // Safely truncate on Unicode scalar boundaries in Rust (never splits UTF-16 surrogate pairs)
    for ev in &mut items {
        if ev.message.is_empty() {
            ev.message = tr("(Tidak ada detail)", "(No details)").into();
        } else if ev.message.chars().count() > 220 {
            let trunc: String = ev.message.chars().take(220).collect();
            ev.message = format!("{}...", trunc);
        }
    }
    Ok(items)
}

pub async fn inspect_file_security(
    path_str: String,
    vt_api_key: Option<String>,
) -> Result<FileSecurityReport, String> {
    let path_clone = path_str.trim().trim_matches('"').to_string();
    let base_report = tauri::async_runtime::spawn_blocking(move || -> Result<FileSecurityReport, String> {
        let p = Path::new(&path_clone);
        if !p.exists() || !p.is_file() {
            return Err(if is_en() {
                format!("File not found: {}", path_clone)
            } else {
                format!("File tidak ditemukan: {}", path_clone)
            });
        }
        let meta = fs::metadata(p).map_err(|e| {
            if is_en() {
                format!("Failed to read file metadata: {e}")
            } else {
                format!("Gagal membaca metadata file: {e}")
            }
        })?;
        let size_bytes = meta.len();
        let file_name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path_clone.clone());

        let mut file = File::open(p).map_err(|e| {
            if is_en() {
                format!("Failed to open file: {e}")
            } else {
                format!("Gagal membuka file: {e}")
            }
        })?;
        let mut md5_h = Md5::new();
        let mut sha1_h = Sha1::new();
        let mut sha256_h = Sha256::new();
        let mut blake3_h = blake3::Hasher::new();

        let mut buf = vec![0u8; 65536];
        loop {
            let n = file.read(&mut buf).map_err(|e| {
                if is_en() {
                    format!("Failed to read file: {e}")
                } else {
                    format!("Gagal membaca file: {e}")
                }
            })?;
            if n == 0 {
                break;
            }
            let chunk = &buf[..n];
            md5_h.update(chunk);
            sha1_h.update(chunk);
            sha256_h.update(chunk);
            blake3_h.update(chunk);
        }

        let md5 = hex::encode(md5_h.finalize());
        let sha1 = hex::encode(sha1_h.finalize());
        let sha256 = hex::encode(sha256_h.finalize());
        let blake3 = blake3_h.finalize().to_hex().to_string();

        let sig_script = r#"
$p = $__md_payload.Trim()
if ($p.Length -gt 0) {
    $s = Get-AuthenticodeSignature -LiteralPath $p -ErrorAction SilentlyContinue
    if ($s) { Write-Output ($s.Status.ToString() + '|' + ($s.SignerCertificate.Subject)) }
}
"#;
        let (signature_status, signer) = match run_hidden_powershell_with_stdin(sig_script, &path_clone) {
            Ok(out) if !out.is_empty() => {
                let mut parts = out.splitn(2, '|');
                let st = parts.next().unwrap_or("Unknown").trim().to_string();
                let sg = parts.next().unwrap_or("").trim().to_string();
                (
                    st,
                    if sg.is_empty() {
                        tr("Tidak ada tanda tangan digital", "No digital signature").to_string()
                    } else {
                        sg
                    },
                )
            }
            _ => (
                "Unknown".to_string(),
                tr("Tidak dapat diverifikasi", "Unable to verify").to_string(),
            ),
        };

        let virustotal_url = format!("https://www.virustotal.com/gui/file/{}", sha256);

        Ok(FileSecurityReport {
            path: path_clone,
            file_name,
            size_bytes,
            md5,
            sha1,
            sha256,
            blake3,
            signature_status,
            signer,
            virustotal_url,
            vt_result: None,
        })
    })
    .await
    .map_err(|e| format!("Task gagal: {e}"))??;

    let mut report = base_report;

    if let Some(key) = vt_api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        let url = format!("https://www.virustotal.com/api/v3/files/{}", report.sha256);
        let client = reqwest::Client::builder()
            .https_only(true)
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        match client.get(&url).header("x-apikey", key).send().await {
            Ok(resp) => {
                let status = resp.status().as_u16();
                if status == 200 {
                    if let Ok(json) = resp.json::<serde_json::Value>().await {
                        let stats = &json["data"]["attributes"]["last_analysis_stats"];
                        let malicious = stats["malicious"].as_u64().unwrap_or(0);
                        let suspicious = stats["suspicious"].as_u64().unwrap_or(0);
                        let harmless = stats["harmless"].as_u64().unwrap_or(0);
                        let undetected = stats["undetected"].as_u64().unwrap_or(0);
                        report.vt_result = Some(VirusTotalSummary {
                            found: true,
                            malicious,
                            suspicious,
                            harmless,
                            undetected,
                            message: if malicious > 0 {
                                if is_en() {
                                    format!("WARNING: {} engines flagged this file as malicious!", malicious)
                                } else {
                                    format!("PERINGATAN: {} engine mendeteksi berbahaya!", malicious)
                                }
                            } else if suspicious > 0 {
                                if is_en() {
                                    format!("{} engines flagged this file as suspicious.", suspicious)
                                } else {
                                    format!("{} engine menandai mencurigakan.", suspicious)
                                }
                            } else {
                                tr(
                                    "Bersih — tidak ada engine yang mendeteksi ancaman.",
                                    "Clean — no engines detected any threats.",
                                )
                                .into()
                            },
                        });
                    }
                } else if status == 404 {
                    report.vt_result = Some(VirusTotalSummary {
                        found: false,
                        malicious: 0,
                        suspicious: 0,
                        harmless: 0,
                        undetected: 0,
                        message: tr(
                            "Hash file belum pernah tercatat di database VirusTotal.",
                            "File hash is not yet recorded in the VirusTotal database.",
                        )
                        .into(),
                    });
                } else {
                    report.vt_result = Some(VirusTotalSummary {
                        found: false,
                        malicious: 0,
                        suspicious: 0,
                        harmless: 0,
                        undetected: 0,
                        message: if is_en() {
                            format!("VirusTotal API returned HTTP {}. Please check your API key.", status)
                        } else {
                            format!("VirusTotal API mengembalikan status HTTP {}. Periksa API key Anda.", status)
                        },
                    });
                }
            }
            Err(e) => {
                report.vt_result = Some(VirusTotalSummary {
                    found: false,
                    malicious: 0,
                    suspicious: 0,
                    harmless: 0,
                    undetected: 0,
                    message: if is_en() {
                        format!("Failed to contact VirusTotal: {}", e)
                    } else {
                        format!("Gagal menghubungi VirusTotal: {}", e)
                    },
                });
            }
        }
    }

    Ok(report)
}

pub fn list_firewall_blocks() -> Result<Vec<FirewallRuleItem>, String> {
    let script = r#"
$rules = Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like 'MyDevice Block - *' } | ForEach-Object {
    $af = $_ | Get-NetFirewallApplicationFilter -ErrorAction SilentlyContinue
    [PSCustomObject]@{
        displayName = [string]$_.DisplayName
        program = [string]$af.Program
        direction = [string]$_.Direction
        enabled = ($_.Enabled -eq 'True' -or $_.Enabled -eq 1)
    }
}
if ($null -eq $rules) { Write-Output "[]" } else { ConvertTo-Json -Compress -InputObject @($rules) }
"#;
    let out = run_hidden_powershell(script)?;
    parse_ps_json_array::<FirewallRuleItem>(&out)
        .map_err(|e| format!("Gagal membaca daftar rule Firewall: {e}"))
}

/// Prevents users from accidentally breaking Windows networking, Defender, or Windows Update via Firewall rules.
fn is_protected_firewall_target(exe_path: &Path) -> bool {
    let fname = exe_path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let protected_bins = [
        "svchost.exe",
        "lsass.exe",
        "csrss.exe",
        "wininit.exe",
        "services.exe",
        "smss.exe",
        "msmpeng.exe",
        "nissrv.exe",
        "securityhealthservice.exe",
        "explorer.exe",
        "dwm.exe",
        "tiworker.exe",
        "trustedinstaller.exe",
        "wuauclt.exe",
        "spoolsv.exe",
        "system",
    ];
    protected_bins.contains(&fname.as_str())
}

pub fn block_app_firewall(exe_path: &str) -> Result<String, String> {
    if !check_is_admin() {
        return Err(tr(
            "Memblokir aplikasi lewat Windows Firewall memerlukan hak Administrator. Klik 'Jalankan sebagai Admin' di sidebar terlebih dahulu.",
            "Blocking apps via Windows Firewall requires Administrator privileges. Click 'Run as Admin' in the sidebar first.",
        )
        .into());
    }
    let trimmed = exe_path.trim().trim_matches('"').trim();
    let p = Path::new(trimmed);
    if !p.exists() || !p.is_file() {
        return Err(if is_en() {
            format!("Executable file not found: {}", trimmed)
        } else {
            format!("File executable tidak ditemukan: {}", trimmed)
        });
    }
    let is_exe = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !is_exe {
        return Err(tr(
            "Hanya file aplikasi .exe yang dapat diblokir melalui Windows Firewall.",
            "Only .exe executable files can be blocked via Windows Firewall.",
        )
        .into());
    }
    if is_protected_firewall_target(p) {
        return Err(tr(
            "Proses sistem kritis Windows dilindungi dan tidak dapat diblokir demi stabilitas jaringan & Defender.",
            "Critical Windows system processes are protected and cannot be blocked to keep networking & Defender stable.",
        )
        .into());
    }
    let app_name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "App".into());

    // Include a short 4-hex path hash so binaries sharing the same filename in different folders don't collide
    let path_hash = &blake3::hash(trimmed.to_lowercase().as_bytes()).to_hex()[..4];
    let payload = format!("{}\n{}", trimmed, path_hash);

    let script = r#"
$p = if ($__md_lines.Count -ge 1) { $__md_lines[0].Trim() } else { '' }
$h = if ($__md_lines.Count -ge 2) { $__md_lines[1].Trim() } else { '' }
if ($p.Length -eq 0) { throw "Path kosong" }
$name = [System.IO.Path]::GetFileName($p)
$suffix = if ($h.Length -gt 0) { " [$h]" } else { '' }
$ruleOut = "MyDevice Block - $name$suffix (Outbound)"
$ruleIn  = "MyDevice Block - $name$suffix (Inbound)"
Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq $ruleOut -or $_.DisplayName -eq $ruleIn } | Remove-NetFirewallRule -ErrorAction SilentlyContinue | Out-Null
New-NetFirewallRule -DisplayName $ruleOut -Direction Outbound -Program $p -Action Block -Profile Any -ErrorAction Stop | Out-Null
New-NetFirewallRule -DisplayName $ruleIn  -Direction Inbound  -Program $p -Action Block -Profile Any -ErrorAction Stop | Out-Null
Write-Output "OK"
"#;
    run_hidden_powershell_with_stdin(script, &payload)?;
    Ok(if is_en() {
        format!("Internet access for '{}' blocked via Windows Firewall.", app_name)
    } else {
        format!(
            "Akses internet untuk '{}' berhasil diblokir via Windows Firewall.",
            app_name
        )
    })
}

pub fn unblock_app_firewall(display_name: &str) -> Result<String, String> {
    if !check_is_admin() {
        return Err(tr(
            "Membuka blokir Windows Firewall memerlukan hak Administrator.",
            "Removing Windows Firewall blocks requires Administrator privileges.",
        )
        .into());
    }
    let trimmed = display_name.trim();
    if !trimmed.starts_with("MyDevice Block - ") {
        return Err(tr(
            "Hanya rule yang dibuat oleh MyDevice yang dapat dihapus dari sini.",
            "Only firewall rules created by MyDevice can be removed here.",
        )
        .into());
    }
    // Exact string comparison (-eq) prevents PowerShell wildcard injection (*, ?, [...]) in Remove-NetFirewallRule
    let script = r#"
$dn = $__md_payload.Trim()
$matched = @(Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq $dn })
if ($matched.Count -eq 0) { throw "Rule tidak ditemukan." }
$matched | Remove-NetFirewallRule -ErrorAction Stop | Out-Null
Write-Output "OK"
"#;
    run_hidden_powershell_with_stdin(script, trimmed)?;
    Ok(if is_en() {
        format!("Rule '{}' removed (unblocked).", trimmed)
    } else {
        format!("Rule '{}' berhasil dihapus (blokir dibuka).", trimmed)
    })
}

fn parse_arp_output(text: &str) -> Vec<LanDevice> {
    let mut devices: Vec<LanDevice> = Vec::new();
    let mut current_iface = String::new();
    let mut seen: HashSet<String> = HashSet::new();

    for line in text.lines() {
        let trimmed = line.trim();
        // Locale-independent ARP interface header: e.g. "Interface: 192.168.1.5 --- 0x12"
        // or Indonesian "Antarmuka: 192.168.1.5 --- 0x12"
        if trimmed.contains("---") {
            for tok in trimmed.split_whitespace() {
                if tok.parse::<std::net::Ipv4Addr>().is_ok() {
                    current_iface = tok.to_string();
                    break;
                }
            }
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() >= 3 && cols[0].parse::<std::net::Ipv4Addr>().is_ok() && cols[1].contains('-') {
            let ip = cols[0];
            let mac = cols[1].to_uppercase();
            let etype = cols[2];
            // Filter broadcast & multicast ranges
            if mac == "FF-FF-FF-FF-FF-FF"
                || ip.starts_with("224.")
                || ip.starts_with("239.")
                || ip.starts_with("255.")
                || ip.ends_with(".255")
            {
                continue;
            }
            let dedup = format!("{}|{}", ip, mac);
            if seen.insert(dedup) {
                devices.push(LanDevice {
                    ip: ip.to_string(),
                    mac,
                    entry_type: etype.to_string(),
                    interface_ip: current_iface.clone(),
                });
            }
        }
    }

    devices
}

pub fn scan_lan_devices() -> Result<Vec<LanDevice>, String> {
    let mut cmd = Command::new("arp");
    cmd.arg("-a");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("Gagal menjalankan ARP scan: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(parse_arp_output(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unix_to_filetime(unix_secs: i64) -> u64 {
        ((unix_secs as u64) + 11_644_473_600) * 10_000_000
    }

    #[test]
    fn privacy_active_rejects_stale_and_non_running_entries() {
        let boot = 1_750_000_000i64;
        let running_names: HashSet<String> = ["obs64.exe".to_string()].into_iter().collect();
        let running_paths: HashSet<String> = HashSet::new();

        // 1. Stale pre-boot Discord entry with Stop=0 -> MUST be false
        let old_start = unix_to_filetime(boot - 86_400 * 30);
        assert!(!is_privacy_entry_truly_active(
            old_start,
            0,
            boot,
            true,
            "discord.exe",
            "c:\\discord\\discord.exe",
            &running_names,
            &running_paths
        ));

        // 2. Post-boot entry with Stop=0, but process NOT running -> MUST be false
        let recent_start = unix_to_filetime(boot + 300);
        assert!(!is_privacy_entry_truly_active(
            recent_start,
            0,
            boot,
            true,
            "discord.exe",
            "c:\\discord\\discord.exe",
            &running_names,
            &running_paths
        ));

        // 3. Post-boot entry with Stop=0 AND process IS running -> MUST be true
        assert!(is_privacy_entry_truly_active(
            recent_start,
            0,
            boot,
            true,
            "obs64.exe",
            "c:\\obs\\obs64.exe",
            &running_names,
            &running_paths
        ));

        // 4. Already stopped (Stop > 0) -> MUST be false
        assert!(!is_privacy_entry_truly_active(
            recent_start,
            unix_to_filetime(boot + 400),
            boot,
            true,
            "obs64.exe",
            "c:\\obs\\obs64.exe",
            &running_names,
            &running_paths
        ));
    }

    #[test]
    fn firewall_guard_protects_critical_windows_binaries() {
        assert!(is_protected_firewall_target(Path::new("C:\\Windows\\System32\\svchost.exe")));
        assert!(is_protected_firewall_target(Path::new("C:\\ProgramData\\Microsoft\\Windows Defender\\Platform\\MsMpEng.exe")));
        assert!(!is_protected_firewall_target(Path::new("C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe")));
    }

    #[test]
    fn ping_parser_handles_multilingual_outputs() {
        assert_eq!(parse_ping_latency_ms("Reply from 1.1.1.1: bytes=32 time=14ms TTL=56"), Some(14));
        assert_eq!(parse_ping_latency_ms("Reply from 1.1.1.1: bytes=32 time<1ms TTL=56"), Some(1));
        assert_eq!(parse_ping_latency_ms("Balasan dari 8.8.8.8: byte=32 waktu=23md TTL=117"), Some(23));
        assert_eq!(parse_ping_latency_ms("Balasan dari 192.168.1.1: byte=32 waktu<1md TTL=64"), Some(1));
        assert_eq!(parse_ping_latency_ms("Réponse de 1.1.1.1 : octets=32 temps=8 ms TTL=56"), Some(8));
        assert_eq!(parse_ping_latency_ms("Request timed out."), None);
    }

    #[test]
    fn external_ip_filters_private_lan_and_loopback() {
        assert!(!is_external_ip("127.0.0.1"));
        assert!(!is_external_ip("[::1]"));
        assert!(!is_external_ip("192.168.1.25"));
        assert!(!is_external_ip("10.0.0.5"));
        assert!(!is_external_ip("172.16.4.8"));
        assert!(!is_external_ip("0.0.0.0"));
        assert!(is_external_ip("1.1.1.1"));
        assert!(is_external_ip("142.250.190.46"));
    }

    #[test]
    fn arp_parser_handles_non_english_interface_headers() {
        let sample = "\
Antarmuka: 192.168.1.10 --- 0xc
  Alamat Internet      Alamat Fisik          Tipe
  192.168.1.1          aa-bb-cc-dd-ee-ff     dinamis
  192.168.1.255        ff-ff-ff-ff-ff-ff     statis
";
        let devs = parse_arp_output(sample);
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].ip, "192.168.1.1");
        assert_eq!(devs[0].interface_ip, "192.168.1.10");
    }
}
