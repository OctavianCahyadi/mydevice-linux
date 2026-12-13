//! Native Windows File Lock Hunter powered by Win32 Restart Manager (`rstrtmgr.dll`).
//! Finds which processes currently hold open file handles on a file or folder in < 5 ms
//! — zero PowerShell, zero external binaries.

use crate::i18n::{is_en, tr};
use crate::models::{FileLockReport, FileLockerProcess};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use walkdir::WalkDir;

const MAX_FOLDER_SCAN_FILES: usize = 256;
const RM_BATCH_SIZE: usize = 64;

fn is_critical_locker(pid: u32, exe_name: &str, app_type_code: u32) -> bool {
    // Kernel / System PIDs (0..=4) and RM_APP_TYPE::RmCritical (1000)
    if pid <= 4 || app_type_code == 1000 {
        return true;
    }
    let lower = exe_name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "system"
            | "smss.exe"
            | "csrss.exe"
            | "wininit.exe"
            | "winlogon.exe"
            | "services.exe"
            | "lsass.exe"
            | "svchost.exe"
            | "explorer.exe"
            | "dwm.exe"
            | "fontdrvhost.exe"
            | "msmpeng.exe"
            | "securityhealthservice.exe"
            | "mydevice.exe"
    )
}

fn app_type_label(code: u32) -> &'static str {
    match code {
        1 => tr("Aplikasi Utama", "Main Window"),
        2 => tr("Aplikasi Latar", "Background App"),
        3 => tr("Layanan Windows", "Windows Service"),
        4 => "Windows Explorer",
        5 => tr("Aplikasi Konsol", "Console App"),
        1000 => tr("Sistem Kritis", "Critical System"),
        _ => tr("Proses", "Process"),
    }
}

#[cfg(windows)]
mod win_rm {
    use super::{app_type_label, is_critical_locker, RM_BATCH_SIZE};
    use crate::models::FileLockerProcess;
    use std::collections::HashMap;
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr;

    const ERROR_SUCCESS: u32 = 0;
    const ERROR_MORE_DATA: u32 = 234;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct RmUniqueProcess {
        dw_process_id: u32,
        process_start_time: FileTime,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmProcessInfo {
        process: RmUniqueProcess,
        str_app_name: [u16; 256],
        str_service_short_name: [u16; 64],
        application_type: u32,
        app_status: u32,
        ts_session_id: u32,
        b_restartable: i32,
    }

    impl Default for RmProcessInfo {
        fn default() -> Self {
            Self {
                process: RmUniqueProcess::default(),
                str_app_name: [0u16; 256],
                str_service_short_name: [0u16; 64],
                application_type: 0,
                app_status: 0,
                ts_session_id: 0,
                b_restartable: 0,
            }
        }
    }

    #[link(name = "rstrtmgr")]
    extern "system" {
        fn RmStartSession(
            p_session_handle: *mut u32,
            dw_session_flags: u32,
            str_session_key: *mut u16,
        ) -> u32;
        fn RmRegisterResources(
            dw_session_handle: u32,
            n_files: u32,
            rgs_file_names: *const *const u16,
            n_applications: u32,
            rg_applications: *const c_void,
            n_services: u32,
            rgs_service_names: *const *const u16,
        ) -> u32;
        fn RmGetList(
            dw_session_handle: u32,
            pn_proc_info_needed: *mut u32,
            pn_proc_info: *mut u32,
            rg_affected_apps: *mut RmProcessInfo,
            lpdw_reboot_reasons: *mut u32,
        ) -> u32;
        fn RmEndSession(dw_session_handle: u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            h_process: *mut c_void,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    struct RmSessionGuard(u32);

    impl Drop for RmSessionGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RmEndSession(self.0);
            }
        }
    }

    fn wide_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_string()
    }

    fn to_wide_null(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn query_process_exe_path(pid: u32) -> String {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return String::new();
            }
            let mut buf = vec![0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(h);
            if ok != 0 && size > 0 {
                String::from_utf16_lossy(&buf[..size as usize])
            } else {
                String::new()
            }
        }
    }

    pub fn query_lockers_for_files(
        files: &[PathBuf],
    ) -> Result<HashMap<u32, FileLockerProcess>, String> {
        let mut session: u32 = 0;
        let mut session_key = [0u16; 64];

        let start_rc = unsafe { RmStartSession(&mut session, 0, session_key.as_mut_ptr()) };
        if start_rc != ERROR_SUCCESS {
            return Err(format!(
                "Restart Manager RmStartSession failed (code {})",
                start_rc
            ));
        }
        let _guard = RmSessionGuard(session);

        // Register paths in safe chunks; if a single inaccessible/long path fails a chunk,
        // gracefully fall back to registering each path individually so one file never aborts a folder scan.
        let mut registered_any = false;
        for chunk in files.chunks(RM_BATCH_SIZE) {
            let wide_storage: Vec<Vec<u16>> = chunk
                .iter()
                .map(|p| to_wide_null(p.as_os_str()))
                .collect();
            let ptrs: Vec<*const u16> = wide_storage.iter().map(|w| w.as_ptr()).collect();

            let reg_rc = unsafe {
                RmRegisterResources(
                    session,
                    ptrs.len() as u32,
                    ptrs.as_ptr(),
                    0,
                    ptr::null(),
                    0,
                    ptr::null(),
                )
            };
            if reg_rc == ERROR_SUCCESS {
                registered_any = true;
            } else if files.len() == 1 {
                return Err(format!(
                    "Restart Manager RmRegisterResources failed (code {})",
                    reg_rc
                ));
            } else {
                for single_ptr in ptrs {
                    let rc = unsafe {
                        RmRegisterResources(
                            session,
                            1,
                            &single_ptr,
                            0,
                            ptr::null(),
                            0,
                            ptr::null(),
                        )
                    };
                    if rc == ERROR_SUCCESS {
                        registered_any = true;
                    }
                }
            }
        }
        if !registered_any {
            return Ok(HashMap::new());
        }

        let mut needed: u32 = 0;
        let mut count: u32 = 0;
        let mut reboot_reasons: u32 = 0;

        let first_rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut count,
                ptr::null_mut(),
                &mut reboot_reasons,
            )
        };

        if first_rc == ERROR_SUCCESS && needed == 0 {
            return Ok(HashMap::new());
        }
        if first_rc != ERROR_MORE_DATA && first_rc != ERROR_SUCCESS {
            return Err(format!(
                "Restart Manager RmGetList failed (code {})",
                first_rc
            ));
        }

        // Allocate with small headroom in case another process grabs a lock between calls
        let mut buf: Vec<RmProcessInfo> = vec![RmProcessInfo::default(); (needed as usize) + 8];
        count = buf.len() as u32;

        let second_rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut count,
                buf.as_mut_ptr(),
                &mut reboot_reasons,
            )
        };
        if second_rc != ERROR_SUCCESS && second_rc != ERROR_MORE_DATA {
            return Err(format!(
                "Restart Manager RmGetList(2) failed (code {})",
                second_rc
            ));
        }

        let mut out: HashMap<u32, FileLockerProcess> = HashMap::new();
        for info in buf.iter().take(count as usize) {
            let pid = info.process.dw_process_id;
            if pid == 0 || out.contains_key(&pid) {
                continue;
            }
            let app_name = wide_to_string(&info.str_app_name);
            let service_name = wide_to_string(&info.str_service_short_name);
            let exe_path = query_process_exe_path(pid);
            let exe_name = if !exe_path.is_empty() {
                Path::new(&exe_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| app_name.clone())
            } else if !service_name.is_empty() {
                service_name.clone()
            } else if !app_name.is_empty() {
                app_name.clone()
            } else {
                format!("PID {}", pid)
            };

            let display_app = if !app_name.is_empty() {
                app_name
            } else {
                exe_name.clone()
            };

            let critical = is_critical_locker(pid, &exe_name, info.application_type);
            out.insert(
                pid,
                FileLockerProcess {
                    pid,
                    name: exe_name,
                    app_name: display_app,
                    service_name,
                    app_type: app_type_label(info.application_type).to_string(),
                    exe_path,
                    is_critical: critical,
                    restartable: info.b_restartable != 0,
                },
            );
        }

        Ok(out)
    }
}

pub fn find_file_locks(target_path: &str) -> Result<FileLockReport, String> {
    let start = Instant::now();
    let trimmed = target_path.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err(tr(
            "Pilih file atau folder terlebih dahulu.",
            "Please choose a file or folder first.",
        )
        .into());
    }

    let path = PathBuf::from(trimmed);
    if !path.exists() {
        return Err(if is_en() {
            format!("Path not found: {}", trimmed)
        } else {
            format!("Path tidak ditemukan: {}", trimmed)
        });
    }

    let is_dir = path.is_dir();
    let mut files: Vec<PathBuf> = Vec::new();
    let mut truncated = false;

    if is_dir {
        for entry in WalkDir::new(&path)
            .follow_links(false)
            .max_depth(5)
            .into_iter()
            .flatten()
        {
            if entry.file_type().is_file() {
                if files.len() >= MAX_FOLDER_SCAN_FILES {
                    truncated = true;
                    break;
                }
                files.push(entry.into_path());
            }
        }
    } else {
        files.push(path.clone());
    }

    let scanned_files = files.len();

    #[cfg(windows)]
    let lockers_map = if files.is_empty() {
        HashMap::new()
    } else {
        win_rm::query_lockers_for_files(&files)?
    };

    #[cfg(not(windows))]
    let lockers_map: HashMap<u32, FileLockerProcess> = HashMap::new();

    let mut lockers: Vec<FileLockerProcess> = lockers_map.into_values().collect();
    lockers.sort_by(|a, b| {
        a.is_critical
            .cmp(&b.is_critical)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    Ok(FileLockReport {
        target_path: path.to_string_lossy().to_string(),
        is_dir,
        scanned_files,
        truncated,
        elapsed_ms: start.elapsed().as_millis(),
        lockers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    #[test]
    fn flags_critical_windows_processes_safely() {
        assert!(is_critical_locker(4, "System", 0));
        assert!(is_critical_locker(1024, "csrss.exe", 0));
        assert!(is_critical_locker(1024, "LSASS.EXE", 0));
        assert!(is_critical_locker(1024, "explorer.exe", 4));
        assert!(is_critical_locker(1024, "svchost.exe", 3));
        assert!(is_critical_locker(1024, "MsMpEng.exe", 3));
        assert!(is_critical_locker(1024, "anything.exe", 1000));
        assert!(!is_critical_locker(2048, "notepad.exe", 1));
        assert!(!is_critical_locker(2048, "Code.exe", 1));
    }

    #[cfg(windows)]
    #[test]
    fn detects_open_file_lock_held_by_current_process() {
        let tmp = std::env::temp_dir().join(format!(
            "mydevice_file_lock_test_{}.tmp",
            std::process::id()
        ));
        let mut handle = OpenOptions::new()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&tmp)
            .expect("should create and lock test file");
        handle.write_all(b"lock test payload").expect("write");
        handle.flush().expect("flush");

        let report = find_file_locks(&tmp.to_string_lossy()).expect("find_file_locks ok");
        let self_pid = std::process::id();
        assert_eq!(report.scanned_files, 1);
        assert!(
            report.lockers.iter().any(|l| l.pid == self_pid),
            "expected current PID {} in lockers, got: {:?}",
            self_pid,
            report.lockers
        );

        drop(handle);
        let _ = fs::remove_file(&tmp);
    }
}
