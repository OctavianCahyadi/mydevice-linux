use crate::i18n::{is_en, tr};
use crate::models::{
    ActionResponse, CleanResult, CleanerCategory, DevJunkItem, DevJunkScanResult, DuplicateGroup,
    DuplicateScanResult, InstalledApp, StorageAnalysis, StorageEntry, WingetOutdatedApp,
    WingetUpgradeList,
};
use crate::win_telemetry::{
    empty_recycle_bin_native, is_process_elevated_native, query_recycle_bin_native,
    shell_execute_open_with_args,
};
use jwalk::WalkDir as JWalkDir;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime};
use walkdir::WalkDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
use winreg::enums::*;
#[cfg(windows)]
use winreg::RegKey;

fn resolve_system_root() -> PathBuf {
    let raw = std::env::var("SystemRoot")
        .or_else(|_| std::env::var("WINDIR"))
        .unwrap_or_else(|_| r"C:\Windows".to_string());
    PathBuf::from(raw.trim_end_matches('\\'))
}

fn collect_chromium_profile_caches(user_data_dir: &Path, out: &mut Vec<PathBuf>) {
    if !user_data_dir.is_dir() || is_reparse_point(user_data_dir) {
        return;
    }
    let Ok(entries) = fs::read_dir(user_data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() || is_reparse_point(&p) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.eq_ignore_ascii_case("Default") || name.starts_with("Profile ") {
            for rel in ["Cache\\Cache_Data", "Code Cache", "GPUCache"] {
                let c = p.join(rel);
                if c.is_dir() && !is_reparse_point(&c) {
                    out.push(c);
                }
            }
        }
    }
}

const TEMP_GRACE_PERIOD_SECS: u64 = 86_400; // 24 hours: never delete fresh temp files of active apps/installers

struct CleanerTargetDef {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    paths: Vec<PathBuf>,
    requires_admin: bool,
    risk_level: &'static str,
    group: &'static str,
    is_recycle_bin: bool,
    min_age_secs: u64,
}

fn build_cleaner_targets() -> Vec<CleanerTargetDef> {
    let local_app_data = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let app_data = std::env::var("APPDATA").unwrap_or_default();
    let temp_dir = std::env::var("TEMP").unwrap_or_default();
    let user_profile = std::env::var("USERPROFILE").unwrap_or_default();

    let mut targets = Vec::new();

    if !temp_dir.is_empty() {
        targets.push(CleanerTargetDef {
            id: "user_temp",
            name: "User Temporary Files (> 24h)",
            description: tr(
                "File sementara di %TEMP% yang berusia > 24 jam (file aktif aplikasi & installer tetap aman).",
                "Temporary files in %TEMP% older than 24 hours (active app & installer files are preserved).",
            ),
            paths: vec![PathBuf::from(&temp_dir)],
            requires_admin: false,
            risk_level: "Safe",
            group: "system",
            is_recycle_bin: false,
            min_age_secs: TEMP_GRACE_PERIOD_SECS,
        });
    }

    targets.push(CleanerTargetDef {
        id: "recycle_bin",
        name: "Windows Recycle Bin",
        description: tr(
            "File yang sudah dibuang ke Recycle Bin di semua drive (centang manual untuk hapus permanen).",
            "Files already moved to the Recycle Bin across all drives (opt-in for permanent removal).",
        ),
        paths: vec![],
        requires_admin: false,
        risk_level: "Safe",
        group: "system",
        is_recycle_bin: true,
        min_age_secs: 0,
    });

    // Browser Cache (ONLY cache folders across Default & Profile * — NEVER cookies, sessions, or passwords)
    let mut browser_caches = Vec::new();
    if !local_app_data.is_empty() {
        for rel in [
            "Google\\Chrome\\User Data",
            "Microsoft\\Edge\\User Data",
            "BraveSoftware\\Brave-Browser\\User Data",
        ] {
            collect_chromium_profile_caches(&Path::new(&local_app_data).join(rel), &mut browser_caches);
        }
        let ff_profiles = Path::new(&local_app_data).join("Mozilla\\Firefox\\Profiles");
        if let Ok(entries) = fs::read_dir(ff_profiles) {
            for entry in entries.flatten() {
                let cache_path = entry.path().join("cache2\\entries");
                if cache_path.is_dir() && !is_reparse_point(&cache_path) {
                    browser_caches.push(cache_path);
                }
            }
        }
    }
    targets.push(CleanerTargetDef {
        id: "browser_cache",
        name: "Browser Cache (Chrome / Edge / Brave / Firefox)",
        description: tr(
            "Hanya membersihkan cache gambar & skrip. Login, cookies, dan bookmark tetap aman.",
            "Only clears image & script caches. Logins, cookies, and bookmarks stay untouched.",
        ),
        paths: browser_caches,
        requires_admin: false,
        risk_level: "Safe",
        group: "system",
        is_recycle_bin: false,
        min_age_secs: 0,
    });

    // Crash Dumps (Safe — separated from GPU Shader Cache so running GPU/Steam apps never get corrupted)
    let mut crash_dump_paths = Vec::new();
    if !local_app_data.is_empty() {
        let p = Path::new(&local_app_data).join("CrashDumps");
        if p.exists() {
            crash_dump_paths.push(p);
        }
    }
    targets.push(CleanerTargetDef {
        id: "app_dumps_cache",
        name: "Application Crash Dumps",
        description: tr(
            "File laporan crash (.dmp) aplikasi yang sudah tidak diperlukan.",
            "Old application crash dump (.dmp) files that are safe to remove.",
        ),
        paths: crash_dump_paths,
        requires_admin: false,
        risk_level: "Safe",
        group: "system",
        is_recycle_bin: false,
        min_age_secs: 0,
    });

    // DirectX / NVIDIA / AMD GPU Shader Cache (Opt-in Moderate — NEVER auto-checked by default!)
    let mut shader_paths = Vec::new();
    if !local_app_data.is_empty() {
        for rel in ["D3DSCache", "NVIDIA\\DXCache", "AMD\\DxCache"] {
            let p = Path::new(&local_app_data).join(rel);
            if p.exists() {
                shader_paths.push(p);
            }
        }
    }
    targets.push(CleanerTargetDef {
        id: "gpu_shader_cache",
        name: "GPU Shader Cache (DirectX / NVIDIA / AMD)",
        description: tr(
            "Cache shader grafis GPU. Tutup Steam, game & browser dulu sebelum membersihkan (opsional).",
            "GPU graphics shader cache. Close Steam, games & browsers before cleaning (optional).",
        ),
        paths: shader_paths,
        requires_admin: false,
        risk_level: "Moderate",
        group: "system",
        is_recycle_bin: false,
        min_age_secs: 0,
    });

    // Developer: Node / JS Package Caches (npm, pnpm, yarn, bun)
    let mut js_caches = Vec::new();
    if !local_app_data.is_empty() {
        for rel in ["npm-cache", "pnpm-cache", "Yarn\\Cache", "ms-playwright"] {
            let p = Path::new(&local_app_data).join(rel);
            if p.exists() {
                js_caches.push(p);
            }
        }
    }
    if !app_data.is_empty() {
        let p = Path::new(&app_data).join("npm-cache");
        if p.exists() {
            js_caches.push(p);
        }
    }
    targets.push(CleanerTargetDef {
        id: "dev_js_cache",
        name: "Developer JS Cache (npm / pnpm / Yarn)",
        description: tr(
            "Cache unduhan paket JavaScript/Node.js (akan otomatis diunduh ulang bila perlu).",
            "JavaScript/Node.js package download caches (automatically re-downloaded if needed).",
        ),
        paths: js_caches,
        requires_admin: false,
        risk_level: "Safe",
        group: "developer",
        is_recycle_bin: false,
        min_age_secs: 0,
    });

    // Developer: Python / Rust / Java Caches (pip, uv, cargo registry cache, gradle)
    let mut dev_other = Vec::new();
    if !local_app_data.is_empty() {
        for rel in ["pip\\Cache", "uv\\cache", "NuGet\\v3-cache"] {
            let p = Path::new(&local_app_data).join(rel);
            if p.exists() {
                dev_other.push(p);
            }
        }
    }
    if !user_profile.is_empty() {
        for rel in [
            ".cargo\\registry\\cache",
            ".gradle\\caches",
            ".m2\\repository",
        ] {
            let p = Path::new(&user_profile).join(rel);
            if p.exists() {
                dev_other.push(p);
            }
        }
    }
    targets.push(CleanerTargetDef {
        id: "dev_lang_cache",
        name: "Developer Toolchain Cache (Cargo / Pip / uv / Gradle)",
        description: tr(
            "Cache arsip library Rust, Python, dan Java yang menumpuk di profil pengguna.",
            "Accumulated Rust, Python, and Java library archive caches in your user profile.",
        ),
        paths: dev_other,
        requires_admin: false,
        risk_level: "Safe",
        group: "developer",
        is_recycle_bin: false,
        min_age_secs: 0,
    });

    // Windows Temp (Admin, > 24h grace period)
    let sys_root = resolve_system_root();
    let win_temp = sys_root.join("Temp");
    if win_temp.exists() {
        targets.push(CleanerTargetDef {
            id: "windows_temp",
            name: "Windows System Temp (> 24h)",
            description: tr(
                "File sementara sistem > 24 jam di C:\\Windows\\Temp (optimal dengan hak Admin).",
                "System temporary files older than 24 hours in C:\\Windows\\Temp (best as Admin).",
            ),
            paths: vec![win_temp],
            requires_admin: true,
            risk_level: "Moderate",
            group: "system",
            is_recycle_bin: false,
            min_age_secs: TEMP_GRACE_PERIOD_SECS,
        });
    }

    // Windows Update Download Cache (Admin — pauses wuauserv/BITS safely during cleanup)
    let wu_cache = sys_root.join("SoftwareDistribution").join("Download");
    if wu_cache.exists() {
        targets.push(CleanerTargetDef {
            id: "windows_update_cache",
            name: "Windows Update Download Cache",
            description: tr(
                "Sisa paket installer Windows Update (otomatis jeda sementara service Windows Update saat dibersihkan sebagai Admin).",
                "Leftover Windows Update installer packages (safely pauses Windows Update services during Admin cleanup).",
            ),
            paths: vec![wu_cache],
            requires_admin: true,
            risk_level: "Moderate",
            group: "system",
            is_recycle_bin: false,
            min_age_secs: 0,
        });
    }

    targets
}

fn is_file_older_than(meta: &fs::Metadata, min_age_secs: u64) -> bool {
    if min_age_secs == 0 {
        return true;
    }
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .map(|age| age.as_secs() >= min_age_secs)
        .unwrap_or(false)
}

fn dir_stats(paths: &[PathBuf]) -> (u64, usize) {
    dir_stats_with_age(paths, 0)
}

fn dir_stats_with_age(paths: &[PathBuf], min_age_secs: u64) -> (u64, usize) {
    let mut total_bytes: u64 = 0;
    let mut count: usize = 0;
    for root in paths {
        if !root.exists() || is_reparse_point(root) {
            continue;
        }
        // Serial traversal inside dir_stats avoids Rayon global thread-pool deadlock
        // when called from outer Rayon `into_par_iter()` (scan_cleaner_targets / scan_dev_project_junk).
        // Prune NTFS junctions/reparse points to avoid double-counting or cycles.
        for entry in JWalkDir::new(root)
            .parallelism(jwalk::Parallelism::Serial)
            .skip_hidden(false)
            .follow_links(false)
            .process_read_dir(|_depth, _path, _state, children| {
                children.iter_mut().for_each(|res| {
                    if let Ok(de) = res {
                        if de.file_type().is_dir() && is_reparse_point(&de.path()) {
                            de.read_children_path = None;
                        }
                    }
                });
            })
            .into_iter()
            .flatten()
        {
            if entry.file_type().is_file() && !is_reparse_point(&entry.path()) {
                if let Ok(meta) = entry.metadata() {
                    if is_file_older_than(&meta, min_age_secs) {
                        total_bytes = total_bytes.saturating_add(meta.len());
                        count += 1;
                    }
                }
            }
        }
    }
    (total_bytes, count)
}

fn query_recycle_bin_stats() -> (u64, usize) {
    let (sz, cnt) = query_recycle_bin_native();
    (sz, cnt as usize)
}

pub fn scan_cleaner_targets() -> Vec<CleanerCategory> {
    let defs = build_cleaner_targets();
    defs.into_par_iter()
        .map(|def| {
            let (size_bytes, file_count) = if def.is_recycle_bin {
                query_recycle_bin_stats()
            } else {
                dir_stats_with_age(&def.paths, def.min_age_secs)
            };

            CleanerCategory {
                id: def.id.to_string(),
                name: def.name.to_string(),
                description: def.description.to_string(),
                paths: def
                    .paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect(),
                size_bytes,
                file_count,
                requires_admin: def.requires_admin,
                risk_level: def.risk_level.to_string(),
                group: def.group.to_string(),
            }
        })
        .collect()
}

/// Fast single-pass estimator for Dashboard: scans only Safe non-admin user temp (>24h), crash dumps & browser caches
/// (skips GPU shader caches, developer toolchains, Recycle Bin & Windows Update).
pub fn scan_quick_cleaner_bytes() -> u64 {
    build_cleaner_targets()
        .into_iter()
        .filter(|d| !d.requires_admin && d.group == "system" && d.risk_level == "Safe" && !d.is_recycle_bin)
        .map(|d| dir_stats_with_age(&d.paths, d.min_age_secs).0)
        .sum()
}

/// Returns true if the path is a symlink or Windows NTFS reparse point / directory junction.
/// Prevents symlink/junction traversal attacks inside %TEMP% or cleaner targets.
fn is_reparse_point(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Blocks accidental deletion of drive roots or critical Windows OS directories.
fn is_protected_system_path(path: &Path) -> bool {
    let resolved = if path.exists() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let raw = resolved.to_string_lossy().trim().replace('/', "\\");
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|s| format!(r"\\{}", s))
        .or_else(|| raw.strip_prefix(r"\\?\").map(|s| s.to_string()))
        .unwrap_or(raw);
    let normalized = stripped.trim_end_matches('\\').to_lowercase();
    if normalized.is_empty() || normalized.len() <= 2 {
        return true; // e.g. "c:" or drive root
    }

    let sys_root = std::env::var("SystemRoot")
        .or_else(|_| std::env::var("WINDIR"))
        .unwrap_or_else(|_| r"C:\Windows".to_string())
        .trim_end_matches('\\')
        .to_lowercase();
    let sys_drive = sys_root
        .get(..2)
        .filter(|s| s.ends_with(':'))
        .unwrap_or("c:");

    let blocked_exact = [
        sys_root.clone(),
        format!(r"{}\system32", sys_root),
        format!(r"{}\syswow64", sys_root),
        format!(r"{}\program files", sys_drive),
        format!(r"{}\program files (x86)", sys_drive),
        format!(r"{}\programdata", sys_drive),
        format!(r"{}\users", sys_drive),
        "c:\\windows".to_string(),
        "c:\\windows\\system32".to_string(),
        "c:\\windows\\syswow64".to_string(),
        "c:\\program files".to_string(),
        "c:\\program files (x86)".to_string(),
        "c:\\programdata".to_string(),
        "c:\\users".to_string(),
    ];
    if blocked_exact.iter().any(|b| b == &normalized) {
        return true;
    }
    let common_startup_prefix_sys =
        format!(r"{}\programdata\microsoft\windows\start menu\programs\startup\", sys_drive);
    let common_startup_prefix_c = r"c:\programdata\microsoft\windows\start menu\programs\startup\";
    // Allow removing individual shortcut files inside Windows Common Startup folder
    // (never the Startup directory itself or any other ProgramData\Microsoft directory)
    if (normalized.starts_with(&common_startup_prefix_sys)
        && normalized.len() > common_startup_prefix_sys.len())
        || (normalized.starts_with(common_startup_prefix_c)
            && normalized.len() > common_startup_prefix_c.len())
    {
        return false;
    }

    if normalized.starts_with(&format!(r"{}\", sys_root))
        || normalized.starts_with("c:\\windows\\")
        || normalized.starts_with(&format!(r"{}\program files\", sys_drive))
        || normalized.starts_with(&format!(r"{}\program files (x86)\", sys_drive))
        || normalized.starts_with("c:\\program files\\")
        || normalized.starts_with("c:\\program files (x86)\\")
        || normalized.starts_with(&format!(r"{}\programdata\microsoft\", sys_drive))
        || normalized.starts_with("c:\\programdata\\microsoft\\")
        || normalized == format!(r"{}\recovery", sys_drive)
        || normalized.starts_with(&format!(r"{}\recovery\", sys_drive))
    {
        return true;
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let p_norm = profile.trim_end_matches('\\').to_lowercase();
        if !p_norm.is_empty() && normalized == p_norm {
            return true;
        }
    }
    false
}

/// Defense-in-depth check ensuring a cleaner target root is never misconfigured to an OS root or profile root.
fn is_safe_cleaner_root(root: &Path) -> bool {
    if !root.is_dir() || is_reparse_point(root) {
        return false;
    }
    let resolved = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let raw = resolved.to_string_lossy().trim().replace('/', "\\");
    let stripped = raw
        .strip_prefix(r"\\?\")
        .map(|s| s.to_string())
        .unwrap_or(raw);
    let norm = stripped.trim_end_matches('\\').to_lowercase();
    if norm.len() <= 3 {
        return false; // drive root
    }
    let sys_root = resolve_system_root().to_string_lossy().to_lowercase();
    if norm == sys_root || norm == "c:\\windows" || norm == "c:\\users" || norm == "c:\\program files" {
        return false;
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if norm == profile.trim_end_matches('\\').to_lowercase() {
            return false;
        }
    }
    true
}

#[cfg(windows)]
fn is_windows_service_running(service_name: &str) -> bool {
    let mut cmd = Command::new("sc");
    cmd.args(["query", service_name]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    match cmd.output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).to_uppercase();
            text.contains("RUNNING") || text.contains("START_PENDING")
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
fn is_windows_service_stopped(service_name: &str) -> bool {
    let mut cmd = Command::new("sc");
    cmd.args(["query", service_name]);
    cmd.creation_flags(CREATE_NO_WINDOW);
    match cmd.output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .to_uppercase()
            .contains("STOPPED"),
        Err(_) => true,
    }
}

/// RAII guard that temporarily stops Windows Update locking services (`wuauserv`, `bits`)
/// before cleaning `SoftwareDistribution\Download`, and GUARANTEES restarting previously-running
/// services on drop.
struct WindowsUpdateServiceGuard {
    stopped_services: Vec<&'static str>,
}

impl WindowsUpdateServiceGuard {
    fn pause_if_needed() -> Self {
        let mut stopped = Vec::new();
        #[cfg(windows)]
        {
            for svc in ["wuauserv", "bits"] {
                if is_windows_service_running(svc) {
                    let mut cmd = Command::new("sc");
                    cmd.args(["stop", svc]);
                    cmd.creation_flags(CREATE_NO_WINDOW);
                    let _ = cmd.output();
                    stopped.push(svc);
                }
            }
            // Wait up to 6 seconds for stopped services to actually release file handles
            if !stopped.is_empty() {
                for _ in 0..24 {
                    if stopped.iter().all(|s| is_windows_service_stopped(s)) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
        Self {
            stopped_services: stopped,
        }
    }
}

impl Drop for WindowsUpdateServiceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            for svc in &self.stopped_services {
                let mut cmd = Command::new("sc");
                cmd.args(["start", svc]);
                cmd.creation_flags(CREATE_NO_WINDOW);
                let _ = cmd.output();
            }
        }
    }
}

fn remove_file_clearing_readonly(p: &Path) -> std::io::Result<()> {
    match fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if let Ok(meta) = fs::symlink_metadata(p) {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(p, perms);
                    return fs::remove_file(p);
                }
            }
            Err(e)
        }
        Err(e) => Err(e),
    }
}

fn clean_directory_contents_with_age(root: &Path, min_age_secs: u64) -> (u64, usize, usize) {
    let mut freed: u64 = 0;
    let mut deleted: usize = 0;
    let mut skipped: usize = 0;

    if !is_safe_cleaner_root(root) {
        return (0, 0, 0);
    }

    // Never follow symlinks or NTFS directory junctions during recursive cleanup
    let entries: Vec<_> = WalkDir::new(root)
        .follow_links(false)
        .min_depth(1)
        .contents_first(true)
        .into_iter()
        .filter_entry(|e| !is_reparse_point(e.path()))
        .flatten()
        .collect();

    for entry in entries {
        let p = entry.path();
        if is_reparse_point(p) {
            skipped += 1;
            continue;
        }
        if entry.file_type().is_file() {
            let meta_opt = entry.metadata().ok();
            if let Some(ref meta) = meta_opt {
                if !is_file_older_than(meta, min_age_secs) {
                    continue; // Preserve fresh (<24h) active app/installer temp files
                }
            }
            let len = meta_opt.map(|m| m.len()).unwrap_or(0);
            match remove_file_clearing_readonly(p) {
                Ok(_) => {
                    freed = freed.saturating_add(len);
                    deleted += 1;
                }
                Err(_) => {
                    skipped += 1;
                }
            }
        } else if entry.file_type().is_dir() {
            // Only removes empty directories (directories holding recent or locked files stay intact)
            let _ = fs::remove_dir(p);
        }
    }

    (freed, deleted, skipped)
}

pub fn execute_clean(category_ids: Vec<String>) -> CleanResult {
    let defs = build_cleaner_targets();
    let is_admin = is_process_elevated_native();
    let mut freed_bytes: u64 = 0;
    let mut deleted_files: usize = 0;
    let mut skipped_files: usize = 0;
    let mut details: Vec<String> = Vec::new();

    for def in defs {
        if !category_ids.iter().any(|id| id == def.id) {
            continue;
        }
        if def.is_recycle_bin {
            let (before_size, before_count) = query_recycle_bin_stats();
            if before_count == 0 && before_size == 0 {
                details.push(format!("{}: {}", def.name, tr("sudah kosong", "already empty")));
            } else {
                match empty_recycle_bin_native() {
                    Ok(_) => {
                        let (after_size, after_count) = query_recycle_bin_stats();
                        let delta_size = before_size.saturating_sub(after_size);
                        let delta_count = before_count.saturating_sub(after_count);
                        freed_bytes = freed_bytes.saturating_add(delta_size);
                        deleted_files += delta_count;
                        skipped_files += after_count;
                        details.push(if is_en() {
                            format!("{}: emptied ({} items)", def.name, delta_count)
                        } else {
                            format!("{}: dikosongkan ({} item)", def.name, delta_count)
                        });
                    }
                    Err(e) => {
                        skipped_files += before_count;
                        details.push(if is_en() {
                            format!("{}: failed ({})", def.name, e)
                        } else {
                            format!("{}: gagal ({})", def.name, e)
                        });
                    }
                }
            }
        } else if def.id == "windows_update_cache" {
            if !is_admin {
                let (_, cnt) = dir_stats(&def.paths);
                skipped_files += cnt;
                details.push(if is_en() {
                    format!(
                        "{}: requires Administrator privileges (click 'Run as Admin' in the sidebar first)",
                        def.name
                    )
                } else {
                    format!(
                        "{}: memerlukan hak Administrator (klik 'Jalankan sebagai Admin' di sidebar terlebih dahulu)",
                        def.name
                    )
                });
                continue;
            }
            // Pause wuauserv & BITS while deleting locked Windows Update payloads, then automatically restart
            let _svc_guard = WindowsUpdateServiceGuard::pause_if_needed();
            let mut cat_freed = 0u64;
            let mut cat_del = 0usize;
            let mut cat_skip = 0usize;
            for path in &def.paths {
                let (f, d, s) = clean_directory_contents_with_age(path, def.min_age_secs);
                cat_freed = cat_freed.saturating_add(f);
                cat_del += d;
                cat_skip += s;
            }
            freed_bytes = freed_bytes.saturating_add(cat_freed);
            deleted_files += cat_del;
            skipped_files += cat_skip;
            details.push(if is_en() {
                format!(
                    "{}: {} files deleted, {} in use/skipped",
                    def.name, cat_del, cat_skip
                )
            } else {
                format!(
                    "{}: {} file dihapus, {} file sedang dipakai/dilewati",
                    def.name, cat_del, cat_skip
                )
            });
        } else {
            let mut cat_freed = 0u64;
            let mut cat_del = 0usize;
            let mut cat_skip = 0usize;
            for path in &def.paths {
                let (f, d, s) = clean_directory_contents_with_age(path, def.min_age_secs);
                cat_freed = cat_freed.saturating_add(f);
                cat_del += d;
                cat_skip += s;
            }
            freed_bytes = freed_bytes.saturating_add(cat_freed);
            deleted_files += cat_del;
            skipped_files += cat_skip;
            if def.requires_admin && !is_admin && cat_del == 0 && cat_skip > 0 {
                details.push(if is_en() {
                    format!(
                        "{}: requires Administrator privileges to delete {} system files",
                        def.name, cat_skip
                    )
                } else {
                    format!(
                        "{}: butuh hak Administrator untuk menghapus {} file sistem",
                        def.name, cat_skip
                    )
                });
            } else {
                details.push(if is_en() {
                    format!(
                        "{}: {} files deleted, {} in use/skipped",
                        def.name, cat_del, cat_skip
                    )
                } else {
                    format!(
                        "{}: {} file dihapus, {} file sedang dipakai/dilewati",
                        def.name, cat_del, cat_skip
                    )
                });
            }
        }
    }

    CleanResult {
        freed_bytes,
        deleted_files,
        skipped_files,
        details,
    }
}

pub fn analyze_storage_path(root_str: &str) -> Result<StorageAnalysis, String> {
    let start = Instant::now();
    let root = PathBuf::from(root_str);
    if !root.exists() {
        return Err(if is_en() {
            format!("Path not found: {}", root_str)
        } else {
            format!("Path tidak ditemukan: {}", root_str)
        });
    }

    let mut direct_children_sizes: HashMap<PathBuf, (u64, usize, bool)> = HashMap::new();
    let mut largest_files: Vec<(u64, PathBuf)> = Vec::new();
    let mut total_bytes: u64 = 0;
    let mut total_files: usize = 0;
    let mut total_dirs: usize = 0;

    for entry in JWalkDir::new(&root)
        .skip_hidden(false)
        .follow_links(false)
        .process_read_dir(|_depth, _path, _state, children| {
            children.iter_mut().for_each(|res| {
                if let Ok(de) = res {
                    if de.file_type().is_dir() && is_reparse_point(&de.path()) {
                        de.read_children_path = None;
                    }
                }
            });
        })
        .into_iter()
        .flatten()
    {
        if entry.depth() == 0 {
            continue;
        }
        let path = entry.path();
        if entry.file_type().is_dir() {
            total_dirs += 1;
            if entry.depth() == 1 {
                direct_children_sizes.entry(path).or_insert((0, 0, true));
            }
            continue;
        }
        if entry.file_type().is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            total_bytes = total_bytes.saturating_add(size);
            total_files += 1;

            if largest_files.len() < 50 {
                largest_files.push((size, path.clone()));
                if largest_files.len() == 50 {
                    largest_files.sort_by(|a, b| b.0.cmp(&a.0));
                }
            } else if size > largest_files.last().map(|x| x.0).unwrap_or(0) {
                largest_files.pop();
                largest_files.push((size, path.clone()));
                largest_files.sort_by(|a, b| b.0.cmp(&a.0));
            }

            if let Ok(rel) = path.strip_prefix(&root) {
                if let Some(first_comp) = rel.components().next() {
                    let child_path = root.join(first_comp.as_os_str());
                    let is_dir = rel.components().count() > 1;
                    let slot = direct_children_sizes
                        .entry(child_path)
                        .or_insert((0, 0, is_dir));
                    slot.0 = slot.0.saturating_add(size);
                    slot.1 += 1;
                    if is_dir {
                        slot.2 = true;
                    }
                }
            }
        }
    }

    largest_files.sort_by(|a, b| b.0.cmp(&a.0));

    let mut top_children: Vec<StorageEntry> = direct_children_sizes
        .into_iter()
        .map(|(p, (sz, cnt, is_dir))| {
            let pct = if total_bytes > 0 {
                (sz as f64 / total_bytes as f64 * 100.0) as f32
            } else {
                0.0
            };
            StorageEntry {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.to_string_lossy().to_string()),
                path: p.to_string_lossy().to_string(),
                size_bytes: sz,
                file_count: cnt,
                is_dir,
                percent: pct,
            }
        })
        .collect();

    top_children.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    top_children.truncate(40);

    let largest_file_entries: Vec<StorageEntry> = largest_files
        .into_iter()
        .map(|(sz, p)| {
            let pct = if total_bytes > 0 {
                (sz as f64 / total_bytes as f64 * 100.0) as f32
            } else {
                0.0
            };
            StorageEntry {
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.to_string_lossy().to_string()),
                path: p.to_string_lossy().to_string(),
                size_bytes: sz,
                file_count: 1,
                is_dir: false,
                percent: pct,
            }
        })
        .collect();

    Ok(StorageAnalysis {
        root_path: root.to_string_lossy().to_string(),
        total_bytes,
        total_files,
        total_dirs,
        elapsed_ms: start.elapsed().as_millis(),
        top_children,
        largest_files: largest_file_entries,
    })
}

/// Detects Windows cloud-only placeholder files (OneDrive Files On-Demand, iCloud Drive, Dropbox Smart Sync)
/// so reading/hashing never triggers automatic cloud downloads over the internet.
#[cfg(windows)]
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
#[cfg(windows)]
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

fn is_cloud_only_attributes(attrs: u32) -> bool {
    const CLOUD_MASK: u32 = 0x0000_1000 | 0x0004_0000 | 0x0040_0000;
    (attrs & CLOUD_MASK) != 0
}

fn is_cloud_only_metadata(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let _ = (FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS);
        is_cloud_only_attributes(meta.file_attributes())
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

fn is_cloud_only_path(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| is_cloud_only_metadata(&m))
        .unwrap_or(false)
}

fn partial_blake3_hash(path: &Path) -> Option<[u8; 32]> {
    // Defense-in-depth: never open cloud-only placeholders or symlinks (prevents OneDrive auto-download)
    if is_cloud_only_path(path) || is_reparse_point(path) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut buf = [0u8; 8192];
    let n = file.read(&mut buf).ok()?;
    Some(*blake3::hash(&buf[..n]).as_bytes())
}

fn full_blake3_hash(path: &Path) -> Option<String> {
    if is_cloud_only_path(path) || is_reparse_point(path) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize().to_hex().to_string())
}

/// Detects common duplicate copy filename suffixes like `file (1).mp3`, `doc - Copy.pdf`, `img_copy.png`
/// so the original clean file is ranked FIRST ("Utama") instead of being marked for deletion.
fn looks_like_copy_filename(path_str: &str) -> bool {
    let stem = Path::new(path_str)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if stem.ends_with(" - copy")
        || stem.ends_with("_copy")
        || stem.ends_with(" copy")
        || stem.ends_with("-copy")
        || stem.ends_with(" - salinan")
        || stem.starts_with("copy of ")
    {
        return true;
    }
    // Check trailing ` (1)`, ` (2)`, `(1)`, etc.
    if let Some(rest) = stem.strip_suffix(')') {
        if let Some(open) = rest.rfind('(') {
            let inside = &rest[open + 1..];
            if !inside.is_empty() && inside.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn sort_duplicate_group_files(files: &mut [String]) {
    files.sort_by(|a, b| {
        let a_copy = looks_like_copy_filename(a);
        let b_copy = looks_like_copy_filename(b);
        let a_name_len = Path::new(a)
            .file_name()
            .map(|n| n.len())
            .unwrap_or(a.len());
        let b_name_len = Path::new(b)
            .file_name()
            .map(|n| n.len())
            .unwrap_or(b.len());
        let a_depth = a.matches(['\\', '/']).count();
        let b_depth = b.matches(['\\', '/']).count();
        let a_mtime = fs::metadata(a).and_then(|m| m.modified()).ok();
        let b_mtime = fs::metadata(b).and_then(|m| m.modified()).ok();

        a_copy
            .cmp(&b_copy)
            .then_with(|| a_name_len.cmp(&b_name_len))
            .then_with(|| a_depth.cmp(&b_depth))
            .then_with(|| a_mtime.cmp(&b_mtime))
            .then_with(|| a.cmp(b))
    });
}

fn is_protected_app_binary_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "dll"
            | "exe"
            | "sys"
            | "ocx"
            | "drv"
            | "cpl"
            | "mui"
            | "msi"
            | "cab"
            | "pak"
            | "vpk"
            | "gcf"
            | "ncf"
            | "asar"
            | "node"
            | "pyd"
            | "so"
            | "lib"
            | "pdb"
            | "winmd"
    )
}

pub fn find_duplicate_files(root_str: &str, min_size_bytes: u64) -> Result<DuplicateScanResult, String> {
    let start = Instant::now();
    let root = PathBuf::from(root_str);
    if !root.exists() {
        return Err(if is_en() {
            format!("Folder not found: {}", root_str)
        } else {
            format!("Folder tidak ditemukan: {}", root_str)
        });
    }

    // Skip OS, installed-program, game launcher, and internal toolchain directories
    // so users never accidentally scan & delete shared DLLs/game/OS files.
    let root_norm = root
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase();
    let skip_appdata = !root_norm.contains("\\appdata");
    let skip_os_dirs = !root_norm.contains("\\windows")
        && !root_norm.contains("\\program files")
        && !root_norm.contains("\\programdata");

    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut scanned_files: usize = 0;

    for entry in JWalkDir::new(&root)
        .skip_hidden(false)
        .follow_links(false)
        .process_read_dir(move |_depth, _path, _state, children| {
            children.iter_mut().for_each(|dir_entry_res| {
                if let Ok(dir_entry) = dir_entry_res {
                    let ft = dir_entry.file_type();
                    if ft.is_dir() {
                        let name = dir_entry.file_name().to_string_lossy().to_lowercase();
                        let should_skip_dir = matches!(
                            name.as_str(),
                            ".git"
                                | "$recycle.bin"
                                | "system volume information"
                                | "winsxs"
                                | "node_modules"
                                | ".cargo"
                                | ".gradle"
                                | ".rustup"
                                | "recovery"
                                | "$windows.~bt"
                                | "$windows.~ws"
                                | "msocache"
                                | "steam"
                                | "steamlibrary"
                                | "steamapps"
                                | "epic games"
                                | "riot games"
                                | "ubisoft"
                                | "ea games"
                                | "origin games"
                                | "gog galaxy"
                                | "battle.net"
                                | "xboxgames"
                                | "windowsapps"
                        ) || (skip_appdata && name == "appdata")
                            || (skip_os_dirs
                                && matches!(
                                    name.as_str(),
                                    "windows"
                                        | "program files"
                                        | "program files (x86)"
                                        | "programdata"
                                ));

                        if should_skip_dir || is_reparse_point(&dir_entry.path()) {
                            dir_entry.read_children_path = None;
                        }
                    }
                }
            });
        })
        .into_iter()
        .flatten()
    {
        if entry.file_type().is_file() {
            let path = entry.path();
            // Never flag executable/library/game archive binaries as removable duplicates
            if is_protected_app_binary_extension(&path) {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                // Skip OneDrive / iCloud cloud-only placeholders & symlinks before counting or hashing
                if is_cloud_only_metadata(&meta) || is_reparse_point(&path) {
                    continue;
                }
                scanned_files += 1;
                let sz = meta.len();
                if sz >= min_size_bytes.max(1024) {
                    by_size.entry(sz).or_default().push(path);
                }
            }
        }
    }

    let size_candidates: Vec<(u64, Vec<PathBuf>)> = by_size
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .collect();

    let partial_groups: Vec<(u64, Vec<PathBuf>)> = size_candidates
        .into_par_iter()
        .flat_map(|(size, paths)| {
            let mut map: HashMap<[u8; 32], Vec<PathBuf>> = HashMap::new();
            for p in paths {
                if let Some(h) = partial_blake3_hash(&p) {
                    map.entry(h).or_default().push(p);
                }
            }
            map.into_values()
                .filter(|v| v.len() > 1)
                .map(|v| (size, v))
                .collect::<Vec<_>>()
        })
        .collect();

    let mut groups: Vec<DuplicateGroup> = partial_groups
        .into_par_iter()
        .flat_map(|(size, paths)| {
            let mut map: HashMap<String, Vec<String>> = HashMap::new();
            for p in paths {
                if let Some(h) = full_blake3_hash(&p) {
                    map.entry(h)
                        .or_default()
                        .push(p.to_string_lossy().to_string());
                }
            }
            map.into_iter()
                .filter(|(_, v)| v.len() > 1)
                .map(|(hash, mut files)| {
                    sort_duplicate_group_files(&mut files);
                    let wasted = size.saturating_mul((files.len() as u64).saturating_sub(1));
                    DuplicateGroup {
                        hash,
                        file_size: size,
                        wasted_bytes: wasted,
                        files,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();

    groups.sort_by(|a, b| b.wasted_bytes.cmp(&a.wasted_bytes));
    let total_wasted_bytes: u64 = groups.iter().map(|g| g.wasted_bytes).sum();
    groups.truncate(100);

    Ok(DuplicateScanResult {
        root_path: root.to_string_lossy().to_string(),
        scanned_files,
        total_wasted_bytes,
        elapsed_ms: start.elapsed().as_millis(),
        groups,
    })
}

/// Scans a workspace root for heavy developer build/dependency folders (node_modules, target, .venv, .next, dist).
pub fn scan_dev_project_junk(root_str: &str) -> Result<DevJunkScanResult, String> {
    let start = Instant::now();
    let root = PathBuf::from(root_str);
    if !root.exists() {
        return Err(if is_en() {
            format!("Folder not found: {}", root_str)
        } else {
            format!("Folder tidak ditemukan: {}", root_str)
        });
    }

    let targets = ["node_modules", "target", ".venv", "venv", ".next", "__pycache__"];
    let mut found_dirs: Vec<(PathBuf, String)> = Vec::new();

    let mut iter = WalkDir::new(&root)
        .follow_links(false)
        .max_depth(6)
        .into_iter();
    while let Some(entry_res) = iter.next() {
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_dir() || entry.depth() == 0 {
            continue;
        }
        if is_reparse_point(entry.path()) {
            iter.skip_current_dir();
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if lower.starts_with(".git")
            || matches!(
                lower.as_str(),
                "appdata"
                    | "windows"
                    | "program files"
                    | "program files (x86)"
                    | "programdata"
                    | "$recycle.bin"
                    | "system volume information"
            )
        {
            iter.skip_current_dir();
            continue;
        }
        if targets.contains(&name.as_str()) {
            // Verify project marker files so we never flag unrelated user folders
            let is_verified = match name.as_str() {
                "target" => entry
                    .path()
                    .parent()
                    .map(|p| p.join("Cargo.toml").is_file())
                    .unwrap_or(false),
                "node_modules" => entry
                    .path()
                    .parent()
                    .map(|p| p.join("package.json").is_file())
                    .unwrap_or(false),
                "venv" | ".venv" => entry.path().join("pyvenv.cfg").is_file(),
                _ => true,
            };
            if !is_verified {
                continue;
            }
            found_dirs.push((entry.path().to_path_buf(), name));
            iter.skip_current_dir();
        }
    }

    let now = SystemTime::now();
    let mut items: Vec<DevJunkItem> = found_dirs
        .into_par_iter()
        .map(|(path, kind)| {
            let (sz, _) = dir_stats(std::slice::from_ref(&path));
            let project_name = path
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Project".into());
            let modified_days_ago = fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .map(|d| d.as_secs() / 86400)
                .unwrap_or(0);

            DevJunkItem {
                path: path.to_string_lossy().to_string(),
                project_name,
                kind,
                size_bytes: sz,
                modified_days_ago,
            }
        })
        .filter(|it| it.size_bytes >= 1024 * 1024) // >= 1 MB
        .collect();

    items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let total_bytes: u64 = items.iter().map(|i| i.size_bytes).sum();

    Ok(DevJunkScanResult {
        root_path: root.to_string_lossy().to_string(),
        total_bytes,
        elapsed_ms: start.elapsed().as_millis(),
        items,
    })
}

pub fn list_installed_apps() -> Vec<InstalledApp> {
    let mut apps: Vec<InstalledApp> = Vec::new();
    let mut seen_idx: HashMap<String, usize> = HashMap::new();

    #[cfg(windows)]
    {
        let sources: Vec<(winreg::HKEY, &str)> = vec![
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            ),
            (
                HKEY_CURRENT_USER,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            ),
        ];

        for (hive, path) in sources {
            if let Ok(root) = RegKey::predef(hive).open_subkey(path) {
                for sub_name in root.enum_keys().flatten() {
                    if let Ok(sub) = root.open_subkey(&sub_name) {
                        let name: String = match sub.get_value("DisplayName") {
                            Ok(n) => n,
                            Err(_) => continue,
                        };
                        let name = name.trim().to_string();
                        if name.is_empty() {
                            continue;
                        }
                        let sys_comp: u32 = sub.get_value("SystemComponent").unwrap_or(0);
                        if sys_comp == 1 {
                            continue;
                        }
                        let publisher: String = sub.get_value("Publisher").unwrap_or_default();
                        let version: String = sub.get_value("DisplayVersion").unwrap_or_default();
                        let install_date: String = sub.get_value("InstallDate").unwrap_or_default();
                        let size_kb: u32 = sub.get_value("EstimatedSize").unwrap_or(0);
                        let uninstall_string: String =
                            sub.get_value("UninstallString").unwrap_or_default();
                        let install_location: String =
                            sub.get_value("InstallLocation").unwrap_or_default();

                        let dedup_key = name.to_lowercase();
                        if let Some(&idx) = seen_idx.get(&dedup_key) {
                            // Prefer entry that has a valid UninstallString or non-zero size
                            if apps[idx].uninstall_string.trim().is_empty()
                                && !uninstall_string.trim().is_empty()
                            {
                                apps[idx].uninstall_string = uninstall_string;
                            }
                            if apps[idx].install_location.trim().is_empty()
                                && !install_location.trim().is_empty()
                            {
                                apps[idx].install_location = install_location;
                            }
                            if apps[idx].size_kb == 0 && size_kb > 0 {
                                apps[idx].size_kb = size_kb as u64;
                            }
                            continue;
                        }

                        seen_idx.insert(dedup_key, apps.len());
                        apps.push(InstalledApp {
                            name,
                            publisher,
                            version,
                            install_date,
                            size_kb: size_kb as u64,
                            uninstall_string,
                            install_location,
                        });
                    }
                }
            }
        }
    }

    apps.sort_by(|a, b| b.size_kb.cmp(&a.size_kb).then_with(|| a.name.cmp(&b.name)));
    apps
}

fn expand_windows_env_vars(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + rel_end;
                let var_name: String = chars[i + 1..end].iter().collect();
                if !var_name.is_empty() {
                    if let Ok(val) = std::env::var(&var_name) {
                        out.push_str(&val);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn split_windows_command_line(input: &str) -> Option<(String, Option<String>)> {
    let expanded = expand_windows_env_vars(input.trim());
    let s = expanded.trim();
    if s.is_empty() || s.contains(['&', '|', ';', '\n', '\r', '<', '>']) {
        return None;
    }

    // Quoted executable path: "C:\Program Files\App\unins000.exe" /SILENT
    if let Some(rest) = s.strip_prefix('"') {
        let close = rest.find('"')?;
        let exe = rest[..close].trim().to_string();
        let params = rest[close + 1..].trim();
        return Some((
            exe,
            if params.is_empty() {
                None
            } else {
                Some(params.to_string())
            },
        ));
    }

    // Unquoted path with spaces: match longest existing `.exe` prefix (e.g. C:\Program Files\App\unins000.exe /S)
    let lower = s.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(".exe") {
        let end = search_from + rel + 4;
        let next_is_boundary = s.as_bytes().get(end).map_or(true, |b| b.is_ascii_whitespace());
        if next_is_boundary {
            let candidate = s[..end].trim();
            let lc = candidate.to_ascii_lowercase();
            let is_msiexec = lc == "msiexec" || lc == "msiexec.exe" || lc.ends_with("\\msiexec.exe");
            if is_msiexec || Path::new(candidate).is_file() {
                let params = s[end..].trim();
                return Some((
                    candidate.to_string(),
                    if params.is_empty() {
                        None
                    } else {
                        Some(params.to_string())
                    },
                ));
            }
        }
        search_from = end;
    }

    // Fallback: split at first whitespace (e.g., `msiexec /X{GUID}`)
    if let Some((exe, params)) = s.split_once(char::is_whitespace) {
        let p = params.trim();
        Some((
            exe.trim().to_string(),
            if p.is_empty() {
                None
            } else {
                Some(p.to_string())
            },
        ))
    } else {
        Some((s.to_string(), None))
    }
}

pub fn launch_uninstaller(uninstall_string: &str) -> Result<String, String> {
    let trimmed = uninstall_string.trim();
    if trimmed.is_empty() {
        return Err(tr(
            "Aplikasi ini tidak menyediakan perintah uninstall standar.",
            "This application does not provide a standard uninstall command.",
        )
        .into());
    }

    let (exe, params) = split_windows_command_line(trimmed).ok_or_else(|| {
        tr(
            "Perintah uninstall ditolak demi keamanan karena mengandung karakter shell tidak valid.",
            "Uninstall command rejected for security due to invalid shell characters.",
        )
        .to_string()
    })?;

    let lower_exe = exe.to_ascii_lowercase();
    let is_msiexec = lower_exe == "msiexec"
        || lower_exe == "msiexec.exe"
        || lower_exe.ends_with("\\msiexec.exe");

    if !is_msiexec {
        let p = Path::new(&exe);
        if !p.exists() || !p.is_file() || is_reparse_point(p) {
            return Err(if is_en() {
                format!("Uninstaller executable not found or invalid: {}", exe)
            } else {
                format!("File uninstaller tidak ditemukan atau tidak valid: {}", exe)
            });
        }
    }

    // Launch via native ShellExecuteW on COM STA thread (zero cmd.exe, automatically handles UAC manifests!)
    shell_execute_open_with_args(&exe, params.as_deref()).map_err(|e| {
        if is_en() {
            format!("Failed to launch uninstaller '{}': {}", exe, e)
        } else {
            format!("Gagal menjalankan uninstaller '{}': {}", exe, e)
        }
    })?;
    Ok(tr(
        "Uninstaller bawaan aplikasi telah dijalankan secara aman.",
        "Application's built-in uninstaller launched safely.",
    )
    .into())
}

pub fn is_valid_winget_id(id: &str) -> bool {
    let trimmed = id.trim();
    if trimmed.len() < 2 || trimmed.len() > 128 || trimmed.starts_with('-') || trimmed.starts_with('.')
    {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

fn looks_like_winget_package_id(id: &str) -> bool {
    if !is_valid_winget_id(id) {
        return false;
    }
    // Standard winget IDs are Publisher.Package (contain a dot), while MS Store IDs are 12-char alphanumeric
    id.contains('.')
        || (id.len() == 12
            && id
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
}

pub fn parse_winget_upgrade_output(raw: &str) -> Vec<WingetOutdatedApp> {
    let mut apps: Vec<WingetOutdatedApp> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut in_table = false;
    let mut has_source_col = true;
    let mut prev_non_empty = String::new();

    for raw_line in raw.lines() {
        // Strip trailing \r before splitting progress spinner prefixes (`- \ | /` and progress bars)
        let line = raw_line
            .trim_end_matches('\r')
            .rsplit('\r')
            .next()
            .unwrap_or("")
            .trim_end();
        let trimmed = line.trim();

        if trimmed.is_empty() {
            in_table = false;
            continue;
        }

        if trimmed.len() >= 20 && trimmed.chars().all(|c| c == '-') {
            in_table = true;
            let header_cols = prev_non_empty.split_whitespace().count();
            has_source_col = header_cols >= 5 || header_cols == 0;
            continue;
        }

        if !in_table {
            prev_non_empty = trimmed.to_string();
            continue;
        }

        let mut tokens: Vec<&str> = trimmed.split_whitespace().collect();
        let min_tokens = if has_source_col { 5 } else { 4 };
        if tokens.len() < min_tokens {
            prev_non_empty = trimmed.to_string();
            continue;
        }

        let source = if has_source_col {
            let last = *tokens.last().unwrap_or(&"");
            if !last.contains('.')
                && last.len() <= 24
                && last
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                tokens.pop().unwrap_or("winget").to_string()
            } else {
                "winget".to_string()
            }
        } else {
            "winget".to_string()
        };

        let Some(avail_tok) = tokens.pop() else {
            continue;
        };
        let Some(inst_tok) = tokens.pop() else {
            continue;
        };
        let installed_version = if tokens.last() == Some(&"<") {
            tokens.pop();
            format!("< {}", inst_tok)
        } else {
            inst_tok.to_string()
        };
        let Some(id_tok) = tokens.pop() else {
            continue;
        };

        // Skip truncated/unparseable rows without aborting remaining valid rows in the table
        if tokens.is_empty() || !looks_like_winget_package_id(id_tok) {
            prev_non_empty = trimmed.to_string();
            continue;
        }

        let name = tokens.join(" ");
        let dedup_key = id_tok.to_ascii_lowercase();
        if !name.is_empty() && seen.insert(dedup_key) {
            apps.push(WingetOutdatedApp {
                name,
                id: id_tok.to_string(),
                installed_version,
                available_version: avail_tok.to_string(),
                source,
            });
        }
    }

    apps.sort_by_key(|a| a.name.to_lowercase());
    apps
}

pub fn check_winget_updates() -> WingetUpgradeList {
    let start = Instant::now();

    let mut ver_cmd = Command::new("winget");
    ver_cmd.arg("--version");
    #[cfg(windows)]
    ver_cmd.creation_flags(CREATE_NO_WINDOW);

    let winget_version = match ver_cmd.output() {
        Ok(out) if out.status.success() => {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }
        _ => {
            return WingetUpgradeList {
                winget_available: false,
                winget_version: String::new(),
                elapsed_ms: start.elapsed().as_millis(),
                message: tr(
                    "Winget (Windows Package Manager) belum terpasang. Pasang 'App Installer' dari Microsoft Store untuk mengaktifkan update 1-klik.",
                    "Winget (Windows Package Manager) is not installed. Install 'App Installer' from Microsoft Store to enable 1-click updates.",
                )
                .into(),
                apps: Vec::new(),
            };
        }
    };

    let mut cmd = Command::new("winget");
    cmd.args([
        "upgrade",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    match cmd.output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let apps = parse_winget_upgrade_output(&stdout);
            // Winget returns 0 on success, or 0x8A15002B (-1978335189) / 0x8A150014 (-1978335212) when up to date
            let code = out.status.code().unwrap_or(0);
            let clean_no_updates =
                out.status.success() || code == -1978335189 || code == -1978335212;
            let msg = if apps.is_empty() && !clean_no_updates {
                tr(
                    "Winget gagal memeriksa pembaruan (periksa koneksi internet atau coba lagi).",
                    "Winget failed to check for updates (check your internet connection and try again).",
                )
                .to_string()
            } else if apps.is_empty() {
                tr(
                    "Semua aplikasi yang didukung Winget sudah versi terbaru!",
                    "All Winget-supported applications are already up to date!",
                )
                .to_string()
            } else if is_en() {
                format!("Found {} outdated applications ready to update.", apps.len())
            } else {
                format!("Ditemukan {} aplikasi usang siap diperbarui.", apps.len())
            };
            WingetUpgradeList {
                winget_available: true,
                winget_version,
                elapsed_ms: start.elapsed().as_millis(),
                message: msg,
                apps,
            }
        }
        Err(e) => WingetUpgradeList {
            winget_available: true,
            winget_version,
            elapsed_ms: start.elapsed().as_millis(),
            message: if is_en() {
                format!("Failed to check Winget updates: {}", e)
            } else {
                format!("Gagal memeriksa pembaruan Winget: {}", e)
            },
            apps: Vec::new(),
        },
    }
}

pub fn upgrade_winget_app(package_id: &str) -> Result<ActionResponse, String> {
    let id = package_id.trim();
    if !looks_like_winget_package_id(id) {
        return Err(tr(
            "ID paket Winget tidak valid.",
            "Invalid Winget package ID.",
        )
        .into());
    }

    let mut cmd = Command::new("winget");
    cmd.args([
        "upgrade",
        "--id",
        id,
        "--exact",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| {
        if is_en() {
            format!("Failed to launch Winget: {}", e)
        } else {
            format!("Gagal menjalankan Winget: {}", e)
        }
    })?;

    let stdout_clean: String = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.rsplit('\r').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let stderr_clean = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let combined = if !stdout_clean.is_empty() {
        stdout_clean
    } else {
        stderr_clean
    };

    if out.status.success() {
        Ok(ActionResponse {
            ok: true,
            message: if is_en() {
                format!("{} updated successfully!", id)
            } else {
                format!("{} berhasil diperbarui!", id)
            },
            output: Some(combined),
        })
    } else {
        let lower = combined.to_ascii_lowercase();
        let needs_admin = lower.contains("administrator")
            || lower.contains("elevation")
            || lower.contains("access is denied");
        let msg = if needs_admin {
            if is_en() {
                format!(
                    "{} requires Administrator privileges to update (click 'Run as Admin' in the sidebar).",
                    id
                )
            } else {
                format!(
                    "{} memerlukan hak Administrator untuk update (klik 'Jalankan sebagai Admin' di sidebar).",
                    id
                )
            }
        } else if is_en() {
            format!(
                "Update for {} did not finish cleanly (code {:?}). App may be running or require manual installer.",
                id,
                out.status.code()
            )
        } else {
            format!(
                "Update {} belum selesai sempurna (kode {:?}). Aplikasi mungkin sedang berjalan atau butuh installer manual.",
                id,
                out.status.code()
            )
        };
        Ok(ActionResponse {
            ok: false,
            message: msg,
            output: Some(combined),
        })
    }
}

/// Moves a single path to Windows Recycle Bin on a dedicated fresh OS thread
/// so `trash`'s STA `CoInitializeEx(COINIT_APARTMENTTHREADED)` never collides with Tokio/sysinfo MTA worker threads.
pub fn delete_to_recycle_bin_safe(path: &Path) -> Result<(), String> {
    if is_protected_system_path(path) || is_reparse_point(path) {
        return Err(if is_en() {
            format!(
                "Blocked for safety (system path/symlink): {}",
                path.to_string_lossy()
            )
        } else {
            format!(
                "Ditolak demi keamanan (path sistem/symlink): {}",
                path.to_string_lossy()
            )
        });
    }
    let owned = path.to_path_buf();
    let en = is_en();
    std::thread::spawn(move || {
        trash::delete(&owned).map_err(|e| {
            if en {
                format!("Failed to move to Recycle Bin: {e}")
            } else {
                format!("Gagal memindahkan ke Recycle Bin: {e}")
            }
        })
    })
    .join()
    .map_err(|_| {
        tr(
            "Operasi Recycle Bin terhenti secara tak terduga.",
            "Recycle Bin operation terminated unexpectedly.",
        )
        .to_string()
    })?
}

pub fn move_paths_to_trash(paths: Vec<String>) -> Result<CleanResult, String> {
    let en = is_en();
    let mut skipped: usize = 0;
    let mut details: Vec<String> = Vec::new();
    let mut valid_items: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();

    for p_str in paths {
        let norm_key = p_str.trim().replace('/', "\\").to_lowercase();
        if norm_key.is_empty() || !seen_paths.insert(norm_key) {
            continue;
        }
        let p = Path::new(&p_str);
        if is_protected_system_path(p) || is_reparse_point(p) {
            skipped += 1;
            details.push(if en {
                format!("Blocked for safety (system path/symlink): {}", p_str)
            } else {
                format!("Ditolak demi keamanan (path sistem/symlink): {}", p_str)
            });
            continue;
        }
        if !p.exists() {
            skipped += 1;
            continue;
        }
        let sz = if p.is_dir() {
            dir_stats(&[p.to_path_buf()]).0
        } else {
            fs::metadata(p).map(|m| m.len()).unwrap_or(0)
        };
        let pb = p.to_path_buf();
        valid_items.push((p_str, pb, sz));
    }

    if valid_items.is_empty() {
        return Ok(CleanResult {
            freed_bytes: 0,
            deleted_files: 0,
            skipped_files: skipped,
            details,
        });
    }

    // IMPORTANT: Run `trash` on a dedicated fresh OS thread (uninitialized COM apartment)
    // so `CoInitializeEx(COINIT_APARTMENTTHREADED)` inside `trash` NEVER panics with RPC_E_CHANGED_MODE
    // when invoked from a Tokio spawn_blocking worker previously initialized as MTA by sysinfo/WMI.
    let (freed, deleted, thread_skipped, thread_details) = std::thread::spawn(move || {
        let mut freed: u64 = 0;
        let mut deleted: usize = 0;
        let mut local_skipped: usize = 0;
        let mut local_details: Vec<String> = Vec::new();
        let moved_prefix = if en {
            "Moved to Recycle Bin: "
        } else {
            "Dipindah ke Recycle Bin: "
        };

        // Try fast single-operation batch trash first
        let all_paths: Vec<&Path> = valid_items.iter().map(|(_, p, _)| p.as_path()).collect();
        if trash::delete_all(&all_paths).is_ok() {
            for (p_str, _, sz) in valid_items {
                freed = freed.saturating_add(sz);
                deleted += 1;
                local_details.push(format!("{}{}", moved_prefix, p_str));
            }
        } else {
            // Fallback per-file so locked items don't block the remaining valid files
            for (p_str, p, sz) in valid_items {
                // If delete_all already moved this path before failing on another locked item, credit it cleanly
                if !p.exists() {
                    freed = freed.saturating_add(sz);
                    deleted += 1;
                    local_details.push(format!("{}{}", moved_prefix, p_str));
                    continue;
                }
                match trash::delete(&p) {
                    Ok(_) => {
                        freed = freed.saturating_add(sz);
                        deleted += 1;
                        local_details.push(format!("{}{}", moved_prefix, p_str));
                    }
                    Err(e) => {
                        local_skipped += 1;
                        local_details.push(if en {
                            format!("Failed to delete {}: {}", p_str, e)
                        } else {
                            format!("Gagal menghapus {}: {}", p_str, e)
                        });
                    }
                }
            }
        }

        (freed, deleted, local_skipped, local_details)
    })
    .join()
    .map_err(|_| {
        tr(
            "Gagal menjalankan thread Recycle Bin secara aman.",
            "Failed to run Recycle Bin thread safely.",
        )
        .to_string()
    })?;

    skipped += thread_skipped;
    details.extend(thread_details);

    Ok(CleanResult {
        freed_bytes: freed,
        deleted_files: deleted,
        skipped_files: skipped,
        details,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_paths_cannot_be_trashed() {
        assert!(is_protected_system_path(Path::new("C:\\")));
        assert!(is_protected_system_path(Path::new("C:\\Windows")));
        assert!(is_protected_system_path(Path::new("C:\\Windows\\explorer.exe")));
        assert!(is_protected_system_path(Path::new(r"\\?\C:\Windows")));
        assert!(is_protected_system_path(Path::new("C:\\Windows\\System32\\cmd.exe")));
        assert!(is_protected_system_path(Path::new("C:\\Program Files")));
        assert!(is_protected_system_path(Path::new("C:\\Program Files\\SomeApp\\app.dll")));
        assert!(is_protected_system_path(Path::new("C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Startup")));
        assert!(is_protected_system_path(Path::new("C:\\ProgramData\\Microsoft\\Windows Defender\\Platform\\MsMpEng.exe")));
        assert!(!is_protected_system_path(Path::new("C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Startup\\SomeApp.lnk")));
        assert!(!is_protected_system_path(Path::new("C:\\Projects\\demo\\node_modules")));
    }

    #[test]
    fn duplicate_sorting_keeps_clean_original_as_primary() {
        let mut files = vec![
            r"C:\Users\Demo\Downloads\speecher (1).mp3".to_string(),
            r"C:\Users\Demo\Downloads\speecher - Copy.mp3".to_string(),
            r"C:\Users\Demo\Downloads\speecher.mp3".to_string(),
        ];
        sort_duplicate_group_files(&mut files);
        assert_eq!(files[0], r"C:\Users\Demo\Downloads\speecher.mp3");
    }

    #[test]
    fn cleaner_removes_readonly_temp_files() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "mydevice_ro_clean_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create test dir");
        let ro_file = tmp_dir.join("locked_ro.tmp");
        fs::write(&ro_file, b"readonly payload").expect("write ro file");
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).expect("set readonly");

        let (freed, deleted, skipped) = clean_directory_contents_with_age(&tmp_dir, 0);
        assert_eq!(deleted, 1);
        assert_eq!(skipped, 0);
        assert_eq!(freed, 16);
        assert!(!ro_file.exists());
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn cleaner_preserves_fresh_temp_files_within_24h_grace_period() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "mydevice_grace_clean_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).expect("create test dir");
        let fresh_file = tmp_dir.join("active_installer.tmp");
        fs::write(&fresh_file, b"active runtime payload").expect("write fresh file");

        let (sz, cnt) = dir_stats_with_age(&[tmp_dir.clone()], TEMP_GRACE_PERIOD_SECS);
        assert_eq!(cnt, 0);
        assert_eq!(sz, 0);

        let (freed, deleted, skipped) =
            clean_directory_contents_with_age(&tmp_dir, TEMP_GRACE_PERIOD_SECS);
        assert_eq!(deleted, 0);
        assert_eq!(freed, 0);
        assert_eq!(skipped, 0);
        assert!(fresh_file.exists(), "fresh temp file (<24h) must not be deleted");
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn duplicate_finder_protects_app_and_game_binary_extensions() {
        assert!(is_protected_app_binary_extension(Path::new("steam_api64.dll")));
        assert!(is_protected_app_binary_extension(Path::new("steam.exe")));
        assert!(is_protected_app_binary_extension(Path::new("resources.pak")));
        assert!(is_protected_app_binary_extension(Path::new("app.asar")));
        assert!(!is_protected_app_binary_extension(Path::new("vacation_photo.jpg")));
        assert!(!is_protected_app_binary_extension(Path::new("report_copy.pdf")));
    }

    #[test]
    fn parses_quoted_and_env_uninstall_strings() {
        let (exe, args) = split_windows_command_line(r#""C:\Program Files\Demo\unins000.exe" /SILENT"#)
            .expect("quoted path should parse");
        assert_eq!(exe, r"C:\Program Files\Demo\unins000.exe");
        assert_eq!(args.as_deref(), Some("/SILENT"));

        let (msi, msi_args) = split_windows_command_line("MsiExec.exe /X{1234-5678}")
            .expect("msiexec should parse");
        assert_eq!(msi, "MsiExec.exe");
        assert_eq!(msi_args.as_deref(), Some("/X{1234-5678}"));

        assert!(split_windows_command_line("cmd.exe & calc.exe").is_none());
    }

    #[test]
    fn cloud_only_placeholder_attributes_are_detected() {
        assert!(is_cloud_only_attributes(0x0000_1000)); // FILE_ATTRIBUTE_OFFLINE
        assert!(is_cloud_only_attributes(0x0004_0000)); // FILE_ATTRIBUTE_RECALL_ON_OPEN
        assert!(is_cloud_only_attributes(0x0040_0000)); // FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        assert!(is_cloud_only_attributes(0x0040_0020)); // ARCHIVE | RECALL_ON_DATA_ACCESS
        assert!(!is_cloud_only_attributes(0x0000_0020)); // Normal FILE_ATTRIBUTE_ARCHIVE
        assert!(!is_cloud_only_attributes(0x0000_0080)); // Normal FILE_ATTRIBUTE_NORMAL
    }

    #[cfg(windows)]
    #[test]
    fn move_paths_to_trash_succeeds_from_com_mta_thread() {
        // Reproduce exact Tokio + sysinfo COM MTA state that previously crashed `trash` with RPC_E_CHANGED_MODE
        #[link(name = "ole32")]
        extern "system" {
            fn CoInitializeEx(pv_reserved: *mut core::ffi::c_void, dw_co_init: u32) -> i32;
        }
        const COINIT_MULTITHREADED: u32 = 0x0;
        unsafe {
            let _ = CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED);
        }

        let tmp = std::env::temp_dir().join(format!(
            "mydevice_mta_trash_test_{}.tmp",
            std::process::id()
        ));
        fs::write(&tmp, b"duplicate test payload").expect("should create temp test file");
        assert!(tmp.exists());

        let res = move_paths_to_trash(vec![tmp.to_string_lossy().to_string()])
            .expect("move_paths_to_trash must not crash on COM MTA thread");
        assert_eq!(res.deleted_files, 1);
        assert!(!tmp.exists(), "temp file should have moved to Recycle Bin");
    }

    #[test]
    fn validates_winget_package_ids_strictly() {
        assert!(looks_like_winget_package_id("Git.Git"));
        assert!(looks_like_winget_package_id("Microsoft.VCRedist.2015+.x64"));
        assert!(looks_like_winget_package_id("9WZDNCRFJ3TJ"));
        assert!(!looks_like_winget_package_id(""));
        assert!(!looks_like_winget_package_id("--force"));
        assert!(!looks_like_winget_package_id("Git.Git & calc.exe"));
        assert!(!looks_like_winget_package_id("Git.Git;whoami"));
        assert!(!looks_like_winget_package_id("upgrades"));
    }

    #[test]
    fn parses_winget_upgrade_table_with_spinners_and_wide_versions() {
        let sample = "\r   - \r   \\ \rName                                                         Id                                    Version          Available           Source\r\n\
----------------------------------------------------------------------------------------------------------------------------------------------\r\n\
Git                                                          Git.Git                               2.43.0           2.56.1.2            winget\r\n\
Truncated App                                                Some.Very.Long.Id…                    1.0              2.0                 winget\r\n\
Microsoft Teams                                              Microsoft.Teams                       26032.208.4399.5 26304.1207.5384.858 winget\r\n\
Microsoft Visual C++ v14 Redistributable (x64) - 14.51.36247 Microsoft.VCRedist.2015+.x64          14.51.36247.0    14.52.37029.0       winget\r\n\
Legacy Tool                                                  Vendor.Legacy                         < 1.0.0          2.1.0               winget\r\n\
5 upgrades available.\r\n";

        let apps = parse_winget_upgrade_output(sample);
        assert_eq!(apps.len(), 4);
        let git = apps.iter().find(|a| a.id == "Git.Git").expect("Git.Git");
        assert_eq!(git.installed_version, "2.43.0");
        assert_eq!(git.available_version, "2.56.1.2");
        assert_eq!(git.source, "winget");

        let teams = apps
            .iter()
            .find(|a| a.id == "Microsoft.Teams")
            .expect("Microsoft.Teams");
        assert_eq!(teams.installed_version, "26032.208.4399.5");
        assert_eq!(teams.available_version, "26304.1207.5384.858");

        let vc = apps
            .iter()
            .find(|a| a.id == "Microsoft.VCRedist.2015+.x64")
            .expect("VCRedist");
        assert!(vc.name.contains("Visual C++"));

        let legacy = apps
            .iter()
            .find(|a| a.id == "Vendor.Legacy")
            .expect("Legacy");
        assert_eq!(legacy.installed_version, "< 1.0.0");
    }
}
