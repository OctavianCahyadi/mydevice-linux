use crate::i18n::{is_en, tr};
use crate::models::{
    ActionResponse, BatteryHealthReport, DiskHealthInfo, GithubCommunityStats, HardwareSpec,
    PowerPlanInfo, PrivacyTweakItem, UpdateCheckResult, WakeLockEntry, WakeLockReport,
};
use crate::monitor::{capture_snapshot, check_is_admin, run_hidden_powershell, MonitorState};
use crate::win_telemetry::{
    query_nvme_smart_native, shell_execute_open, shell_execute_runas_with_args,
};
use crate::security::run_security_audit;
use chrono::Local;
use serde::Deserialize;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use winreg::enums::*;
#[cfg(windows)]
use winreg::RegKey;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn get_hardware_spec() -> Result<HardwareSpec, String> {
    let script = r#"
$cs = Get-CimInstance Win32_ComputerSystem -ErrorAction SilentlyContinue | Select-Object -First 1
$cpu = Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | Select-Object -First 1
$gpus = @(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | Where-Object { $_.Name } | ForEach-Object { [string]$_.Name })
$mb = Get-CimInstance Win32_BaseBoard -ErrorAction SilentlyContinue | Select-Object -First 1
$bios = Get-CimInstance Win32_BIOS -ErrorAction SilentlyContinue | Select-Object -First 1
$os = Get-CimInstance Win32_OperatingSystem -ErrorAction SilentlyContinue | Select-Object -First 1
$ramSticks = @(Get-CimInstance Win32_PhysicalMemory -ErrorAction SilentlyContinue)
$ramTotalGB = [math]::Round(($ramSticks | Measure-Object -Property Capacity -Sum).Sum / 1GB, 1)
$ramSpeed = ($ramSticks | Select-Object -First 1).Speed
$ramDesc = "$ramTotalGB GB ($($ramSticks.Count) slot" + $(if ($ramSpeed) { ", $ramSpeed MHz)" } else { ")" })
$ips = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | Select-Object -ExpandProperty IPAddress)

$obj = [PSCustomObject]@{
    computerName = [string]$env:COMPUTERNAME
    manufacturer = [string]$cs.Manufacturer
    model = [string]$cs.Model
    cpu = [string]$cpu.Name
    gpu = $gpus
    motherboard = ([string]$mb.Manufacturer + " " + [string]$mb.Product).Trim()
    bios = ([string]$bios.Manufacturer + " " + [string]$bios.SMBIOSBIOSVersion).Trim()
    ramSummary = $ramDesc
    osName = [string]$os.Caption
    osBuild = ("Build " + [string]$os.BuildNumber + " (" + [string]$os.OSArchitecture + ")")
    ipv4Addresses = $ips
}
$obj | ConvertTo-Json -Compress
"#;

    let out = run_hidden_powershell(script)?;
    serde_json::from_str::<HardwareSpec>(&out)
        .map_err(|e| format!("Gagal mem-parsing info hardware: {e}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDiskHealthInfo {
    device_id: Option<String>,
    friendly_name: String,
    media_type: String,
    bus_type: String,
    health_status: String,
    size_gb: f64,
    temperature_c: Option<i32>,
    wear_percent: Option<u32>,
    power_on_hours: Option<u64>,
    read_errors: Option<u64>,
    write_errors: Option<u64>,
}

pub fn get_disk_health() -> Result<Vec<DiskHealthInfo>, String> {
    let script = r#"
$disks = Get-PhysicalDisk -ErrorAction SilentlyContinue | ForEach-Object {
    $rel = $_ | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue
    [PSCustomObject]@{
        deviceId = [string]$_.DeviceId
        friendlyName = [string]$_.FriendlyName
        mediaType = [string]$_.MediaType
        busType = [string]$_.BusType
        healthStatus = [string]$_.HealthStatus
        sizeGb = [math]::Round($_.Size / 1GB, 1)
        temperatureC = if ($rel -and $null -ne $rel.Temperature -and $rel.Temperature -gt 0) { [int]$rel.Temperature } else { $null }
        wearPercent = if ($rel -and $null -ne $rel.Wear) { [uint32]$rel.Wear } else { $null }
        powerOnHours = if ($rel -and $null -ne $rel.PowerOnHours -and $rel.PowerOnHours -gt 0) { [uint64]$rel.PowerOnHours } else { $null }
        readErrors = if ($rel -and $null -ne $rel.ReadErrorsTotal) { [uint64]$rel.ReadErrorsTotal } else { $null }
        writeErrors = if ($rel -and $null -ne $rel.WriteErrorsTotal) { [uint64]$rel.WriteErrorsTotal } else { $null }
    }
}
if ($null -eq $disks) { Write-Output "[]" } else { ConvertTo-Json -Compress -InputObject @($disks) }
"#;
    let out = run_hidden_powershell(script)?;
    let trimmed = out.trim();
    if trimmed.is_empty() || trimmed == "[]" || trimmed == "null" {
        return Ok(vec![]);
    }
    let raw_disks: Vec<RawDiskHealthInfo> = if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<RawDiskHealthInfo>>(trimmed)
    } else {
        serde_json::from_str::<RawDiskHealthInfo>(trimmed).map(|single| vec![single])
    }
    .map_err(|e| format!("Gagal membaca status kesehatan SSD/HDD: {e}"))?;

    Ok(raw_disks
        .into_iter()
        .map(|mut d| {
            // Native Win32 NVMe SMART Log Page 0x02 fallback when Windows stornvme WMI omits PowerOnHours/Temp/Wear
            if (d.power_on_hours.is_none()
                || d.temperature_c.is_none()
                || d.wear_percent.is_none())
                && d.bus_type.eq_ignore_ascii_case("NVMe")
            {
                if let Some(idx) = d
                    .device_id
                    .as_deref()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                {
                    if let Some(nvme) = query_nvme_smart_native(idx) {
                        if d.temperature_c.is_none() {
                            d.temperature_c = nvme.temperature_c;
                        }
                        if d.wear_percent.is_none() {
                            d.wear_percent = nvme.wear_percent;
                        }
                        if d.power_on_hours.is_none() {
                            d.power_on_hours = nvme.power_on_hours;
                        }
                    }
                }
            }
            DiskHealthInfo {
                friendly_name: d.friendly_name,
                media_type: d.media_type,
                bus_type: d.bus_type,
                health_status: d.health_status,
                size_gb: d.size_gb,
                temperature_c: d.temperature_c,
                wear_percent: d.wear_percent,
                power_on_hours: d.power_on_hours,
                read_errors: d.read_errors,
                write_errors: d.write_errors,
            }
        })
        .collect())
}

fn extract_guid_from_line(line: &str) -> Option<(String, String)> {
    let bytes = line.as_bytes();
    if bytes.len() < 36 {
        return None;
    }
    for i in 0..=bytes.len() - 36 {
        if !line.is_char_boundary(i) || !line.is_char_boundary(i + 36) {
            continue;
        }
        let candidate = &line[i..i + 36];
        if is_valid_windows_guid(candidate) {
            let tail = line[i + 36..].trim().to_string();
            return Some((candidate.to_string(), tail));
        }
    }
    None
}

pub fn parse_powercfg_list(text: &str) -> Vec<PowerPlanInfo> {
    let mut plans = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some((guid, tail)) = extract_guid_from_line(trimmed) {
            let is_active = tail.ends_with('*');
            let name = if let (Some(l), Some(r)) = (tail.find('('), tail.rfind(')')) {
                if r > l {
                    tail[l + 1..r].to_string()
                } else {
                    tail.trim_end_matches('*').trim().to_string()
                }
            } else {
                tail.trim_end_matches('*').trim().to_string()
            };
            if !guid.is_empty() {
                plans.push(PowerPlanInfo {
                    guid,
                    name,
                    is_active,
                });
            }
        }
    }
    plans
}

pub fn get_power_plans() -> Result<Vec<PowerPlanInfo>, String> {
    let mut cmd = Command::new("powercfg");
    cmd.arg("/list");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd
        .output()
        .map_err(|e| format!("Gagal membaca daftar Power Plan: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(parse_powercfg_list(&text))
}

/// Strictly validates standard 36-char Windows Power Plan UUID/GUID (8-4-4-4-12 hex digits).
fn is_valid_windows_guid(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        let is_dash = i == 8 || i == 13 || i == 18 || i == 23;
        if is_dash {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

pub fn set_power_plan(guid: &str) -> Result<String, String> {
    let clean = guid.trim();
    if !is_valid_windows_guid(clean) {
        return Err(tr("GUID Power Plan tidak valid.", "Invalid Power Plan GUID.").into());
    }
    let mut cmd = Command::new("powercfg");
    cmd.args(["/setactive", clean]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().map_err(|e| {
        if is_en() {
            format!("Failed to switch Power Plan: {e}")
        } else {
            format!("Gagal mengganti Power Plan: {e}")
        }
    })?;
    if out.status.success() {
        Ok(tr("Power Plan berhasil diganti!", "Power Plan switched!").into())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn get_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        let has_run_key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
            .and_then(|k| k.get_value::<String, _>("MyDevice"))
            .is_ok();
        if !has_run_key {
            return false;
        }
        // Respect Windows Task Manager StartupApproved\Run disabled state (odd first byte = disabled)
        if let Ok(approved) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run")
        {
            if let Ok(raw) = approved.get_raw_value("MyDevice") {
                if let Some(&first) = raw.bytes.first() {
                    if first % 2 == 1 {
                        return false;
                    }
                }
            }
        }
        true
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                KEY_SET_VALUE,
            )
            .map_err(|e| format!("Gagal membuka Registry Startup: {e}"))?;
        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Gagal membaca lokasi aplikasi: {e}"))?;
            let val = format!("\"{}\" --minimized", exe.to_string_lossy());
            key.set_value("MyDevice", &val)
                .map_err(|e| format!("Gagal mengaktifkan Auto-Start: {e}"))?;
            // Clear any prior Task Manager StartupApproved disabled marker so Auto-Start truly activates
            if let Ok(approved) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
                KEY_SET_VALUE,
            ) {
                let _ = approved.delete_value("MyDevice");
            }
            Ok(tr(
                "Auto-Start diaktifkan! MyDevice akan otomatis berjalan di tray saat Windows menyala.",
                "Auto-Start enabled! MyDevice will automatically start in the tray when Windows boots.",
            )
            .into())
        } else {
            let _ = key.delete_value("MyDevice");
            Ok(tr("Auto-Start dinonaktifkan.", "Auto-Start disabled.").into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Hanya didukung di Windows.".into())
    }
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn resolve_desktop_dir() -> String {
    #[cfg(windows)]
    {
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\User Shell Folders")
        {
            if let Ok(raw) = key.get_value::<String, _>("Desktop") {
                let mut expanded = raw.trim().to_string();
                if let Ok(profile) = std::env::var("USERPROFILE") {
                    expanded = expanded.replace("%USERPROFILE%", &profile);
                    expanded = expanded.replace("%userprofile%", &profile);
                }
                if !expanded.is_empty() && Path::new(&expanded).is_dir() {
                    return expanded;
                }
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let onedrive = format!("{}\\OneDrive\\Desktop", profile);
        if Path::new(&onedrive).is_dir() {
            return onedrive;
        }
        let classic = format!("{}\\Desktop", profile);
        if Path::new(&classic).is_dir() {
            return classic;
        }
    }
    std::env::var("TEMP").unwrap_or_else(|_| "C:\\".into())
}

pub fn export_health_report(state: &Mutex<MonitorState>) -> Result<String, String> {
    let snap = capture_snapshot(state)?;
    // Gather slow PowerShell telemetry panels concurrently (~3-4x faster export!)
    let (hw, battery, disks_health, sec) = std::thread::scope(|s| {
        let h_hw = s.spawn(|| get_hardware_spec().ok());
        let h_bat = s.spawn(|| get_battery_health().ok());
        let h_disk = s.spawn(|| get_disk_health().unwrap_or_default());
        let h_sec = s.spawn(run_security_audit);
        (
            h_hw.join().ok().flatten(),
            h_bat.join().ok().flatten(),
            h_disk.join().unwrap_or_default(),
            h_sec.join().unwrap_or_else(|_| run_security_audit()),
        )
    });

    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let file_stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();

    let target_dir = resolve_desktop_dir();
    let report_path = format!("{}\\MyDevice-Health-Report-{}.html", target_dir, file_stamp);

    let disk_rows: String = snap
        .disks
        .iter()
        .map(|d| {
            format!(
                "<tr><td><strong>{}</strong> ({})</td><td>{} / {}</td><td>{:.1} GB / {:.1} GB ({:.1}%)</td></tr>",
                html_escape(&d.mount_point),
                html_escape(&d.name),
                html_escape(&d.file_system),
                html_escape(&d.kind),
                d.used_space as f64 / 1073741824.0,
                d.total_space as f64 / 1073741824.0,
                d.used_percent
            )
        })
        .collect();

    let smart_rows: String = disks_health
        .iter()
        .map(|d| {
            format!(
                "<tr><td>{}</td><td>{} ({})</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&d.friendly_name),
                html_escape(&d.media_type),
                html_escape(&d.bus_type),
                html_escape(&d.health_status),
                d.temperature_c
                    .map(|t| format!("{}°C", t))
                    .unwrap_or_else(|| "-".into()),
                d.wear_percent
                    .map(|w| format!("{}% wear", w))
                    .unwrap_or_else(|| "-".into())
            )
        })
        .collect();

    let sec_rows: String = sec
        .checks
        .iter()
        .map(|c| {
            format!(
                "<tr><td><strong>{}</strong></td><td><span class='badge {}'>{}</span></td><td>{} — {}</td></tr>",
                html_escape(&c.title),
                html_escape(&c.status),
                html_escape(&c.status.to_uppercase()),
                html_escape(&c.summary),
                html_escape(&c.detail)
            )
        })
        .collect();

    let gpu_text = snap
        .gpu
        .as_ref()
        .map(|g| {
            format!(
                "{} (Load: {} | Temp: {})",
                g.name,
                g.utilization_percent
                    .map(|u| format!("{:.0}%", u))
                    .unwrap_or_else(|| "-".into()),
                g.temperature_c
                    .map(|t| format!("{:.0}°C", t))
                    .unwrap_or_else(|| "-".into())
            )
        })
        .unwrap_or_else(|| "-".into());

    let bat_text = battery
        .as_ref()
        .map(|b| {
            if b.has_battery {
                format!(
                    "{}% ({}) | Health: {} | Cycles: {} | Plan: {}",
                    b.charge_percent,
                    b.status,
                    b.health_percent
                        .map(|h| format!("{:.1}%", h))
                        .unwrap_or_else(|| "N/A".into()),
                    b.cycle_count
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "-".into()),
                    b.power_plan
                )
            } else {
                format!("Desktop / AC Power | Plan: {}", b.power_plan)
            }
        })
        .unwrap_or_else(|| "-".into());

    let html = format!(
        r#"<!doctype html>
<html lang="{lang_code}"><head><meta charset="utf-8"><title>MyDevice Health Report — {host}</title>
<style>
body{{font-family:'Segoe UI',system-ui,sans-serif;background:#0f172a;color:#e2e8f0;margin:0;padding:32px;line-height:1.5}}
.wrap{{max-width:960px;margin:0 auto}}
h1{{margin:0 0 6px;color:#38bdf8}} .sub{{color:#94a3b8;font-size:13px;margin-bottom:24px}}
.card{{background:#1e293b;border:1px solid #334155;border-radius:14px;padding:20px;margin-bottom:18px}}
h2{{margin:0 0 12px;font-size:16px;color:#f8fafc;border-bottom:1px solid #334155;padding-bottom:8px}}
table{{width:100%;border-collapse:collapse;font-size:13px}}
th,td{{text-align:left;padding:8px 10px;border-bottom:1px solid #334155}}
th{{color:#94a3b8;font-size:11px;text-transform:uppercase}}
.kpi{{display:grid;grid-template-columns:repeat(4,1fr);gap:12px;margin-bottom:18px}}
.kpi div{{background:#1e293b;border:1px solid #334155;border-radius:12px;padding:14px}}
.kpi small{{color:#94a3b8;display:block;font-size:11px}} .kpi strong{{font-size:20px;color:#34d399}}
.badge{{padding:2px 8px;border-radius:99px;font-size:11px;font-weight:700}}
.ok{{background:#064e3b;color:#34d399}} .warning{{background:#78350f;color:#fbbf24}}
.critical{{background:#7f1d1d;color:#f87171}} .unknown{{background:#334155;color:#cbd5e1}}
@media print{{body{{background:#fff;color:#0f172a}} .card,.kpi div{{background:#fff;border-color:#cbd5e1}}}}
</style></head><body><div class="wrap">
<h1>MyDevice Pro — {title_h1}</h1>
<div class="sub">Host: <strong>{host}</strong> &middot; User: {user} &middot; {generated_lbl}: {now}</div>
<div class="kpi">
<div><small>{kpi_sec}</small><strong>{score}/100</strong></div>
<div><small>CPU Load</small><strong>{cpu:.1}%</strong></div>
<div><small>{kpi_ram}</small><strong>{ram:.1}%</strong></div>
<div><small>{kpi_procs}</small><strong>{procs}</strong></div>
</div>
<div class="card"><h2>{sec_specs}</h2>
<table>
<tr><th>{th_os}</th><td>{os} (Kernel {kernel})</td></tr>
<tr><th>{th_model}</th><td>{model}</td></tr>
<tr><th>Processor</th><td>{cpu_brand} ({cores} logical)</td></tr>
<tr><th>GPU</th><td>{gpu}</td></tr>
<tr><th>RAM</th><td>{ram_spec}</td></tr>
<tr><th>{th_bat}</th><td>{bat}</td></tr>
</table></div>
<div class="card"><h2>{sec_parts}</h2>
<table><thead><tr><th>Drive</th><th>Format</th><th>{th_usage}</th></tr></thead><tbody>{disk_rows}</tbody></table></div>
<div class="card"><h2>{sec_smart}</h2>
<table><thead><tr><th>Model</th><th>{th_type}</th><th>Status</th><th>{th_temp}</th><th>Wear</th></tr></thead><tbody>{smart_rows}</tbody></table></div>
<div class="card"><h2>{sec_audit}</h2>
<table><thead><tr><th>{th_check}</th><th>Status</th><th>Detail</th></tr></thead><tbody>{sec_rows}</tbody></table></div>
</div></body></html>"#,
        lang_code = tr("id", "en"),
        title_h1 = tr("Laporan Kesehatan Perangkat", "Device Health Report"),
        generated_lbl = tr("Dibuat", "Generated"),
        kpi_sec = tr("Skor Keamanan", "Security Score"),
        kpi_ram = tr("RAM Terpakai", "RAM Usage"),
        kpi_procs = tr("Proses Aktif", "Active Processes"),
        sec_specs = tr("Spesifikasi Perangkat", "Hardware Specifications"),
        th_os = tr("Sistem Operasi", "Operating System"),
        th_model = tr("Model Perangkat", "Device Model"),
        th_bat = tr("Baterai & Power Plan", "Battery & Power Plan"),
        sec_parts = tr("Storage Partisi", "Storage Partitions"),
        th_usage = tr("Penggunaan", "Usage"),
        sec_smart = tr("Kesehatan SSD / HDD (S.M.A.R.T.)", "SSD / HDD Health (S.M.A.R.T.)"),
        th_type = tr("Tipe", "Type"),
        th_temp = tr("Suhu", "Temp"),
        sec_audit = tr("Audit Keamanan Windows", "Windows Security Audit"),
        th_check = tr("Pemeriksaan", "Check"),
        host = html_escape(&snap.hostname),
        user = html_escape(&snap.username),
        now = html_escape(&now_str),
        score = sec.score,
        cpu = snap.cpu_usage,
        ram = snap.memory_percent,
        procs = snap.process_count,
        os = html_escape(&snap.os_version),
        kernel = html_escape(&snap.kernel_version),
        model = html_escape(
            &hw.as_ref()
                .map(|h| format!("{} {}", h.manufacturer, h.model))
                .unwrap_or_else(|| "-".into())
        ),
        cpu_brand = html_escape(&snap.cpu_brand),
        cores = snap.cpu_cores.len(),
        gpu = html_escape(&gpu_text),
        ram_spec = html_escape(
            &hw.as_ref()
                .map(|h| h.ram_summary.clone())
                .unwrap_or_else(|| format!("{:.1} GB", snap.memory_total as f64 / 1073741824.0))
        ),
        bat = html_escape(&bat_text),
        disk_rows = disk_rows,
        smart_rows = if smart_rows.is_empty() {
            tr(
                "<tr><td colspan='5'>Sensor S.M.A.R.T. tidak tersedia / memerlukan hak Administrator</td></tr>",
                "<tr><td colspan='5'>S.M.A.R.T. sensors unavailable / requires Administrator privileges</td></tr>",
            )
            .into()
        } else {
            smart_rows
        },
        sec_rows = sec_rows,
    );

    fs::write(&report_path, html)
        .map_err(|e| format!("Gagal menyimpan laporan HTML: {e}"))?;

    // Open report cleanly via native Win32 ShellExecuteW (no cmd.exe)
    let _ = shell_execute_open(&report_path);

    Ok(report_path)
}

pub fn get_battery_health() -> Result<BatteryHealthReport, String> {
    let script = r#"
$b = Get-CimInstance -ClassName Win32_Battery -ErrorAction SilentlyContinue | Select-Object -First 1
$planRaw = powercfg /getactivescheme 2>$null | Out-String
$plan = if ($planRaw -match '\((.+)\)') { $Matches[1] } else { "Default" }

if ($null -eq $b) {
    $obj = [PSCustomObject]@{
        hasBattery = $false
        name = "Desktop / No Battery"
        status = "AC Power"
        chargePercent = 100
        designCapacityMwh = $null
        fullChargeCapacityMwh = $null
        healthPercent = $null
        cycleCount = $null
        powerPlan = $plan
        dischargeRateMw = $null
        chargeRateMw = $null
        voltageMv = $null
        remainingCapacityMwh = $null
        powerWatts = $null
        drainLevel = "ac"
    }
    $obj | ConvertTo-Json -Compress
    exit 0
}

$staticData = Get-CimInstance -Namespace root\wmi -ClassName BatteryStaticData -ErrorAction SilentlyContinue | Select-Object -First 1
$fullData = Get-CimInstance -Namespace root\wmi -ClassName BatteryFullChargedCapacity -ErrorAction SilentlyContinue | Select-Object -First 1
$cycleData = Get-CimInstance -Namespace root\wmi -ClassName BatteryCycleCount -ErrorAction SilentlyContinue | Select-Object -First 1
$statusData = Get-CimInstance -Namespace root\wmi -ClassName BatteryStatus -ErrorAction SilentlyContinue | Select-Object -First 1

$design = if ($staticData -and $staticData.DesignedCapacity -gt 0) { [uint64]$staticData.DesignedCapacity } else { $null }
$full = if ($fullData -and $fullData.FullChargedCapacity -gt 0) { [uint64]$fullData.FullChargedCapacity } else { $null }
$cycles = if ($cycleData -and $cycleData.CycleCount -gt 0) { [uint32]$cycleData.CycleCount } else { $null }

# Fallback when WMI root\wmi\BatteryStaticData returns Generic failure (common on Lenovo/modern ACPI laptops)
if ($null -eq $design -or $null -eq $full -or $null -eq $cycles) {
    $xmlPath = Join-Path $env:TEMP ("mydevice-bat-" + $PID + "-" + [guid]::NewGuid().ToString("N") + ".xml")
    try {
        powercfg /batteryreport /xml /output $xmlPath 2>$null | Out-Null
        if (Test-Path $xmlPath) {
            [xml]$rep = Get-Content -Path $xmlPath -Raw -ErrorAction SilentlyContinue
            $batNode = @($rep.BatteryReport.Batteries.Battery) | Where-Object { $_.DesignCapacity -or $_.FullChargeCapacity } | Select-Object -First 1
            if ($batNode) {
                if ($null -eq $design -and [uint64]$batNode.DesignCapacity -gt 0) { $design = [uint64]$batNode.DesignCapacity }
                if ($null -eq $full -and [uint64]$batNode.FullChargeCapacity -gt 0) { $full = [uint64]$batNode.FullChargeCapacity }
                if ($null -eq $cycles -and [uint32]$batNode.CycleCount -gt 0) { $cycles = [uint32]$batNode.CycleCount }
            }
        }
    } catch { } finally {
        if (Test-Path $xmlPath) { Remove-Item -Path $xmlPath -Force -ErrorAction SilentlyContinue }
    }
}

$health = if ($design -and $full -and $design -gt 0) { [math]::Round(($full / $design) * 100, 1) } else { $null }

$dischargeMw = if ($statusData -and $statusData.DischargeRate -gt 0 -and $statusData.DischargeRate -lt 300000) { [uint32]$statusData.DischargeRate } else { $null }
$chargeMw = if ($statusData -and $statusData.ChargeRate -gt 0 -and $statusData.ChargeRate -lt 300000) { [uint32]$statusData.ChargeRate } else { $null }
$voltageMv = if ($statusData -and $statusData.Voltage -gt 0 -and $statusData.Voltage -lt 50000) { [uint32]$statusData.Voltage } else { $null }
$remMwh = if ($statusData -and $statusData.RemainingCapacity -gt 0 -and $statusData.RemainingCapacity -lt 1000000) { [uint64]$statusData.RemainingCapacity } else { $null }

$stMap = @{ 1="Discharging"; 2="AC Power"; 3="Fully Charged"; 4="Low"; 5="Critical"; 6="Charging"; 7="Charging High"; 8="Charging Low"; 9="Charging Critical" }
$stText = $stMap[[int]$b.BatteryStatus]
if (-not $stText) { $stText = "Active" }

$watts = $null
$drainLevel = "ac"
if ($statusData -and $statusData.Discharging -and $dischargeMw) {
    $watts = [math]::Round($dischargeMw / 1000.0, 2)
    if ($watts -lt 10) { $drainLevel = "eco" }
    elseif ($watts -le 22) { $drainLevel = "normal" }
    else { $drainLevel = "heavy" }
} elseif ($statusData -and $statusData.Charging -and $chargeMw) {
    $watts = [math]::Round($chargeMw / 1000.0, 2)
    $drainLevel = "charging"
} elseif ($dischargeMw) {
    $watts = [math]::Round($dischargeMw / 1000.0, 2)
    if ($watts -lt 10) { $drainLevel = "eco" }
    elseif ($watts -le 22) { $drainLevel = "normal" }
    else { $drainLevel = "heavy" }
} elseif ($chargeMw) {
    $watts = [math]::Round($chargeMw / 1000.0, 2)
    $drainLevel = "charging"
}

$obj = [PSCustomObject]@{
    hasBattery = $true
    name = [string]$b.Name
    status = $stText
    chargePercent = [math]::Min(100, [math]::Max(0, [int]$b.EstimatedChargeRemaining))
    designCapacityMwh = $design
    fullChargeCapacityMwh = $full
    healthPercent = $health
    cycleCount = $cycles
    powerPlan = $plan
    dischargeRateMw = $dischargeMw
    chargeRateMw = $chargeMw
    voltageMv = $voltageMv
    remainingCapacityMwh = $remMwh
    powerWatts = $watts
    drainLevel = $drainLevel
}
$obj | ConvertTo-Json -Compress
"#;

    let out = run_hidden_powershell(script)?;
    serde_json::from_str::<BatteryHealthReport>(&out)
        .map_err(|e| format!("Gagal mem-parsing laporan baterai: {e}"))
}

fn extract_wakelock_name(raw_path: &str) -> String {
    let trimmed = raw_path.trim().trim_matches('"');
    if let Some(last) = trimmed.rsplit(['\\', '/']).next() {
        if !last.is_empty() {
            return last.to_string();
        }
    }
    trimmed.to_string()
}

pub fn parse_powercfg_requests(raw: &str) -> Vec<WakeLockEntry> {
    const CATEGORIES: &[&str] = &[
        "DISPLAY",
        "SYSTEM",
        "AWAYMODE",
        "EXECUTION",
        "PERFBOOST",
        "ACTIVELOCKSCREEN",
    ];

    let mut entries: Vec<WakeLockEntry> = Vec::new();
    let mut current_category = String::new();
    let mut pending: Option<WakeLockEntry> = None;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            if let Some(item) = pending.take() {
                entries.push(item);
            }
            continue;
        }

        // Category headers look like `DISPLAY:`, `SYSTEM:`, `EXECUTION:` (also resilient to trailing spaces)
        if let Some(cat_raw) = trimmed.strip_suffix(':') {
            let upper = cat_raw.trim().to_ascii_uppercase();
            if CATEGORIES.contains(&upper.as_str()) {
                if let Some(item) = pending.take() {
                    entries.push(item);
                }
                current_category = upper;
                continue;
            }
        }

        if current_category.is_empty() {
            continue;
        }

        // Localized "None." lines (English, Indonesian, German, French, Spanish)
        let lower = trimmed.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "none." | "none" | "tidak ada." | "tidak ada" | "keine." | "aucun." | "ninguno."
        ) {
            continue;
        }

        // Active caller line starts with `[PROCESS]`, `[DRIVER]`, `[SERVICE]`, `[LEGACY KERNEL CALLER]`
        if trimmed.starts_with('[') {
            if let Some(close_idx) = trimmed.find(']') {
                if let Some(item) = pending.take() {
                    entries.push(item);
                }
                let caller_type = trimmed[1..close_idx].trim().to_string();
                let path = trimmed[close_idx + 1..].trim().to_string();
                let name = extract_wakelock_name(&path);
                pending = Some(WakeLockEntry {
                    category: current_category.clone(),
                    caller_type,
                    name: if name.is_empty() {
                        trimmed[1..close_idx].trim().to_string()
                    } else {
                        name
                    },
                    path,
                    reason: String::new(),
                });
                continue;
            }
        }

        // Subsequent indented line is the reason description for the current pending entry
        if let Some(ref mut item) = pending {
            if item.reason.is_empty() {
                item.reason = trimmed.to_string();
            } else {
                item.reason.push_str(" — ");
                item.reason.push_str(trimmed);
            }
        }
    }

    if let Some(item) = pending.take() {
        entries.push(item);
    }

    entries
}

pub fn get_wake_locks() -> WakeLockReport {
    let start = std::time::Instant::now();
    let is_admin = check_is_admin();

    let mut cmd = Command::new("powercfg");
    cmd.arg("/requests");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            let combined_lower = format!("{} {}", stdout, stderr).to_ascii_lowercase();
            let denied = !out.status.success()
                && (combined_lower.contains("administrator")
                    || combined_lower.contains("elevated")
                    || combined_lower.contains("privileg")
                    || combined_lower.contains("access")
                    || !is_admin);

            if denied {
                return WakeLockReport {
                    is_admin,
                    requires_admin: true,
                    active_count: 0,
                    elapsed_ms: start.elapsed().as_millis(),
                    message: tr(
                        "Deteksi penghalang tidur (powercfg /requests) memerlukan hak Administrator. Klik 'Jalankan sebagai Admin' di sidebar.",
                        "Sleep-blocker detection (powercfg /requests) requires Administrator privileges. Click 'Run as Admin' in the sidebar.",
                    )
                    .into(),
                    entries: Vec::new(),
                };
            }

            let entries = parse_powercfg_requests(&stdout);
            let active_count = entries.len();
            let message = if active_count == 0 {
                tr(
                    "Aman! Tidak ada aplikasi atau driver yang menahan laptop untuk tidur (Sleep).",
                    "All clear! No apps or drivers are currently preventing your device from sleeping.",
                )
                .into()
            } else if is_en() {
                format!(
                    "Found {} active wake-lock(s) keeping your screen or laptop awake.",
                    active_count
                )
            } else {
                format!(
                    "Ditemukan {} wake-lock aktif yang menahan layar atau laptop agar tidak tidur.",
                    active_count
                )
            };

            WakeLockReport {
                is_admin,
                requires_admin: false,
                active_count,
                elapsed_ms: start.elapsed().as_millis(),
                message,
                entries,
            }
        }
        Err(e) => WakeLockReport {
            is_admin,
            requires_admin: false,
            active_count: 0,
            elapsed_ms: start.elapsed().as_millis(),
            message: if is_en() {
                format!("Failed to query powercfg /requests: {}", e)
            } else {
                format!("Gagal menjalankan powercfg /requests: {}", e)
            },
            entries: Vec::new(),
        },
    }
}

pub fn open_path_in_explorer(path_str: &str) -> Result<String, String> {
    let normalized = path_str.trim().replace('/', "\\");
    let p = Path::new(&normalized);
    if !p.exists() {
        return Err(if is_en() {
            format!("Path not found: {}", path_str)
        } else {
            format!("Path tidak ditemukan: {}", path_str)
        });
    }
    let mut cmd = Command::new("explorer");
    if p.is_file() {
        // Passing "/select," and the path as separate args works reliably even when path contains spaces
        cmd.args(["/select,", &normalized]);
    } else {
        cmd.arg(&normalized);
    }
    cmd.spawn().map_err(|e| {
        if is_en() {
            format!("Failed to open Windows Explorer: {e}")
        } else {
            format!("Gagal membuka Windows Explorer: {e}")
        }
    })?;
    Ok(tr("Windows Explorer dibuka.", "Windows Explorer opened.").into())
}

pub fn run_quick_action(action: &str) -> Result<ActionResponse, String> {
    match action {
        "flush_dns" => {
            let mut cmd = Command::new("ipconfig");
            cmd.arg("/flushdns");
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let out = cmd.output().map_err(|e| format!("Gagal flush DNS: {e}"))?;
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let ok = out.status.success();
            Ok(ActionResponse {
                ok,
                message: if ok {
                    tr(
                        "DNS Resolver Cache berhasil dibersihkan.",
                        "DNS Resolver Cache flushed successfully.",
                    )
                    .into()
                } else {
                    tr(
                        "Gagal membersihkan DNS Resolver Cache.",
                        "Failed to flush DNS Resolver Cache.",
                    )
                    .into()
                },
                output: Some(if !stdout.is_empty() { stdout } else { stderr }),
            })
        }
        "battery_report" => {
            let temp = std::env::var("TEMP").unwrap_or_else(|_| "C:\\Windows\\Temp".into());
            let report_path = format!("{}\\mydevice-battery-report.html", temp);
            let mut cmd = Command::new("powercfg");
            cmd.args(["/batteryreport", "/output", &report_path]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let out = cmd
                .output()
                .map_err(|e| format!("Gagal membuat battery report: {e}"))?;
            if out.status.success() {
                let _ = shell_execute_open(&report_path);
                Ok(ActionResponse {
                    ok: true,
                    message: if is_en() {
                        format!("Battery Report generated and opened: {}", report_path)
                    } else {
                        format!("Battery Report dibuat dan dibuka: {}", report_path)
                    },
                    output: Some(report_path),
                })
            } else {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                Ok(ActionResponse {
                    ok: false,
                    message: tr(
                        "Gagal membuat laporan baterai (mungkin perangkat tidak memiliki baterai).",
                        "Failed to generate battery report (this device may not have a battery).",
                    )
                    .into(),
                    output: Some(err),
                })
            }
        }
        "defender_quick_scan" => {
            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
            let mpcmd = format!(r"{}\Windows Defender\MpCmdRun.exe", pf);
            if Path::new(&mpcmd).is_file() {
                let mut cmd = Command::new(&mpcmd);
                cmd.args(["-Scan", "-ScanType", "1"]);
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);
                cmd.spawn()
                    .map_err(|e| format!("Gagal memulai Windows Defender Quick Scan: {e}"))?;
                Ok(ActionResponse {
                    ok: true,
                    message: tr(
                        "Quick Scan Windows Defender dimulai di latar belakang!",
                        "Windows Defender Quick Scan started in the background!",
                    )
                    .into(),
                    output: Some(mpcmd),
                })
            } else {
                let mut cmd = Command::new("powershell");
                cmd.args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    "Start-MpScan -ScanType QuickScan",
                ]);
                #[cfg(windows)]
                cmd.creation_flags(CREATE_NO_WINDOW);
                cmd.spawn().map_err(|e| {
                    if is_en() {
                        format!("Failed to start Windows Defender Quick Scan: {e}")
                    } else {
                        format!("Gagal memulai Windows Defender Quick Scan: {e}")
                    }
                })?;
                Ok(ActionResponse {
                    ok: true,
                    message: tr(
                        "Quick Scan Windows Defender dimulai di latar belakang!",
                        "Windows Defender Quick Scan started in the background!",
                    )
                    .into(),
                    output: None,
                })
            }
        }
        "open_windows_security" => {
            let _ = Command::new("explorer").arg("windowsdefender:").spawn();
            Ok(ActionResponse {
                ok: true,
                message: tr("Windows Security dibuka.", "Windows Security opened.").into(),
                output: None,
            })
        }
        "open_windows_update" => {
            let _ = Command::new("explorer").arg("ms-settings:windowsupdate").spawn();
            Ok(ActionResponse {
                ok: true,
                message: tr("Windows Update dibuka.", "Windows Update opened.").into(),
                output: None,
            })
        }
        "open_task_manager" => {
            let _ = shell_execute_open("taskmgr.exe");
            Ok(ActionResponse {
                ok: true,
                message: tr("Task Manager dibuka.", "Task Manager opened.").into(),
                output: None,
            })
        }
        "open_resource_monitor" => {
            let _ = Command::new("perfmon").arg("/res").spawn();
            Ok(ActionResponse {
                ok: true,
                message: tr("Resource Monitor dibuka.", "Resource Monitor opened.").into(),
                output: None,
            })
        }
        "restart_as_admin" => {
            let exe = std::env::current_exe().map_err(|e| {
                if is_en() {
                    format!("Failed to get application path: {e}")
                } else {
                    format!("Gagal mendapatkan path aplikasi: {e}")
                }
            })?;
            let exe_str = exe.to_string_lossy().to_string();
            // Pass --wait-pid so the new elevated process waits for this instance to release the single-instance lock
            let wait_arg = format!("--wait-pid {}", std::process::id());
            match shell_execute_runas_with_args(&exe_str, Some(&wait_arg)) {
                Ok(_) => Ok(ActionResponse {
                    ok: true,
                    message: tr(
                        "Membuka ulang MyDevice dengan hak Administrator...",
                        "Relaunching MyDevice with Administrator privileges...",
                    )
                    .into(),
                    output: None,
                }),
                Err(msg) => Ok(ActionResponse {
                    ok: false,
                    message: msg,
                    output: None,
                }),
            }
        }
        _ => Err(if is_en() {
            format!("Unknown action: {}", action)
        } else {
            format!("Aksi tidak dikenal: {}", action)
        }),
    }
}

pub fn get_privacy_tweaks() -> Vec<PrivacyTweakItem> {
    let mut items = Vec::new();
    #[cfg(windows)]
    {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);

        // 1. Advertising ID
        let adv_enabled: u32 = hkcu
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo")
            .and_then(|k| k.get_value("Enabled"))
            .unwrap_or(1);
        items.push(PrivacyTweakItem {
            id: "advertising_id".into(),
            title: tr("Matikan Windows Advertising ID", "Disable Windows Advertising ID").into(),
            description: tr(
                "Mencegah aplikasi melacak ID iklan lintas aplikasi di profil akun Windows Anda.",
                "Prevents apps from tracking your advertising ID across apps in your Windows profile.",
            )
            .into(),
            is_hardened: adv_enabled == 0,
            status_label: if adv_enabled == 0 {
                tr("Terlindungi", "Protected").into()
            } else {
                tr("Default Windows", "Windows Default").into()
            },
        });

        // 2. Tailored Experiences
        let tailored: u32 = hkcu
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Privacy")
            .and_then(|k| k.get_value("TailoredExperiencesWithDiagnosticDataEnabled"))
            .unwrap_or(1);
        items.push(PrivacyTweakItem {
            id: "tailored_experiences".into(),
            title: tr(
                "Matikan Tailored Experiences (Rekomendasi Diagnostik)",
                "Disable Tailored Experiences (Diagnostic Recommendations)",
            )
            .into(),
            description: tr(
                "Menghentikan Microsoft menggunakan data diagnostik untuk menampilkan iklan & saran personal.",
                "Stops Microsoft from using diagnostic data to show personalized ads & suggestions.",
            )
            .into(),
            is_hardened: tailored == 0,
            status_label: if tailored == 0 {
                tr("Terlindungi", "Protected").into()
            } else {
                tr("Default Windows", "Windows Default").into()
            },
        });

        // 3. Start Menu Bing Web Search Suggestions
        let bing_off: u32 = hkcu
            .open_subkey("Software\\Policies\\Microsoft\\Windows\\Explorer")
            .and_then(|k| k.get_value("DisableSearchBoxSuggestions"))
            .unwrap_or(0);
        items.push(PrivacyTweakItem {
            id: "start_bing_search".into(),
            title: tr(
                "Matikan Saran Web/Bing di Start Menu",
                "Disable Start Menu Web/Bing Search Suggestions",
            )
            .into(),
            description: tr(
                "Membuat pencarian Start Menu lebih cepat & lokal tanpa mengirim ketikan ke Bing.",
                "Makes Start Menu search faster & local without sending keystrokes to Bing.",
            )
            .into(),
            is_hardened: bing_off == 1,
            status_label: if bing_off == 1 {
                tr("Terlindungi", "Protected").into()
            } else {
                tr("Default Windows", "Windows Default").into()
            },
        });

        // 4. Windows Tips & Suggested Content
        let tips_on: u32 = hkcu
            .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager")
            .and_then(|k| k.get_value("SubscribedContent-338389Enabled"))
            .unwrap_or(1);
        items.push(PrivacyTweakItem {
            id: "windows_tips".into(),
            title: tr(
                "Matikan Tips & Saran Promosi Windows",
                "Disable Windows Tips & Promotional Suggestions",
            )
            .into(),
            description: tr(
                "Menonaktifkan notifikasi saran fitur dan konten promosi di Settings & Start Menu.",
                "Disables promotional tips and suggested content in Settings & Start Menu.",
            )
            .into(),
            is_hardened: tips_on == 0,
            status_label: if tips_on == 0 {
                tr("Terlindungi", "Protected").into()
            } else {
                tr("Default Windows", "Windows Default").into()
            },
        });
    }
    items
}

pub fn set_privacy_tweak(id: &str, harden: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        match id {
            "advertising_id" => {
                let (k, _) = hkcu
                    .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\AdvertisingInfo")
                    .map_err(|e| format!("Gagal menulis Registry: {e}"))?;
                k.set_value("Enabled", &(if harden { 0u32 } else { 1u32 }))
                    .map_err(|e| format!("Gagal mengubah Advertising ID: {e}"))?;
                Ok(if harden {
                    tr("Windows Advertising ID dinonaktifkan.", "Windows Advertising ID disabled.").into()
                } else {
                    tr("Windows Advertising ID dikembalikan ke default.", "Windows Advertising ID restored to default.").into()
                })
            }
            "tailored_experiences" => {
                let (k, _) = hkcu
                    .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Privacy")
                    .map_err(|e| format!("Gagal menulis Registry: {e}"))?;
                k.set_value(
                    "TailoredExperiencesWithDiagnosticDataEnabled",
                    &(if harden { 0u32 } else { 1u32 }),
                )
                .map_err(|e| format!("Gagal mengubah Tailored Experiences: {e}"))?;
                Ok(if harden {
                    tr("Tailored Experiences dinonaktifkan.", "Tailored Experiences disabled.").into()
                } else {
                    tr("Tailored Experiences dikembalikan ke default.", "Tailored Experiences restored to default.").into()
                })
            }
            "start_bing_search" => {
                if harden {
                    let (k, _) = hkcu
                        .create_subkey("Software\\Policies\\Microsoft\\Windows\\Explorer")
                        .map_err(|e| format!("Gagal menulis Registry: {e}"))?;
                    k.set_value("DisableSearchBoxSuggestions", &1u32)
                        .map_err(|e| format!("Gagal mengubah Start Search: {e}"))?;
                    Ok(tr(
                        "Saran web Start Menu dinonaktifkan (efektif setelah restart Explorer/sign-in).",
                        "Start Menu web suggestions disabled (takes effect after Explorer restart / sign-in).",
                    )
                    .into())
                } else {
                    // Delete policy value cleanly instead of writing 0 (avoids "Managed by your organization" notice)
                    if let Ok(k) = hkcu.open_subkey_with_flags(
                        "Software\\Policies\\Microsoft\\Windows\\Explorer",
                        KEY_SET_VALUE,
                    ) {
                        let _ = k.delete_value("DisableSearchBoxSuggestions");
                    }
                    Ok(tr(
                        "Saran web Start Menu dikembalikan ke default.",
                        "Start Menu web suggestions restored to default.",
                    )
                    .into())
                }
            }
            "windows_tips" => {
                let (k, _) = hkcu
                    .create_subkey(
                        "Software\\Microsoft\\Windows\\CurrentVersion\\ContentDeliveryManager",
                    )
                    .map_err(|e| format!("Gagal menulis Registry: {e}"))?;
                let v = if harden { 0u32 } else { 1u32 };
                k.set_value("SubscribedContent-338389Enabled", &v)
                    .map_err(|e| format!("Gagal mengubah Windows Tips: {e}"))?;
                let _ = k.set_value("SubscribedContent-338393Enabled", &v);
                Ok(if harden {
                    tr(
                        "Tips & saran promosi Windows dinonaktifkan.",
                        "Windows tips & promotional suggestions disabled.",
                    )
                    .into()
                } else {
                    tr(
                        "Tips & saran promosi Windows dikembalikan ke default.",
                        "Windows tips & promotional suggestions restored to default.",
                    )
                    .into()
                })
            }
            _ => Err(if is_en() {
                format!("Unknown privacy setting: {}", id)
            } else {
                format!("Pengaturan privasi tidak dikenal: {}", id)
            }),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (id, harden);
        Err("Hanya didukung di Windows.".into())
    }
}

pub fn restore_privacy_defaults() -> Result<String, String> {
    let mut failures: Vec<String> = Vec::new();
    for id in [
        "advertising_id",
        "tailored_experiences",
        "start_bing_search",
        "windows_tips",
    ] {
        if let Err(e) = set_privacy_tweak(id, false) {
            failures.push(format!("{}: {}", id, e));
        }
    }
    if failures.is_empty() {
        Ok(tr(
            "Semua pengaturan privasi Windows berhasil dikembalikan ke default.",
            "All Windows privacy settings restored to default.",
        )
        .into())
    } else {
        Err(if is_en() {
            format!("Some settings failed to restore: {}", failures.join("; "))
        } else {
            format!(
                "Sebagian pengaturan gagal dikembalikan: {}",
                failures.join("; ")
            )
        })
    }
}

fn parse_semver_tuple(v: &str) -> Option<(u64, u64, u64)> {
    let clean = v
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?;
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub async fn check_github_updates() -> Result<UpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let repo_url = "https://github.com/mosyahi/mydevice/releases".to_string();
    let api_url = "https://api.github.com/repos/mosyahi/mydevice/releases/latest";

    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(10))
        .user_agent(format!("MyDevice/{}", current))
        .build()
        .map_err(|e| format!("Gagal membuat HTTP client: {e}"))?;

    match client.get(api_url).send().await {
        Ok(resp) => {
            let status = resp.status().as_u16();
            if status == 404 {
                return Ok(UpdateCheckResult {
                    current_version: current.clone(),
                    latest_version: current,
                    has_update: false,
                    release_url: repo_url,
                    message: tr(
                        "Anda menggunakan versi terbaru (belum ada tag rilis resmi di GitHub Releases).",
                        "You are using the latest version (no official release tag on GitHub Releases yet).",
                    )
                    .into(),
                });
            }
            if status != 200 {
                return Err(if is_en() {
                    format!("GitHub API returned HTTP {}.", status)
                } else {
                    format!("GitHub API mengembalikan status HTTP {}.", status)
                });
            }
            let json = resp
                .json::<serde_json::Value>()
                .await
                .map_err(|e| {
                    if is_en() {
                        format!("Failed to read GitHub response: {e}")
                    } else {
                        format!("Gagal membaca respons GitHub: {e}")
                    }
                })?;
            let tag = json["tag_name"]
                .as_str()
                .unwrap_or(&current)
                .trim()
                .trim_start_matches(['v', 'V'])
                .to_string();
            let url = json["html_url"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or(repo_url);
            let has_update = match (parse_semver_tuple(&tag), parse_semver_tuple(&current)) {
                (Some(latest_v), Some(curr_v)) => latest_v > curr_v,
                _ => !tag.is_empty() && tag != current,
            };
            Ok(UpdateCheckResult {
                current_version: current.clone(),
                latest_version: tag.clone(),
                has_update,
                release_url: url,
                message: if has_update {
                    if is_en() {
                        format!("New version v{} is available on GitHub Releases!", tag)
                    } else {
                        format!("Versi baru v{} tersedia di GitHub Releases!", tag)
                    }
                } else if is_en() {
                    format!("MyDevice v{} is up to date.", current)
                } else {
                    format!("MyDevice v{} sudah versi terbaru.", current)
                },
            })
        }
        Err(e) => Err(if is_en() {
            format!("Failed to check GitHub updates: {}", e)
        } else {
            format!("Gagal memeriksa pembaruan GitHub: {}", e)
        }),
    }
}

/// Fetches read-only public GitHub Releases download counts & repository stars (zero telemetry).
pub async fn get_github_community_stats() -> Result<GithubCommunityStats, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(8))
        .user_agent(format!("MyDevice/{}", current))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let releases_req = client
        .get("https://api.github.com/repos/mosyahi/mydevice/releases?per_page=100")
        .send();
    let repo_req = client
        .get("https://api.github.com/repos/mosyahi/mydevice")
        .send();

    let (rel_res, repo_res) = tokio::join!(releases_req, repo_req);

    let mut total_downloads: u64 = 0;
    let mut latest_release_downloads: u64 = 0;
    let mut latest_tag = String::new();
    let mut releases_count: usize = 0;

    let rel_resp = rel_res.map_err(|e| format!("GitHub releases request failed: {e}"))?;
    if rel_resp.status().is_success() {
        if let Ok(serde_json::Value::Array(arr)) = rel_resp.json::<serde_json::Value>().await {
            releases_count = arr.len();
            for (idx, rel) in arr.iter().enumerate() {
                let mut rel_dl: u64 = 0;
                if let Some(assets) = rel["assets"].as_array() {
                    for asset in assets {
                        rel_dl = rel_dl.saturating_add(asset["download_count"].as_u64().unwrap_or(0));
                    }
                }
                total_downloads = total_downloads.saturating_add(rel_dl);
                if idx == 0 {
                    latest_release_downloads = rel_dl;
                    latest_tag = rel["tag_name"].as_str().unwrap_or("").to_string();
                }
            }
        }
    } else {
        return Err(format!("GitHub API HTTP {}", rel_resp.status().as_u16()));
    }

    let mut stars: u64 = 0;
    if let Ok(repo_resp) = repo_res {
        if repo_resp.status().is_success() {
            if let Ok(json) = repo_resp.json::<serde_json::Value>().await {
                stars = json["stargazers_count"].as_u64().unwrap_or(0);
            }
        }
    }

    Ok(GithubCommunityStats {
        total_downloads,
        latest_release_downloads,
        latest_tag,
        releases_count,
        stars,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_windows_power_plan_guids_strictly() {
        assert!(is_valid_windows_guid("381b4222-f694-41f0-9685-ff5bb260df2e"));
        assert!(!is_valid_windows_guid("381b4222-f694-41f0-9685-ff5bb260df2e;calc"));
        assert!(!is_valid_windows_guid("short-guid"));
        assert!(!is_valid_windows_guid("zzzzzzzz-zzzz-zzzz-zzzz-zzzzzzzzzzzz"));
    }

    #[test]
    fn compares_semver_versions_correctly() {
        assert!(parse_semver_tuple("v2.8.1") > parse_semver_tuple("2.8.0"));
        assert!(parse_semver_tuple("V2.10.0") > parse_semver_tuple("2.9.9"));
        assert!(!(parse_semver_tuple("v2.7.0") > parse_semver_tuple("2.8.0")));
        assert_eq!(parse_semver_tuple("v2.8.0"), parse_semver_tuple("2.8.0"));
    }

    #[test]
    fn parses_non_english_powercfg_list() {
        let sample = "\
Существующие схемы управления питанием (* Активна)
-----------------------------------
GUID Skema Daya: 381b4222-f694-41f0-9685-ff5bb260df2e  (Seimbang) *
GUID des Energieschemas: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (Höchstleistung)
電源設定 GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (省電力)
";
        let plans = parse_powercfg_list(sample);
        assert_eq!(plans.len(), 3);
        assert_eq!(plans[0].guid, "381b4222-f694-41f0-9685-ff5bb260df2e");
        assert_eq!(plans[0].name, "Seimbang");
        assert!(plans[0].is_active);
        assert_eq!(plans[1].guid, "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c");
        assert_eq!(plans[1].name, "Höchstleistung");
        assert!(!plans[1].is_active);
        assert_eq!(plans[2].guid, "a1841308-3541-4fab-bc81-f71556f20b4a");
        assert_eq!(plans[2].name, "省電力");
    }

    #[test]
    fn parses_powercfg_requests_across_categories() {
        let sample = "\
DISPLAY:
[PROCESS] \\Device\\HarddiskVolume3\\Program Files\\Google\\Chrome\\Application\\chrome.exe
Video Wake Lock

SYSTEM:
[DRIVER] Realtek High Definition Audio (HDAUDIO\\FUNC_01)
An audio stream is currently in use.
[PROCESS] \\Device\\HarddiskVolume3\\Users\\Demo\\AppData\\Local\\Discord\\app\\Discord.exe
Voice Call Active

AWAYMODE:
None.

EXECUTION:
Tidak ada.

PERFBOOST:
None.

ACTIVELOCKSCREEN:
None.
";
        let entries = parse_powercfg_requests(sample);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].category, "DISPLAY");
        assert_eq!(entries[0].caller_type, "PROCESS");
        assert_eq!(entries[0].name, "chrome.exe");
        assert_eq!(entries[0].reason, "Video Wake Lock");

        assert_eq!(entries[1].category, "SYSTEM");
        assert_eq!(entries[1].caller_type, "DRIVER");
        assert!(entries[1].reason.contains("audio stream"));

        assert_eq!(entries[2].category, "SYSTEM");
        assert_eq!(entries[2].name, "Discord.exe");
        assert_eq!(entries[2].reason, "Voice Call Active");
    }
}
