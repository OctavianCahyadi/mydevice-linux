//! 1-Click "Why Is My Laptop Slow / Hot Right Now?" Root-Cause Diagnostic Engine.
//! Runs 100% locally in < 50 ms using existing live telemetry + Registry startup count (zero PowerShell).

use crate::i18n::{is_en, tr};
use crate::models::{DiagnosticFinding, DiagnosticReport, ProcessEntry, SystemSnapshot};
use crate::monitor::{capture_snapshot, MonitorState};
use crate::security::list_startup_items;
use chrono::Local;
use std::sync::Mutex;

const PROTECTED_PROCS: &[&str] = &[
    "system",
    "system idle",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "dwm.exe",
    "svchost.exe",
    "explorer.exe",
    "msmpeng.exe",
    "mydevice.exe",
    "msedgewebview2.exe",
];

fn is_protected(name: &str) -> bool {
    let lower = name.trim().to_lowercase();
    PROTECTED_PROCS.contains(&lower.as_str())
}

fn format_gb(bytes: u64) -> String {
    let gb = bytes as f64 / 1_073_741_824.0;
    if gb >= 1.0 {
        format!("{:.1} GB", gb)
    } else {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    }
}

pub fn evaluate_diagnostics(snap: &SystemSnapshot, high_impact_startups: usize) -> DiagnosticReport {
    let en = is_en();
    let mut findings: Vec<DiagnosticFinding> = Vec::new();
    let mut score: i32 = 100;

    let max_temp_c = snap
        .temperatures
        .iter()
        .map(|t| t.celsius)
        .fold(None::<f32>, |acc, v| Some(acc.map_or(v, |a| a.max(v))));
    let disk_io_mbps = (snap.disk_read_bytes_per_sec.saturating_add(snap.disk_write_bytes_per_sec)
        as f64)
        / 1_048_576.0;

    let top_cpu_app: Option<&ProcessEntry> = snap
        .top_processes
        .iter()
        .filter(|p| {
            let l = p.name.to_lowercase();
            l != "system idle" && l != "system" && l != "mydevice.exe"
        })
        .max_by(|a, b| {
            a.cpu_usage
                .partial_cmp(&b.cpu_usage)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

    let top_ram_app: Option<&ProcessEntry> = snap
        .top_processes
        .iter()
        .filter(|p| p.name.to_lowercase() != "mydevice.exe")
        .max_by_key(|p| p.memory_bytes);

    // 1. Thermal / Overheating Check
    if let Some(temp) = max_temp_c {
        if temp >= 88.0 {
            score -= 30;
            let culprit_note = top_cpu_app
                .filter(|p| p.cpu_usage >= 15.0)
                .map(|p| {
                    if en {
                        format!(" Heavy load from {} ({:.0}% CPU) is likely driving heat.", p.name, p.cpu_usage)
                    } else {
                        format!(" Beban berat dari {} ({:.0}% CPU) kemungkinan memicu panas.", p.name, p.cpu_usage)
                    }
                })
                .unwrap_or_default();
            findings.push(DiagnosticFinding {
                id: "thermal_critical".into(),
                severity: "critical".into(),
                category: "thermal".into(),
                title: if en {
                    format!("Overheating Alert ({:.0}°C) — Thermal Throttling Risk", temp)
                } else {
                    format!("Suhu Sangat Panas ({:.0}°C) — Rawan Thermal Throttling", temp)
                },
                explanation: if en {
                    format!(
                        "Device temperature reached {:.0}°C. Windows may throttle CPU speed to cool down, causing noticeable lag.{} Check fan airflow or switch to Power Saver.",
                        temp, culprit_note
                    )
                } else {
                    format!(
                        "Suhu perangkat mencapai {:.0}°C. Windows otomatis menurunkan kecepatan CPU saat terlalu panas sehingga laptop terasa lemot.{} Pastikan ventilasi kipas tidak tertutup atau aktifkan Power Saver.",
                        temp, culprit_note
                    )
                },
                action_id: Some("power_saver".into()),
                action_label: Some(tr("Aktifkan Power Saver", "Switch to Power Saver").into()),
                action_target: None,
            });
        } else if temp >= 78.0 {
            score -= 12;
            findings.push(DiagnosticFinding {
                id: "thermal_warm".into(),
                severity: "warning".into(),
                category: "thermal".into(),
                title: if en {
                    format!("Elevated Temperature ({:.0}°C)", temp)
                } else {
                    format!("Suhu Perangkat Mulai Tinggi ({:.0}°C)", temp)
                },
                explanation: tr(
                    "Suhu di atas 78°C menandakan kipas bekerja keras. Jika tidak sedang gaming/rendering, periksa aplikasi berat di latar belakang.",
                    "Temperature above 78°C means fans are working hard. If you are not gaming or rendering, check heavy background apps.",
                )
                .into(),
                action_id: Some("power_saver".into()),
                action_label: Some(tr("Aktifkan Power Saver", "Switch to Power Saver").into()),
                action_target: None,
            });
        }
    }

    // 2. CPU Bottleneck & Top Culprit
    if snap.cpu_usage >= 50.0 {
        let is_crit = snap.cpu_usage >= 80.0;
        score -= if is_crit { 25 } else { 12 };
        if let Some(app) = top_cpu_app.filter(|a| a.cpu_usage >= 15.0) {
            let is_defender = app.name.eq_ignore_ascii_case("MsMpEng.exe");
            let can_kill = !is_protected(&app.name);
            let explanation = if is_defender {
                if en {
                    format!(
                        "CPU load is {:.0}%, mainly driven by Windows Defender ({} at {:.0}%). This is normal during background malware scans and usually settles in a few minutes.",
                        snap.cpu_usage, app.name, app.cpu_usage
                    )
                } else {
                    format!(
                        "Beban CPU {:.0}%, paling tinggi dari Windows Defender ({} sebesar {:.0}%). Ini normal saat pemindaian rutin dan biasanya turun sendiri dalam beberapa menit.",
                        snap.cpu_usage, app.name, app.cpu_usage
                    )
                }
            } else if en {
                format!(
                    "Total CPU load is {:.0}%. Primary consumer is {} using {:.0}% CPU ({} RAM).",
                    snap.cpu_usage,
                    app.name,
                    app.cpu_usage,
                    format_gb(app.memory_bytes)
                )
            } else {
                format!(
                    "Total beban CPU {:.0}%. Penyebab utamanya adalah {} yang memakai {:.0}% CPU ({} RAM).",
                    snap.cpu_usage,
                    app.name,
                    app.cpu_usage,
                    format_gb(app.memory_bytes)
                )
            };
            findings.push(DiagnosticFinding {
                id: "cpu_spike".into(),
                severity: if is_crit { "critical" } else { "warning" }.into(),
                category: "cpu".into(),
                title: if en {
                    format!("High CPU Usage ({:.0}%) — {}", snap.cpu_usage, app.name)
                } else {
                    format!("Beban CPU Tinggi ({:.0}%) — {}", snap.cpu_usage, app.name)
                },
                explanation,
                action_id: if can_kill {
                    Some("kill_app".into())
                } else {
                    Some("open_processes".into())
                },
                action_label: Some(if can_kill {
                    if en {
                        format!("Close {}", app.name)
                    } else {
                        format!("Tutup {}", app.name)
                    }
                } else {
                    tr("Lihat di Process Manager", "Inspect in Process Manager").into()
                }),
                action_target: if can_kill { Some(app.name.clone()) } else { None },
            });
        } else {
            findings.push(DiagnosticFinding {
                id: "cpu_spike".into(),
                severity: if is_crit { "critical" } else { "warning" }.into(),
                category: "cpu".into(),
                title: if en {
                    format!("High CPU Load ({:.0}%)", snap.cpu_usage)
                } else {
                    format!("Beban CPU Tinggi ({:.0}%)", snap.cpu_usage)
                },
                explanation: tr(
                    "Beban prosesor sedang padat sehingga respons aplikasi bisa melambat.",
                    "Processor load is heavily saturated, which can make apps feel sluggish.",
                )
                .into(),
                action_id: Some("open_processes".into()),
                action_label: Some(tr("Buka Process Manager", "Open Process Manager").into()),
                action_target: None,
            });
        }
    }

    // 3. RAM & Swap Pressure
    if snap.memory_percent >= 78.0 {
        let is_crit = snap.memory_percent >= 88.0;
        score -= if is_crit { 25 } else { 12 };
        let hog_note = top_ram_app
            .map(|p| {
                if en {
                    format!(" Largest consumer: {} ({}).", p.name, format_gb(p.memory_bytes))
                } else {
                    format!(" Pemakai terbesar: {} ({}).", p.name, format_gb(p.memory_bytes))
                }
            })
            .unwrap_or_default();
        findings.push(DiagnosticFinding {
            id: "ram_pressure".into(),
            severity: if is_crit { "critical" } else { "warning" }.into(),
            category: "ram".into(),
            title: if en {
                format!("High Memory Usage ({:.0}%)", snap.memory_percent)
            } else {
                format!("Penggunaan RAM Penuh ({:.0}%)", snap.memory_percent)
            },
            explanation: if en {
                format!(
                    "RAM is {} used out of {} (only {} free).{} Trimming idle memory working sets can immediately free headroom.",
                    format_gb(snap.memory_used),
                    format_gb(snap.memory_total),
                    format_gb(snap.memory_available),
                    hog_note
                )
            } else {
                format!(
                    "RAM terpakai {} dari {} (sisa {}).{} Trim RAM aman dapat langsung membebaskan memori yang mengendap.",
                    format_gb(snap.memory_used),
                    format_gb(snap.memory_total),
                    format_gb(snap.memory_available),
                    hog_note
                )
            },
            action_id: Some("trim_ram".into()),
            action_label: Some(tr("Trim RAM Sekarang", "Trim RAM Now").into()),
            action_target: None,
        });
    }

    // 4. Physical Disk I/O Spike
    if disk_io_mbps >= 80.0 {
        score -= 10;
        findings.push(DiagnosticFinding {
            id: "disk_io_spike".into(),
            severity: "warning".into(),
            category: "disk".into(),
            title: if en {
                format!("Heavy Disk I/O Activity ({:.0} MB/s)", disk_io_mbps)
            } else {
                format!("Aktivitas Disk Sangat Padat ({:.0} MB/s)", disk_io_mbps)
            },
            explanation: tr(
                "Disk sedang melakukan baca/tulis besar (biasanya Windows Update, ekstraksi file, atau antivirus scan) yang dapat membuat aplikasi terasa tersendat.",
                "Storage is under heavy read/write load (often Windows Update, file extraction, or antivirus scans), which can cause UI stutters.",
            )
            .into(),
            action_id: Some("open_processes".into()),
            action_label: Some(tr("Cek Proses Disk", "Inspect Disk Processes").into()),
            action_target: None,
        });
    }

    // 5. Low Drive C: Free Space
    if let Some(c_drive) = snap
        .disks
        .iter()
        .find(|d| d.mount_point.to_uppercase().starts_with("C:"))
    {
        let free_gb = c_drive.available_space as f64 / 1_073_741_824.0;
        if free_gb < 15.0 || c_drive.used_percent >= 90.0 {
            let is_crit = free_gb < 8.0 || c_drive.used_percent >= 95.0;
            score -= if is_crit { 20 } else { 10 };
            findings.push(DiagnosticFinding {
                id: "disk_c_low".into(),
                severity: if is_crit { "critical" } else { "warning" }.into(),
                category: "disk".into(),
                title: if en {
                    format!("System Drive C: Running Low ({:.1} GB Free)", free_gb)
                } else {
                    format!("Ruang Drive C: Hampir Penuh (Sisa {:.1} GB)", free_gb)
                },
                explanation: tr(
                    "Drive C: yang hampir penuh memperlambat Windows pagefile, SSD wear-leveling, dan update aplikasi. Bersihkan cache aman sekarang.",
                    "A nearly full Drive C: slows down the Windows pagefile, SSD performance, and app updates. Run a safe cleanup now.",
                )
                .into(),
                action_id: Some("quick_clean".into()),
                action_label: Some(tr("Quick Clean Aman", "Run Safe Quick Clean").into()),
                action_target: None,
            });
        }
    }

    // 6. Heavy Startup Bloat
    if high_impact_startups >= 4 {
        score -= 8;
        findings.push(DiagnosticFinding {
            id: "startup_bloat".into(),
            severity: "warning".into(),
            category: "startup".into(),
            title: if en {
                format!("{} Heavy Apps Launch Automatically at Boot", high_impact_startups)
            } else {
                format!("{} Aplikasi Berat Otomatis Jalan Saat Boot", high_impact_startups)
            },
            explanation: tr(
                "Banyak aplikasi berat (browser/launcher/sync) aktif otomatis saat Windows menyala sehingga boot terasa lama dan RAM cepat penuh.",
                "Multiple heavy apps (browsers/launchers/sync clients) start automatically with Windows, slowing boot time and consuming idle RAM.",
            )
            .into(),
            action_id: Some("open_startup".into()),
            action_label: Some(tr("Kelola Startup", "Manage Startup").into()),
            action_target: None,
        });
    }

    // 7. All Healthy!
    let final_score = score.clamp(10, 100) as u8;
    let (verdict, summary) = if findings.is_empty() {
        findings.push(DiagnosticFinding {
            id: "all_healthy".into(),
            severity: "ok".into(),
            category: "cpu".into(),
            title: tr(
                "Semua Sensor Hardware & Performa Normal",
                "All Hardware & Performance Sensors Look Healthy",
            )
            .into(),
            explanation: if en {
                format!(
                    "CPU ({:.0}%), RAM ({:.0}%), Disk I/O ({:.1} MB/s), and system storage all look balanced with no bottlenecks detected.",
                    snap.cpu_usage, snap.memory_percent, disk_io_mbps
                )
            } else {
                format!(
                    "CPU ({:.0}%), RAM ({:.0}%), Disk I/O ({:.1} MB/s), dan kapasitas Drive C: semua dalam batas aman tanpa bottleneck.",
                    snap.cpu_usage, snap.memory_percent, disk_io_mbps
                )
            },
            action_id: None,
            action_label: None,
            action_target: None,
        });
        (
            tr("Performa Prima", "Optimal Performance").to_string(),
            tr(
                "Tidak ditemukan penyebab lemot atau overheating saat ini.",
                "No lag or overheating bottlenecks detected right now.",
            )
            .to_string(),
        )
    } else if findings.iter().any(|f| f.severity == "critical") {
        let count = findings.len();
        (
            tr("Perlu Tindakan Segera", "Action Recommended").to_string(),
            if en {
                format!(
                    "Found {} bottleneck(s) actively slowing down or heating up your device. Use the 1-click fixes below.",
                    count
                )
            } else {
                format!(
                    "Ditemukan {} penyebab utama yang bikin laptop terasa lemot atau panas. Klik tombol solusi di bawah.",
                    count
                )
            },
        )
    } else {
        let count = findings.len();
        (
            tr("Cukup Baik — Ada Beberapa Catatan", "Fair — Minor Bottlenecks Found").to_string(),
            if en {
                format!(
                    "Detected {} optimization point(s) to make your device cooler and more responsive.",
                    count
                )
            } else {
                format!(
                    "Terdeteksi {} hal yang bisa dioptimalkan agar laptop lebih adem dan responsif.",
                    count
                )
            },
        )
    };

    DiagnosticReport {
        health_score: final_score,
        verdict,
        summary,
        cpu_usage: snap.cpu_usage,
        ram_percent: snap.memory_percent,
        max_temp_c,
        disk_io_mbps: (disk_io_mbps * 10.0).round() / 10.0,
        generated_at: Local::now().format("%H:%M:%S").to_string(),
        findings,
    }
}

pub fn run_quick_diagnostics(state: &Mutex<MonitorState>) -> Result<DiagnosticReport, String> {
    let snap = capture_snapshot(state)?;
    let startups = list_startup_items();
    let high_impact = startups.iter().filter(|s| s.impact == "High").count();
    Ok(evaluate_diagnostics(&snap, high_impact))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{DiskEntry, TempReading};

    fn dummy_snapshot(cpu: f32, ram: f32, temp: Option<f32>, c_free_gb: u64) -> SystemSnapshot {
        SystemSnapshot {
            timestamp: 0,
            hostname: "TEST-PC".into(),
            os_version: "Windows 11".into(),
            kernel_version: "26100".into(),
            uptime_secs: 3600,
            username: "user".into(),
            is_admin: false,
            cpu_brand: "Test CPU".into(),
            cpu_usage: cpu,
            cpu_frequency_mhz: 3200,
            cpu_cores: vec![cpu; 8],
            physical_cores: 4,
            memory_total: 16 * 1_073_741_824,
            memory_used: ((ram / 100.0) * (16.0 * 1_073_741_824.0)) as u64,
            memory_available: (((100.0 - ram) / 100.0) * (16.0 * 1_073_741_824.0)) as u64,
            memory_percent: ram,
            swap_total: 0,
            swap_used: 0,
            disks: vec![DiskEntry {
                name: "Local Disk".into(),
                mount_point: "C:\\".into(),
                file_system: "NTFS".into(),
                kind: "SSD".into(),
                total_space: 500 * 1_073_741_824,
                available_space: c_free_gb * 1_073_741_824,
                used_space: (500 - c_free_gb) * 1_073_741_824,
                used_percent: ((500 - c_free_gb) as f32 / 500.0) * 100.0,
                is_removable: false,
            }],
            disk_read_bytes_per_sec: 0,
            disk_write_bytes_per_sec: 0,
            net_rx_bytes_per_sec: 0,
            net_tx_bytes_per_sec: 0,
            net_total_rx: 0,
            net_total_tx: 0,
            process_count: 150,
            battery: None,
            gpu: None,
            temperatures: temp
                .map(|c| vec![TempReading { label: "CPU".into(), celsius: c }])
                .unwrap_or_default(),
            top_processes: vec![ProcessEntry {
                pid: 4242,
                parent_pid: None,
                name: "node.exe".into(),
                cpu_usage: cpu,
                memory_bytes: 4 * 1_073_741_824,
                disk_read_bytes: 0,
                disk_written_bytes: 0,
                exe_path: "C:\\Program Files\\nodejs\\node.exe".into(),
                status: "Run".into(),
            }],
        }
    }

    #[test]
    fn diagnoses_healthy_system_with_full_score() {
        let snap = dummy_snapshot(12.0, 42.0, Some(52.0), 180);
        let rep = evaluate_diagnostics(&snap, 1);
        assert_eq!(rep.health_score, 100);
        assert_eq!(rep.findings.len(), 1);
        assert_eq!(rep.findings[0].id, "all_healthy");
    }

    #[test]
    fn diagnoses_overheating_cpu_ram_and_low_disk_with_actions() {
        let snap = dummy_snapshot(91.0, 92.0, Some(93.0), 5);
        let rep = evaluate_diagnostics(&snap, 5);
        assert!(rep.health_score < 40);
        assert!(rep.findings.iter().any(|f| f.id == "thermal_critical"));
        assert!(rep
            .findings
            .iter()
            .any(|f| f.id == "cpu_spike" && f.action_target.as_deref() == Some("node.exe")));
        assert!(rep.findings.iter().any(|f| f.id == "ram_pressure" && f.action_id.as_deref() == Some("trim_ram")));
        assert!(rep.findings.iter().any(|f| f.id == "disk_c_low" && f.action_id.as_deref() == Some("quick_clean")));
        assert!(rep.findings.iter().any(|f| f.id == "startup_bloat"));
    }
}
