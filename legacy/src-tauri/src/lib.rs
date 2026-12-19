mod diagnostics;
mod file_lock;
mod history;
mod i18n;
mod models;
mod monitor;
mod network_shield;
mod security;
mod storage;
mod tools;
mod tray_icon;
mod win_telemetry;

use models::{
    ActionResponse, AppBandwidthEntry, BatteryHealthReport, CleanResult, CleanerCategory,
    DevJunkScanResult, DiagnosticReport, DiskHealthInfo, DnsStatusReport, DuplicateScanResult,
    FileLockReport, FileSecurityReport, FirewallRuleItem, GithubCommunityStats, HardwareSpec,
    HistoryPoint, HostsReport,
    InstalledApp, LanDevice, NetworkConnection, NetworkDiagnostics, PowerPlanInfo,
    PrivacyAccessEntry, PrivacyTweakItem, ProcessEntry, RamTrimResult, ScheduledTaskItem,
    SecurityAuditReport, StartupItem, StorageAnalysis, SuspiciousProcess, SystemEventItem,
    SystemSnapshot, UpdateCheckResult, WakeLockReport, WingetUpgradeList,
};
use monitor::{MonitorState, TrayLiveMetric};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;

struct TrayMenuItems {
    show: MenuItem<Wry>,
    diagnose: MenuItem<Wry>,
    trim_ram: MenuItem<Wry>,
    tray_temp: MenuItem<Wry>,
    quit: MenuItem<Wry>,
}

struct TrayMenuState {
    items: Mutex<Option<TrayMenuItems>>,
}

impl TrayMenuState {
    fn new() -> Self {
        Self {
            items: Mutex::new(None),
        }
    }

    fn apply_language(&self, en: bool) {
        if let Ok(guard) = self.items.lock() {
            if let Some(items) = guard.as_ref() {
                let _ = items.show.set_text(if en {
                    "Open MyDevice (Ctrl+Shift+M)"
                } else {
                    "Buka MyDevice (Ctrl+Shift+M)"
                });
                let _ = items.diagnose.set_text(if en {
                    "Quick Diagnose (Slow / Hot?)"
                } else {
                    "Diagnosa Cepat (Lemot / Panas?)"
                });
                let _ = items.trim_ram.set_text(if en {
                    "Safe RAM Trim"
                } else {
                    "Trim RAM Aman"
                });
                let _ = items.tray_temp.set_text(if en {
                    "Taskbar Temp (Core Temp)"
                } else {
                    "Suhu di Taskbar (Core Temp)"
                });
                let _ = items.quit.set_text(if en { "Quit" } else { "Keluar" });
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayIconRenderKey {
    DefaultLogo,
    TempC(i32),
    CpuPct(i32),
}

struct TrayTempState {
    enabled: AtomicBool,
    last_key: Mutex<Option<TrayIconRenderKey>>,
}

impl TrayTempState {
    fn new(enabled: bool) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            last_key: Mutex::new(None),
        }
    }
}

fn apply_tray_live_metric(
    app: &AppHandle,
    tray_state: &TrayTempState,
    metric: &TrayLiveMetric,
    force_icon: bool,
) {
    let Some(tray) = app.tray_by_id("main_tray") else {
        return;
    };

    let temp_part = metric
        .primary_temp_c
        .map(|t| {
            if metric.temp_label.is_empty() {
                format!("{:.0}°C · ", t)
            } else {
                let short_lbl: String = metric.temp_label.chars().take(22).collect();
                format!("{:.0}°C ({}) · ", t, short_lbl)
            }
        })
        .unwrap_or_default();
    let gpu_part = metric
        .gpu_percent
        .map(|u| format!(" · GPU {:.0}%", u))
        .unwrap_or_default();
    let bat_part = metric
        .battery_percent
        .map(|b| format!(" · Bat {}%", b))
        .unwrap_or_default();
    let raw_tip = format!(
        "MyDevice — {}CPU {:.0}% · RAM {:.0}% ({:.1}/{:.1} GB){}{}",
        temp_part,
        metric.cpu_percent,
        metric.ram_percent,
        metric.mem_used_gb,
        metric.mem_total_gb,
        gpu_part,
        bat_part
    );
    // Windows NOTIFYICONDATAW.szTip holds at most 127 UTF-16 code units + null terminator
    let mut tip = String::new();
    let mut utf16_len = 0usize;
    for ch in raw_tip.chars() {
        let clen = ch.len_utf16();
        if utf16_len + clen > 127 {
            break;
        }
        tip.push(ch);
        utf16_len += clen;
    }
    let _ = tray.set_tooltip(Some(tip));

    let enabled = tray_state.enabled.load(Ordering::Relaxed);
    let desired_key = if !enabled {
        TrayIconRenderKey::DefaultLogo
    } else if let Some(temp_c) = metric.primary_temp_c {
        TrayIconRenderKey::TempC(temp_c.round() as i32)
    } else {
        TrayIconRenderKey::CpuPct(metric.cpu_percent.round() as i32)
    };

    let should_update = if let Ok(mut guard) = tray_state.last_key.lock() {
        if force_icon || *guard != Some(desired_key) {
            *guard = Some(desired_key);
            true
        } else {
            false
        }
    } else {
        force_icon
    };

    if should_update {
        match desired_key {
            TrayIconRenderKey::DefaultLogo => {
                if let Some(icon) = app.default_window_icon() {
                    let _ = tray.set_icon(Some(icon.clone()));
                }
            }
            TrayIconRenderKey::TempC(v) => {
                let _ = tray.set_icon(Some(tray_icon::build_temperature_tray_image(v as f32)));
            }
            TrayIconRenderKey::CpuPct(v) => {
                let _ = tray.set_icon(Some(tray_icon::build_cpu_fallback_tray_image(v as f32)));
            }
        }
    }
}

fn attach_main_window_handlers(win: &tauri::WebviewWindow) {
    let win_clone = win.clone();
    let was_minimized = AtomicBool::new(false);
    win.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            // Keep MyDevice & live taskbar temperature running cleanly in System Tray on X / Alt+F4
            api.prevent_close();
            let _ = win_clone.hide();
            let _ = win_clone.emit("mydevice://visibility", false);
            schedule_background_memory_trim();
        }
        WindowEvent::Resized(_) | WindowEvent::Focused(_) => {
            let is_min = win_clone.is_minimized().unwrap_or(false);
            let visible = win_clone.is_visible().unwrap_or(true) && !is_min;
            let _ = win_clone.emit("mydevice://visibility", visible);
            let prev_min = was_minimized.swap(is_min, Ordering::Relaxed);
            if is_min && !prev_min {
                schedule_background_memory_trim();
            }
        }
        _ => {}
    });
}

fn show_main_window_internal(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        let _ = win.emit("mydevice://visibility", true);
        return;
    }

    // Defensive recovery: if the main window was ever destroyed unexpectedly, recreate it off the UI thread
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(win) = handle.get_webview_window("main") {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
            let _ = win.emit("mydevice://visibility", true);
            return;
        }
        let mut builder =
            WebviewWindowBuilder::new(&handle, "main", WebviewUrl::App("index.html".into()))
                .title("MyDevice — System Monitor, Cleaner & Security")
                .inner_size(1340.0, 860.0)
                .min_inner_size(1024.0, 680.0)
                .resizable(true)
                .decorations(false)
                .center();
        if let Some(icon) = handle.default_window_icon() {
            if let Ok(b) = builder.icon(icon.clone()) {
                builder = b;
            } else {
                return;
            }
        }
        if let Ok(win) = builder.build() {
            attach_main_window_handlers(&win);
            let _ = win.show();
            let _ = win.set_focus();
            let _ = win.emit("mydevice://visibility", true);
        }
    });
}

fn schedule_background_memory_trim() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(180));
        let _ = win_telemetry::trim_self_and_webview_memory();
    });
}

fn hide_main_window_internal(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
        let _ = win.emit("mydevice://visibility", false);
        schedule_background_memory_trim();
    }
}

fn toggle_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(true);
        let minimized = win.is_minimized().unwrap_or(false);
        if visible && !minimized {
            hide_main_window_internal(app);
        } else {
            show_main_window_internal(app);
        }
    } else {
        show_main_window_internal(app);
    }
}

fn set_widget_visible_internal(app: &AppHandle, visible: bool) -> Result<bool, String> {
    if !visible {
        if let Some(win) = app.get_webview_window("widget") {
            let _ = win.emit("mydevice://widget-visibility", false);
            let _ = win.hide();
        }
        return Ok(false);
    }

    if let Some(win) = app.get_webview_window("widget") {
        let _ = win.show();
        let _ = win.set_focus();
        let _ = win.emit("mydevice://widget-visibility", true);
        return Ok(true);
    }

    // IMPORTANT: Must be invoked off the main Win32 UI thread (from async command or spawned task)
    // to avoid Windows WebView2 CreateCoreWebView2Controller deadlock.
    let mut builder = WebviewWindowBuilder::new(app, "widget", WebviewUrl::App("index.html".into()))
        .title("MyDevice HUD")
        .inner_size(356.0, 146.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .background_color(tauri::window::Color(14, 18, 26, 255))
        .initialization_script("window.__MYDEVICE_WIDGET__ = true;")
        .center();

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone()).map_err(|e| e.to_string())?;
    }

    let win = builder
        .build()
        .map_err(|e| format!("Gagal membuat Mini Widget: {e}"))?;
    let widget_clone = win.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = widget_clone.emit("mydevice://widget-visibility", false);
            let _ = widget_clone.hide();
        }
    });
    let _ = win.show();
    let _ = win.emit("mydevice://widget-visibility", true);
    Ok(true)
}

fn toggle_widget_internal(app: &AppHandle) -> Result<bool, String> {
    let currently_visible = app
        .get_webview_window("widget")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    set_widget_visible_internal(app, !currently_visible)
}

#[tauri::command]
async fn get_system_snapshot(
    app: AppHandle,
    state: State<'_, Arc<Mutex<MonitorState>>>,
    tray_state: State<'_, Arc<TrayTempState>>,
) -> Result<SystemSnapshot, String> {
    let st = Arc::clone(state.inner());
    let snap = tauri::async_runtime::spawn_blocking(move || monitor::capture_snapshot(&st))
        .await
        .map_err(|e| format!("Gagal mengambil snapshot: {e}"))??;

    // Keep live System Tray temperature icon & tooltip in sync immediately on dashboard ticks
    let live_metric = TrayLiveMetric {
        primary_temp_c: snap.temperatures.first().map(|t| t.celsius),
        temp_label: snap
            .temperatures
            .first()
            .map(|t| t.label.clone())
            .unwrap_or_default(),
        cpu_percent: snap.cpu_usage,
        ram_percent: snap.memory_percent,
        mem_used_gb: snap.memory_used as f64 / 1_073_741_824.0,
        mem_total_gb: snap.memory_total as f64 / 1_073_741_824.0,
        gpu_percent: snap.gpu.as_ref().and_then(|g| g.utilization_percent),
        battery_percent: snap.battery.as_ref().map(|b| b.percent),
    };
    apply_tray_live_metric(&app, tray_state.inner(), &live_metric, false);

    Ok(snap)
}

#[tauri::command]
async fn set_tray_temp_mode(
    app: AppHandle,
    enabled: bool,
    state: State<'_, Arc<Mutex<MonitorState>>>,
    tray_state: State<'_, Arc<TrayTempState>>,
) -> Result<bool, String> {
    tray_state.enabled.store(enabled, Ordering::Relaxed);
    let st = Arc::clone(state.inner());
    let ts = Arc::clone(tray_state.inner());
    if let Ok(Ok(metric)) =
        tauri::async_runtime::spawn_blocking(move || monitor::sample_tray_live_metric(&st)).await
    {
        apply_tray_live_metric(&app, &ts, &metric, true);
    } else if !enabled {
        if let Some(tray) = app.tray_by_id("main_tray") {
            if let Some(icon) = app.default_window_icon() {
                let _ = tray.set_icon(Some(icon.clone()));
            }
        }
    }
    Ok(enabled)
}

#[tauri::command]
fn get_tray_temp_mode(tray_state: State<'_, Arc<TrayTempState>>) -> bool {
    tray_state.enabled.load(Ordering::Relaxed)
}

#[tauri::command]
async fn get_processes(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<Vec<ProcessEntry>, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || monitor::list_processes(&st))
        .await
        .map_err(|e| format!("Gagal membaca proses: {e}"))?
}

#[tauri::command]
async fn kill_process(
    state: State<'_, Arc<Mutex<MonitorState>>>,
    pid: u32,
    kill_tree: Option<bool>,
) -> Result<String, String> {
    let st = Arc::clone(state.inner());
    let tree = kill_tree.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || monitor::kill_process_by_pid(&st, pid, tree))
        .await
        .map_err(|e| format!("Gagal menghentikan proses: {e}"))?
}

#[tauri::command]
async fn kill_app_by_name(
    state: State<'_, Arc<Mutex<MonitorState>>>,
    name: String,
) -> Result<String, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || monitor::kill_all_processes_by_name(&st, &name))
        .await
        .map_err(|e| format!("Gagal menutup aplikasi: {e}"))?
}

#[tauri::command]
async fn trim_ram(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<RamTrimResult, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || monitor::trim_ram_safe(&st))
        .await
        .map_err(|e| format!("Gagal melakukan RAM Trim: {e}"))?
}

#[tauri::command]
async fn get_app_bandwidth(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<Vec<AppBandwidthEntry>, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || security::get_app_bandwidth(&st))
        .await
        .map_err(|e| format!("Gagal membaca bandwidth per aplikasi: {e}"))?
}

#[tauri::command]
async fn get_telemetry_history(
    state: State<'_, Arc<Mutex<MonitorState>>>,
    hours: Option<u32>,
) -> Result<Vec<HistoryPoint>, String> {
    let st = Arc::clone(state.inner());
    let h = hours.unwrap_or(24);
    tauri::async_runtime::spawn_blocking(move || monitor::get_telemetry_history(&st, h))
        .await
        .map_err(|e| format!("Gagal membaca riwayat telemetri: {e}"))?
}

#[tauri::command]
async fn scan_cleaner() -> Result<Vec<CleanerCategory>, String> {
    tauri::async_runtime::spawn_blocking(storage::scan_cleaner_targets)
        .await
        .map_err(|e| format!("Scan cleaner gagal: {e}"))
}

#[tauri::command]
async fn scan_quick_cleaner_bytes() -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(storage::scan_quick_cleaner_bytes)
        .await
        .map_err(|e| format!("Gagal menghitung estimasi cache: {e}"))
}

#[tauri::command]
async fn run_cleaner(category_ids: Vec<String>) -> Result<CleanResult, String> {
    tauri::async_runtime::spawn_blocking(move || storage::execute_clean(category_ids))
        .await
        .map_err(|e| format!("Proses pembersihan gagal: {e}"))
}

#[tauri::command]
async fn analyze_storage(path: String) -> Result<StorageAnalysis, String> {
    tauri::async_runtime::spawn_blocking(move || storage::analyze_storage_path(&path))
        .await
        .map_err(|e| format!("Analisis storage gagal: {e}"))?
}

#[tauri::command]
async fn find_duplicates(path: String, min_size_kb: u64) -> Result<DuplicateScanResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        storage::find_duplicate_files(&path, min_size_kb.saturating_mul(1024))
    })
    .await
    .map_err(|e| format!("Pencarian duplikat gagal: {e}"))?
}

#[tauri::command]
async fn scan_dev_junk(path: String) -> Result<DevJunkScanResult, String> {
    tauri::async_runtime::spawn_blocking(move || storage::scan_dev_project_junk(&path))
        .await
        .map_err(|e| format!("Scan project dev gagal: {e}"))?
}

#[tauri::command]
async fn get_installed_apps() -> Result<Vec<InstalledApp>, String> {
    tauri::async_runtime::spawn_blocking(storage::list_installed_apps)
        .await
        .map_err(|e| format!("Gagal membaca daftar aplikasi terpasang: {e}"))
}

#[tauri::command]
async fn uninstall_app(uninstall_string: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || storage::launch_uninstaller(&uninstall_string))
        .await
        .map_err(|e| format!("Gagal membuka uninstaller: {e}"))?
}

#[tauri::command]
async fn move_to_trash(paths: Vec<String>) -> Result<CleanResult, String> {
    tauri::async_runtime::spawn_blocking(move || storage::move_paths_to_trash(paths))
        .await
        .map_err(|e| format!("Gagal memindahkan file ke Recycle Bin: {e}"))?
}

#[tauri::command]
async fn find_file_locks(path: String) -> Result<FileLockReport, String> {
    tauri::async_runtime::spawn_blocking(move || file_lock::find_file_locks(&path))
        .await
        .map_err(|e| format!("Gagal mendeteksi pengunci file: {e}"))?
}

#[tauri::command]
async fn check_winget_updates() -> Result<WingetUpgradeList, String> {
    tauri::async_runtime::spawn_blocking(storage::check_winget_updates)
        .await
        .map_err(|e| format!("Gagal memeriksa pembaruan Winget: {e}"))
}

#[tauri::command]
async fn upgrade_winget_app(package_id: String) -> Result<ActionResponse, String> {
    tauri::async_runtime::spawn_blocking(move || storage::upgrade_winget_app(&package_id))
        .await
        .map_err(|e| format!("Gagal memperbarui aplikasi via Winget: {e}"))?
}

#[tauri::command]
async fn inspect_hosts_file() -> Result<HostsReport, String> {
    tauri::async_runtime::spawn_blocking(network_shield::inspect_hosts_file)
        .await
        .map_err(|e| format!("Gagal memeriksa file hosts: {e}"))?
}

#[tauri::command]
async fn clean_suspicious_hosts() -> Result<ActionResponse, String> {
    tauri::async_runtime::spawn_blocking(network_shield::clean_suspicious_hosts)
        .await
        .map_err(|e| format!("Gagal membersihkan file hosts: {e}"))?
}

#[tauri::command]
async fn get_dns_status(run_benchmark: Option<bool>) -> Result<DnsStatusReport, String> {
    let bench = run_benchmark.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        network_shield::get_dns_status_and_benchmark(bench)
    })
    .await
    .map_err(|e| format!("Gagal memeriksa DNS: {e}"))
}

#[tauri::command]
async fn apply_dns_preset(
    interface_alias: String,
    preset_id: String,
) -> Result<ActionResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        network_shield::apply_dns_preset(&interface_alias, &preset_id)
    })
    .await
    .map_err(|e| format!("Gagal mengubah DNS: {e}"))?
}

#[tauri::command]
async fn get_wake_locks() -> Result<WakeLockReport, String> {
    tauri::async_runtime::spawn_blocking(tools::get_wake_locks)
        .await
        .map_err(|e| format!("Gagal memeriksa wake-lock: {e}"))
}

#[tauri::command]
async fn run_security_audit() -> Result<SecurityAuditReport, String> {
    tauri::async_runtime::spawn_blocking(security::run_security_audit)
        .await
        .map_err(|e| format!("Audit keamanan gagal: {e}"))
}

#[tauri::command]
async fn get_startup_items() -> Result<Vec<StartupItem>, String> {
    tauri::async_runtime::spawn_blocking(security::list_startup_items)
        .await
        .map_err(|e| format!("Gagal membaca daftar startup: {e}"))
}

#[tauri::command]
async fn delete_startup_item(id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || security::remove_startup_item(&id))
        .await
        .map_err(|e| format!("Gagal menghapus startup: {e}"))?
}

#[tauri::command]
async fn get_network_connections(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<Vec<NetworkConnection>, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || security::list_network_connections(&st))
        .await
        .map_err(|e| format!("Gagal membaca koneksi jaringan: {e}"))?
}

#[tauri::command]
async fn scan_suspicious_processes(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<Vec<SuspiciousProcess>, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || security::scan_suspicious_processes(&st))
        .await
        .map_err(|e| format!("Scan proses mencurigakan gagal: {e}"))?
}

#[tauri::command]
async fn get_scheduled_tasks() -> Result<Vec<ScheduledTaskItem>, String> {
    tauri::async_runtime::spawn_blocking(security::list_scheduled_tasks)
        .await
        .map_err(|e| format!("Gagal membaca Scheduled Tasks: {e}"))?
}

#[tauri::command]
async fn get_privacy_access(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<Vec<PrivacyAccessEntry>, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || security::list_privacy_access(&st))
        .await
        .map_err(|e| format!("Gagal membaca log privasi: {e}"))
}

#[tauri::command]
async fn get_network_diagnostics() -> Result<NetworkDiagnostics, String> {
    tauri::async_runtime::spawn_blocking(security::get_network_diagnostics)
        .await
        .map_err(|e| format!("Gagal membaca diagnosa Wi-Fi/Ping: {e}"))
}

#[tauri::command]
async fn get_system_events() -> Result<Vec<SystemEventItem>, String> {
    tauri::async_runtime::spawn_blocking(security::list_system_events)
        .await
        .map_err(|e| format!("Gagal membaca Event Log: {e}"))?
}

#[tauri::command]
async fn scan_file_security(
    path: String,
    vt_api_key: Option<String>,
) -> Result<FileSecurityReport, String> {
    security::inspect_file_security(path, vt_api_key).await
}

#[tauri::command]
async fn list_firewall_blocks() -> Result<Vec<FirewallRuleItem>, String> {
    tauri::async_runtime::spawn_blocking(security::list_firewall_blocks)
        .await
        .map_err(|e| format!("Gagal membaca Firewall: {e}"))?
}

#[tauri::command]
async fn block_app_firewall(exe_path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || security::block_app_firewall(&exe_path))
        .await
        .map_err(|e| format!("Gagal memblokir aplikasi: {e}"))?
}

#[tauri::command]
async fn unblock_app_firewall(display_name: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || security::unblock_app_firewall(&display_name))
        .await
        .map_err(|e| format!("Gagal membuka blokir: {e}"))?
}

#[tauri::command]
async fn scan_lan_devices() -> Result<Vec<LanDevice>, String> {
    tauri::async_runtime::spawn_blocking(security::scan_lan_devices)
        .await
        .map_err(|e| format!("Gagal memindai perangkat LAN: {e}"))?
}

#[tauri::command]
async fn get_privacy_tweaks() -> Result<Vec<PrivacyTweakItem>, String> {
    tauri::async_runtime::spawn_blocking(tools::get_privacy_tweaks)
        .await
        .map_err(|e| format!("Gagal membaca pengaturan privasi: {e}"))
}

#[tauri::command]
async fn set_privacy_tweak(id: String, harden: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || tools::set_privacy_tweak(&id, harden))
        .await
        .map_err(|e| format!("Gagal mengubah pengaturan privasi: {e}"))?
}

#[tauri::command]
async fn restore_privacy_defaults() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(tools::restore_privacy_defaults)
        .await
        .map_err(|e| format!("Gagal mereset privasi: {e}"))?
}

#[tauri::command]
async fn check_github_updates() -> Result<UpdateCheckResult, String> {
    tools::check_github_updates().await
}

#[tauri::command]
async fn get_github_community_stats() -> Result<GithubCommunityStats, String> {
    tools::get_github_community_stats().await
}

#[tauri::command]
async fn get_hardware_spec() -> Result<HardwareSpec, String> {
    tauri::async_runtime::spawn_blocking(tools::get_hardware_spec)
        .await
        .map_err(|e| format!("Gagal membaca spesifikasi hardware: {e}"))?
}

#[tauri::command]
async fn get_disk_health() -> Result<Vec<DiskHealthInfo>, String> {
    tauri::async_runtime::spawn_blocking(tools::get_disk_health)
        .await
        .map_err(|e| format!("Gagal membaca kesehatan SSD/HDD: {e}"))?
}

#[tauri::command]
async fn get_power_plans() -> Result<Vec<PowerPlanInfo>, String> {
    tauri::async_runtime::spawn_blocking(tools::get_power_plans)
        .await
        .map_err(|e| format!("Gagal membaca Power Plan: {e}"))?
}

#[tauri::command]
async fn set_power_plan(guid: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || tools::set_power_plan(&guid))
        .await
        .map_err(|e| format!("Gagal mengganti Power Plan: {e}"))?
}

#[tauri::command]
fn get_autostart() -> bool {
    tools::get_autostart_enabled()
}

#[tauri::command]
fn set_autostart(enabled: bool) -> Result<String, String> {
    tools::set_autostart_enabled(enabled)
}

#[tauri::command]
async fn export_health_report(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<String, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || tools::export_health_report(&st))
        .await
        .map_err(|e| format!("Gagal membuat laporan kesehatan: {e}"))?
}

#[tauri::command]
async fn get_battery_health() -> Result<BatteryHealthReport, String> {
    tauri::async_runtime::spawn_blocking(tools::get_battery_health)
        .await
        .map_err(|e| format!("Gagal membaca laporan baterai: {e}"))?
}

#[tauri::command]
fn open_in_explorer(path: String) -> Result<String, String> {
    tools::open_path_in_explorer(&path)
}

#[tauri::command]
async fn run_quick_action(app: AppHandle, action: String) -> Result<ActionResponse, String> {
    let is_restart = action == "restart_as_admin";
    let res = tauri::async_runtime::spawn_blocking(move || tools::run_quick_action(&action))
        .await
        .map_err(|e| format!("Aksi gagal dijalankan: {e}"))??;
    if is_restart && res.ok {
        // Exit cleanly via Tauri AppHandle so the tray icon drops cleanly and releases the single-instance lock
        let handle = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            handle.exit(0);
        });
    }
    Ok(res)
}

#[tauri::command]
fn get_user_home() -> String {
    std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".to_string())
}

#[tauri::command]
fn hide_to_tray(window: tauri::Window) -> Result<(), String> {
    let _ = window.emit("mydevice://visibility", false);
    let res = window.hide().map_err(|e| e.to_string());
    if res.is_ok() {
        schedule_background_memory_trim();
    }
    res
}

#[tauri::command]
async fn toggle_widget(app: AppHandle) -> Result<bool, String> {
    toggle_widget_internal(&app)
}

#[tauri::command]
async fn set_widget_visible(app: AppHandle, visible: bool) -> Result<bool, String> {
    set_widget_visible_internal(&app, visible)
}

#[tauri::command]
fn is_widget_visible(app: AppHandle) -> bool {
    app.get_webview_window("widget")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

#[tauri::command]
fn show_main_window(app: AppHandle) {
    show_main_window_internal(&app);
}

#[tauri::command]
async fn run_quick_diagnostics(
    state: State<'_, Arc<Mutex<MonitorState>>>,
) -> Result<DiagnosticReport, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || diagnostics::run_quick_diagnostics(&st))
        .await
        .map_err(|e| format!("Gagal menjalankan diagnosa: {e}"))?
}

#[tauri::command]
async fn find_running_matching_app(
    state: State<'_, Arc<Mutex<MonitorState>>>,
    exe_names: Vec<String>,
) -> Result<Option<String>, String> {
    let st = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || monitor::find_running_matching_app(&st, &exe_names))
        .await
        .map_err(|e| format!("Gagal memeriksa proses Auto-Booster: {e}"))?
}

#[tauri::command]
fn set_app_language(
    app: AppHandle,
    tray_menu: State<'_, Arc<TrayMenuState>>,
    language: String,
) -> bool {
    let en = i18n::set_language(&language);
    tray_menu.apply_language(en);
    let _ = app.emit("mydevice://language-changed", if en { "en" } else { "id" });
    en
}

#[tauri::command]
fn send_desktop_notification(app: AppHandle, title: String, body: String) -> Result<(), String> {
    app.notification()
        .builder()
        .title(&title)
        .body(&body)
        .show()
        .map_err(|e| {
            if i18n::is_en() {
                format!("Notification failed: {e}")
            } else {
                format!("Notifikasi gagal: {e}")
            }
        })
}

fn wait_for_previous_instance_if_requested() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--wait-pid") {
        if let Some(pid_str) = args.get(pos + 1) {
            if let Ok(old_pid) = pid_str.parse::<u32>() {
                let target = sysinfo::Pid::from_u32(old_pid);
                let mut sys = sysinfo::System::new();
                for _ in 0..40 {
                    sys.refresh_processes_specifics(
                        sysinfo::ProcessesToUpdate::Some(&[target]),
                        true,
                        sysinfo::ProcessRefreshKind::nothing(),
                    );
                    if sys.process(target).is_none() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    wait_for_previous_instance_if_requested();
    let toggle_shortcut = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyM);

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window_internal(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, sc, event| {
                    if sc == &toggle_shortcut && event.state() == ShortcutState::Pressed {
                        toggle_main_window(app);
                    }
                })
                .build(),
        )
        .manage(Arc::new(Mutex::new(MonitorState::new())))
        .manage(Arc::new(TrayTempState::new(true)))
        .manage(Arc::new(TrayMenuState::new()))
        .setup(move |app| {
            // Register Ctrl+Shift+M globally (ignore if already bound by another app)
            let _ = app.global_shortcut().register(toggle_shortcut);

            // Ensure main window explicitly uses the latest bundled icon & emits visibility transitions
            if let Some(win) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = win.set_icon(icon.clone());
                }
                if std::env::args().any(|a| a == "--minimized") {
                    let _ = win.hide();
                    let _ = win.emit("mydevice://visibility", false);
                }
                attach_main_window_handlers(&win);
            }

            let show_i = MenuItem::with_id(
                app,
                "show",
                i18n::tr("Buka MyDevice (Ctrl+Shift+M)", "Open MyDevice (Ctrl+Shift+M)"),
                true,
                None::<&str>,
            )?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let diagnose_i = MenuItem::with_id(
                app,
                "quick_diagnose",
                i18n::tr(
                    "Diagnosa Cepat (Lemot / Panas?)",
                    "Quick Diagnose (Slow / Hot?)",
                ),
                true,
                None::<&str>,
            )?;
            let trim_ram_i = MenuItem::with_id(
                app,
                "tray_trim_ram",
                i18n::tr("Trim RAM Aman", "Safe RAM Trim"),
                true,
                None::<&str>,
            )?;
            let flush_dns_i = MenuItem::with_id(
                app,
                "tray_flush_dns",
                "Flush DNS Cache",
                true,
                None::<&str>,
            )?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let widget_i = MenuItem::with_id(app, "widget", "Mini HUD Widget", true, None::<&str>)?;
            let tray_temp_i = MenuItem::with_id(
                app,
                "toggle_tray_temp",
                i18n::tr("Suhu di Taskbar (Core Temp)", "Taskbar Temp (Core Temp)"),
                true,
                None::<&str>,
            )?;
            let sep3 = PredefinedMenuItem::separator(app)?;
            let balanced_i = MenuItem::with_id(app, "plan_balanced", "Balanced", true, None::<&str>)?;
            let saver_i = MenuItem::with_id(app, "plan_saver", "Power Saver", true, None::<&str>)?;
            let high_i = MenuItem::with_id(app, "plan_high", "High Performance", true, None::<&str>)?;
            let power_submenu = Submenu::with_id_and_items(
                app,
                "power_plan_menu",
                "Power Plan",
                true,
                &[&balanced_i, &saver_i, &high_i],
            )?;
            let sep4 = PredefinedMenuItem::separator(app)?;
            let quit_i = MenuItem::with_id(app, "quit", i18n::tr("Keluar", "Quit"), true, None::<&str>)?;
            if let Ok(mut guard) = app.state::<Arc<TrayMenuState>>().items.lock() {
                *guard = Some(TrayMenuItems {
                    show: show_i.clone(),
                    diagnose: diagnose_i.clone(),
                    trim_ram: trim_ram_i.clone(),
                    tray_temp: tray_temp_i.clone(),
                    quit: quit_i.clone(),
                });
            }
            let menu = Menu::with_items(
                app,
                &[
                    &show_i,
                    &sep1,
                    &diagnose_i,
                    &trim_ram_i,
                    &flush_dns_i,
                    &sep2,
                    &widget_i,
                    &tray_temp_i,
                    &sep3,
                    &power_submenu,
                    &sep4,
                    &quit_i,
                ],
            )?;

            let mut tray_builder = TrayIconBuilder::with_id("main_tray")
                .menu(&menu)
                .tooltip("MyDevice Pro — Monitor, Cleaner & Security")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        show_main_window_internal(app);
                    }
                    "quick_diagnose" => {
                        show_main_window_internal(app);
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.emit("mydevice://open-diagnose", true);
                        }
                    }
                    "tray_trim_ram" => {
                        let handle = app.clone();
                        let mon = Arc::clone(app.state::<Arc<Mutex<MonitorState>>>().inner());
                        std::thread::spawn(move || {
                            match monitor::trim_ram_safe(&mon) {
                                Ok(res) => {
                                    let mb = res.freed_bytes as f64 / 1_048_576.0;
                                    let body = if i18n::is_en() {
                                        format!(
                                            "Freed {:.0} MB ({:.0}% -> {:.0}% RAM, {} processes).",
                                            mb,
                                            res.before_percent,
                                            res.after_percent,
                                            res.trimmed_processes
                                        )
                                    } else {
                                        format!(
                                            "Membebaskan {:.0} MB ({:.0}% -> {:.0}% RAM, {} proses).",
                                            mb,
                                            res.before_percent,
                                            res.after_percent,
                                            res.trimmed_processes
                                        )
                                    };
                                    let _ = handle
                                        .notification()
                                        .builder()
                                        .title("MyDevice RAM Trim")
                                        .body(body)
                                        .show();
                                }
                                Err(err) => {
                                    let _ = handle
                                        .notification()
                                        .builder()
                                        .title("MyDevice RAM Trim")
                                        .body(err)
                                        .show();
                                }
                            }
                        });
                    }
                    "tray_flush_dns" => {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            let body = match tools::run_quick_action("flush_dns") {
                                Ok(res) => res.message,
                                Err(err) => err,
                            };
                            let _ = handle
                                .notification()
                                .builder()
                                .title("MyDevice DNS")
                                .body(body)
                                .show();
                        });
                    }
                    "widget" => {
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = toggle_widget_internal(&handle);
                        });
                    }
                    "toggle_tray_temp" => {
                        let handle = app.clone();
                        let tray_st = Arc::clone(app.state::<Arc<TrayTempState>>().inner());
                        let next_enabled = !tray_st.enabled.load(Ordering::Relaxed);
                        tray_st.enabled.store(next_enabled, Ordering::Relaxed);
                        let _ = app.emit("mydevice://tray-temp-changed", next_enabled);
                        let mon = Arc::clone(app.state::<Arc<Mutex<MonitorState>>>().inner());
                        std::thread::spawn(move || {
                            if let Ok(metric) = monitor::sample_tray_live_metric(&mon) {
                                apply_tray_live_metric(&handle, &tray_st, &metric, true);
                            }
                        });
                    }
                    "plan_balanced" => {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            let body = match tools::set_power_plan("381b4222-f694-41f0-9685-ff5bb260df2e") {
                                Ok(_) => i18n::tr(
                                    "Power Plan diganti ke Balanced.",
                                    "Power Plan switched to Balanced.",
                                ),
                                Err(_) => i18n::tr(
                                    "Power Plan Balanced tidak tersedia di perangkat ini.",
                                    "Balanced Power Plan is not available on this device.",
                                ),
                            };
                            let _ = handle
                                .notification()
                                .builder()
                                .title("MyDevice Power Plan")
                                .body(body)
                                .show();
                        });
                    }
                    "plan_saver" => {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            let body = match tools::set_power_plan("a1841308-3541-4fab-bc81-f71556f20b4a") {
                                Ok(_) => i18n::tr(
                                    "Power Plan diganti ke Power Saver.",
                                    "Power Plan switched to Power Saver.",
                                ),
                                Err(_) => i18n::tr(
                                    "Power Saver tidak tersedia pada laptop Modern Standby ini.",
                                    "Power Saver plan is not available on this Modern Standby device.",
                                ),
                            };
                            let _ = handle
                                .notification()
                                .builder()
                                .title("MyDevice Power Plan")
                                .body(body)
                                .show();
                        });
                    }
                    "plan_high" => {
                        let handle = app.clone();
                        std::thread::spawn(move || {
                            let body = match tools::set_power_plan("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c") {
                                Ok(_) => i18n::tr(
                                    "Power Plan diganti ke High Performance.",
                                    "Power Plan switched to High Performance.",
                                ),
                                Err(_) => i18n::tr(
                                    "High Performance tidak tersedia pada laptop Modern Standby ini.",
                                    "High Performance plan is not available on this Modern Standby device.",
                                ),
                            };
                            let _ = handle
                                .notification()
                                .builder()
                                .title("MyDevice Power Plan")
                                .body(body)
                                .show();
                        });
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        show_main_window_internal(app);
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }

            let _tray = tray_builder.build(app)?;

            // Continuous ultra-lightweight native background loop (runs every 3s even when minimized to tray)
            let bg_handle = app.handle().clone();
            let bg_mon = Arc::clone(app.state::<Arc<Mutex<MonitorState>>>().inner());
            let bg_tray = Arc::clone(app.state::<Arc<TrayTempState>>().inner());
            let _ = std::thread::Builder::new()
                .name("mydevice-tray-temp".to_string())
                .spawn(move || {
                    // Initial quick update right after launch
                    std::thread::sleep(std::time::Duration::from_millis(650));
                    loop {
                        if let Ok(metric) = monitor::sample_tray_live_metric(&bg_mon) {
                            apply_tray_live_metric(&bg_handle, &bg_tray, &metric, false);
                        }
                        std::thread::sleep(std::time::Duration::from_secs(3));
                    }
                });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_system_snapshot,
            set_tray_temp_mode,
            get_tray_temp_mode,
            get_processes,
            kill_process,
            kill_app_by_name,
            trim_ram,
            get_app_bandwidth,
            get_telemetry_history,
            scan_cleaner,
            scan_quick_cleaner_bytes,
            run_cleaner,
            analyze_storage,
            find_duplicates,
            scan_dev_junk,
            get_installed_apps,
            uninstall_app,
            move_to_trash,
            run_security_audit,
            get_startup_items,
            delete_startup_item,
            get_network_connections,
            scan_suspicious_processes,
            get_scheduled_tasks,
            get_privacy_access,
            get_network_diagnostics,
            get_system_events,
            scan_file_security,
            list_firewall_blocks,
            block_app_firewall,
            unblock_app_firewall,
            scan_lan_devices,
            get_privacy_tweaks,
            set_privacy_tweak,
            restore_privacy_defaults,
            check_github_updates,
            get_github_community_stats,
            get_hardware_spec,
            get_disk_health,
            get_power_plans,
            set_power_plan,
            get_autostart,
            set_autostart,
            export_health_report,
            get_battery_health,
            open_in_explorer,
            run_quick_action,
            get_user_home,
            hide_to_tray,
            toggle_widget,
            set_widget_visible,
            is_widget_visible,
            show_main_window,
            send_desktop_notification,
            set_app_language,
            run_quick_diagnostics,
            find_running_matching_app,
            find_file_locks,
            check_winget_updates,
            upgrade_winget_app,
            inspect_hosts_file,
            clean_suspicious_hosts,
            get_dns_status,
            apply_dns_preset,
            get_wake_locks
        ])
        .run(tauri::generate_context!())
        .expect("error while running MyDevice application");
}
