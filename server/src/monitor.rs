//! Live system telemetry and process control for Linux (sysinfo + /proc).

use crate::config::effective_uid;
use crate::history::{HistorySample, TelemetryHistoryStore};
use crate::i18n::Lang;
use crate::models::{
    DiskEntry, GpuMetric, HistoryPoint, NetInterface, ProcessEntry, SystemSnapshot, TempReading,
};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use sysinfo::{
    Components, Disks, InterfaceOperationalState, Networks, Pid, Process, ProcessRefreshKind,
    ProcessStatus, ProcessesToUpdate, Signal, System, ThreadKind, UpdateKind, Users,
};

/// Lower bound between two sysinfo refreshes, so overlapping clients never produce
/// zero-length sampling windows (which show up as fake 0% / 100% CPU spikes).
const MIN_REFRESH_INTERVAL: Duration = Duration::from_millis(700);
/// Mounted file systems, sensors and CPU frequency change slowly.
const SLOW_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const USERS_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const GPU_POLL_INTERVAL: Duration = Duration::from_secs(3);
/// How long a process gets to exit after SIGTERM before SIGKILL is sent.
const TERM_GRACE: Duration = Duration::from_secs(2);
const KILL_GRACE: Duration = Duration::from_millis(500);
const MAX_COMMAND_CHARS: usize = 400;
const MAX_PROCESS_NAME_CHARS: usize = 128;

/// Daemons a remote administrator must not stop from a web page.
const PROTECTED_NAMES: &[&str] = &[
    "systemd",
    "init",
    "systemd-journald",
    "systemd-logind",
    "systemd-udevd",
    "systemd-networkd",
    "systemd-resolved",
    "dbus-daemon",
    "dbus-broker",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DiskIoCounters {
    read_bytes: u64,
    written_bytes: u64,
}

#[derive(Debug, Default)]
struct NetState {
    rx_bytes_per_sec: u64,
    tx_bytes_per_sec: u64,
    total_rx: u64,
    total_tx: u64,
    interfaces: Vec<NetInterface>,
}

pub struct MonitorState {
    sys: System,
    disks: Disks,
    networks: Networks,
    components: Components,
    users: Users,
    history: TelemetryHistoryStore,
    last_core_refresh: Instant,
    last_process_refresh: Instant,
    last_slow_refresh: Instant,
    last_users_refresh: Instant,
    last_gpu_poll: Instant,
    disk_io_prev: Option<DiskIoCounters>,
    disk_io_rate: (u64, u64),
    net: NetState,
    physical_ifaces: HashMap<String, bool>,
    load_average: [f64; 3],
    gpu: Option<GpuMetric>,
    has_nvidia_smi: bool,
    hostname: String,
    os_version: String,
    kernel_version: String,
    username: String,
    is_root: bool,
    self_pid: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum KillError {
    Invalid(String),
    NotFound(String),
    Protected(String),
    /// The PID now belongs to a different process than the one the client saw.
    Stale(String),
    Failed(String),
}

fn process_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .without_tasks()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

fn lock(state: &Mutex<MonitorState>) -> MutexGuard<'_, MonitorState> {
    // A panic while holding the lock must not take the whole dashboard down with it.
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl MonitorState {
    pub fn new(history_path: PathBuf) -> Result<Self, String> {
        let unsupported = |what: &str, e: sysinfo::Error| format!("cannot read {what}: {e}");

        let mut sys = System::new().map_err(|e| unsupported("system information", e))?;
        sys.refresh_cpu_all();
        sys.refresh_memory();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());

        let disks = Disks::new_with_refreshed_list().map_err(|e| unsupported("disks", e))?;
        let networks = Networks::new_with_refreshed_list()
            .map_err(|e| unsupported("network interfaces", e))?;
        let components =
            Components::new_with_refreshed_list().map_err(|e| unsupported("sensors", e))?;
        let users = Users::new_with_refreshed_list().map_err(|e| unsupported("users", e))?;

        let euid = effective_uid();
        let username = euid
            .and_then(|uid| users.iter().find(|u| **u.id() == uid))
            .map(|u| u.name().to_string())
            .or_else(|| std::env::var("USER").ok())
            .unwrap_or_else(|| "unknown".to_string());

        let gpu = fetch_nvidia_gpu_metric();
        let now = Instant::now();

        Ok(Self {
            sys,
            disks,
            networks,
            components,
            users,
            history: TelemetryHistoryStore::load(history_path),
            last_core_refresh: now,
            last_process_refresh: now,
            last_slow_refresh: now,
            last_users_refresh: now,
            last_gpu_poll: now,
            disk_io_prev: read_disk_io_counters(),
            disk_io_rate: (0, 0),
            net: NetState::default(),
            physical_ifaces: HashMap::new(),
            load_average: read_load_average(),
            has_nvidia_smi: gpu.is_some(),
            gpu,
            hostname: System::host_name().unwrap_or_else(|_| "localhost".to_string()),
            os_version: System::long_os_version().unwrap_or_else(|_| "Linux".to_string()),
            kernel_version: System::kernel_version().unwrap_or_else(|_| "-".to_string()),
            username,
            is_root: euid == Some(0),
            self_pid: std::process::id(),
        })
    }

    /// Refreshes CPU, memory, network and disk I/O rates and feeds the 24-hour history.
    fn refresh_core(&mut self) {
        let elapsed = self.last_core_refresh.elapsed();
        if elapsed < MIN_REFRESH_INTERVAL {
            return;
        }
        let secs = elapsed.as_secs_f64();
        self.last_core_refresh = Instant::now();

        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.load_average = read_load_average();
        self.refresh_network(secs);
        self.refresh_disk_io(secs);

        let memory_total = self.sys.total_memory();
        let ram_percent = percent(self.sys.used_memory(), memory_total);
        self.history.maybe_record(HistorySample {
            cpu_percent: self.sys.global_cpu_usage(),
            ram_percent,
            load_avg1: self.load_average[0] as f32,
            net_bytes_per_sec: self
                .net
                .rx_bytes_per_sec
                .saturating_add(self.net.tx_bytes_per_sec),
            disk_bytes_per_sec: self.disk_io_rate.0.saturating_add(self.disk_io_rate.1),
        });
    }

    fn refresh_network(&mut self, elapsed_secs: f64) {
        self.networks.refresh(true);

        let mut interfaces: Vec<NetInterface> = Vec::new();
        for (name, data) in self.networks.iter() {
            let name = name.to_string_lossy().into_owned();
            // Loopback and per-container veth pairs only add noise to a server overview.
            if name == "lo" || name.starts_with("veth") {
                continue;
            }
            let is_physical = *self.physical_ifaces.entry(name.clone()).or_insert_with(|| {
                Path::new("/sys/class/net")
                    .join(&name)
                    .join("device")
                    .exists()
            });

            let mut v4 = Vec::new();
            let mut v6 = Vec::new();
            for net in data.ip_networks() {
                match net.addr {
                    std::net::IpAddr::V4(_) => v4.push(net.to_string()),
                    std::net::IpAddr::V6(addr) => {
                        // fe80::/10 link-local addresses exist on every interface.
                        if addr.segments()[0] & 0xffc0 != 0xfe80 {
                            v6.push(net.to_string());
                        }
                    }
                }
            }
            v4.sort();
            v6.sort();
            v4.extend(v6);

            interfaces.push(NetInterface {
                name,
                addresses: v4,
                is_up: !matches!(
                    data.operational_state(),
                    InterfaceOperationalState::Down
                        | InterfaceOperationalState::NotPresent
                        | InterfaceOperationalState::LowerLayerDown
                ),
                is_physical,
                rx_bytes_per_sec: rate(data.received(), elapsed_secs),
                tx_bytes_per_sec: rate(data.transmitted(), elapsed_secs),
                total_rx: data.total_received(),
                total_tx: data.total_transmitted(),
            });
        }
        interfaces.sort_by(|a, b| {
            b.is_physical
                .cmp(&a.is_physical)
                .then_with(|| a.name.cmp(&b.name))
        });

        // Traffic through bridges and tunnels also crosses a real NIC, so the machine total
        // counts hardware interfaces only. Containers expose no hardware NIC: count everything.
        let any_physical = interfaces.iter().any(|i| i.is_physical);
        let counted = interfaces.iter().filter(|i| i.is_physical || !any_physical);
        let mut net = NetState::default();
        for iface in counted {
            net.rx_bytes_per_sec = net.rx_bytes_per_sec.saturating_add(iface.rx_bytes_per_sec);
            net.tx_bytes_per_sec = net.tx_bytes_per_sec.saturating_add(iface.tx_bytes_per_sec);
            net.total_rx = net.total_rx.saturating_add(iface.total_rx);
            net.total_tx = net.total_tx.saturating_add(iface.total_tx);
        }
        net.interfaces = interfaces;
        self.net = net;
    }

    fn refresh_disk_io(&mut self, elapsed_secs: f64) {
        let current = read_disk_io_counters();
        self.disk_io_rate = match (self.disk_io_prev, current) {
            (Some(prev), Some(cur)) => (
                rate(cur.read_bytes.saturating_sub(prev.read_bytes), elapsed_secs),
                rate(
                    cur.written_bytes.saturating_sub(prev.written_bytes),
                    elapsed_secs,
                ),
            ),
            _ => (0, 0),
        };
        self.disk_io_prev = current;
    }

    fn refresh_processes(&mut self) {
        if self.last_process_refresh.elapsed() < MIN_REFRESH_INTERVAL {
            return;
        }
        self.force_refresh_processes();
    }

    fn force_refresh_processes(&mut self) {
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());
        self.last_process_refresh = Instant::now();
        if self.last_users_refresh.elapsed() >= USERS_REFRESH_INTERVAL {
            self.users.refresh();
            self.last_users_refresh = Instant::now();
        }
    }

    fn refresh_slow(&mut self) {
        if self.last_slow_refresh.elapsed() < SLOW_REFRESH_INTERVAL {
            return;
        }
        self.sys.refresh_cpu_frequency();
        self.disks.refresh(true);
        self.components.refresh(true);
        self.last_slow_refresh = Instant::now();
    }

    fn logical_cpus(&self) -> f32 {
        self.sys.cpus().len().max(1) as f32
    }

    fn user_name(&self, proc_: &Process) -> String {
        proc_
            .user_id()
            .map(|uid| {
                self.users
                    .get_user_by_id(uid)
                    .map(|u| u.name().to_string())
                    .unwrap_or_else(|| (**uid).to_string())
            })
            .unwrap_or_default()
    }

    fn is_self_or_ancestor(&self, pid: Pid) -> bool {
        let mut cursor = Pid::from_u32(self.self_pid);
        for _ in 0..64 {
            if cursor == pid {
                return true;
            }
            match self.sys.process(cursor).and_then(|p| p.parent()) {
                Some(parent) if parent != cursor => cursor = parent,
                _ => break,
            }
        }
        false
    }

    fn is_protected(&self, pid: Pid, proc_: &Process) -> bool {
        if pid.as_u32() <= 1 || is_kernel_thread(proc_) || self.is_self_or_ancestor(pid) {
            return true;
        }
        let name = display_name(proc_);
        if PROTECTED_NAMES.contains(&name.as_str()) {
            return true;
        }
        // The SSH listener is the only way back into a VPS; its per-session children may be stopped.
        name == "sshd" && proc_.parent().map(|p| p.as_u32()) == Some(1)
    }

    fn process_entry(&self, pid: Pid, proc_: &Process) -> ProcessEntry {
        let disk = proc_.disk_usage();
        ProcessEntry {
            pid: pid.as_u32(),
            parent_pid: proc_.parent().map(|p| p.as_u32()),
            name: display_name(proc_),
            cpu_usage: (proc_.cpu_usage() / self.logical_cpus()).clamp(0.0, 100.0),
            memory_bytes: proc_.memory(),
            disk_read_bytes: disk.total_read_bytes,
            disk_written_bytes: disk.total_written_bytes,
            exe_path: proc_
                .exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            command: command_line(proc_),
            user: self.user_name(proc_),
            status: format!("{:?}", proc_.status()),
            start_time: proc_.start_time(),
            is_protected: self.is_protected(pid, proc_),
        }
    }

    fn user_processes(&self) -> impl Iterator<Item = (Pid, &Process)> {
        self.sys
            .processes()
            .iter()
            .filter(|(_, p)| !is_kernel_thread(p))
            .map(|(pid, p)| (*pid, p))
    }

    fn top_processes(&self) -> Vec<ProcessEntry> {
        // Group by application name so multi-process services (php-fpm, postgres, nginx) count once.
        let mut groups: HashMap<String, ProcessEntry> = HashMap::new();
        for (pid, proc_) in self.user_processes() {
            let entry = self.process_entry(pid, proc_);
            groups
                .entry(entry.name.clone())
                .and_modify(|e| {
                    e.cpu_usage = (e.cpu_usage + entry.cpu_usage).min(100.0);
                    e.memory_bytes = e.memory_bytes.saturating_add(entry.memory_bytes);
                    e.disk_read_bytes = e.disk_read_bytes.saturating_add(entry.disk_read_bytes);
                    e.disk_written_bytes = e
                        .disk_written_bytes
                        .saturating_add(entry.disk_written_bytes);
                })
                .or_insert(entry);
        }
        let all: Vec<ProcessEntry> = groups.into_values().collect();
        let mut by_ram = all.clone();
        by_ram.sort_by_key(|e| std::cmp::Reverse(e.memory_bytes));
        let mut by_cpu = all;
        by_cpu.sort_by(|a, b| b.cpu_usage.total_cmp(&a.cpu_usage));

        // Union of the heaviest RAM and CPU groups, so the dashboard's CPU tab is never empty.
        let mut top: Vec<ProcessEntry> = by_ram.into_iter().take(8).collect();
        for entry in by_cpu.into_iter().take(6) {
            if !top.iter().any(|e| e.name == entry.name) {
                top.push(entry);
            }
        }
        top
    }

    fn disk_entries(&self) -> Vec<DiskEntry> {
        let mut entries: Vec<DiskEntry> = Vec::new();
        for disk in self.disks.iter() {
            let mount_point = disk.mount_point().to_string_lossy().into_owned();
            let file_system = disk.file_system().to_string_lossy().into_owned();
            let total = disk.total_space();
            if total == 0 || is_noise_mount(&mount_point, &file_system) {
                continue;
            }
            let name = disk.name().to_string_lossy().into_owned();
            let available = disk.available_space();
            let used = total.saturating_sub(available);
            let entry = DiskEntry {
                name,
                mount_point,
                file_system,
                kind: format!("{:?}", disk.kind()),
                total_space: total,
                available_space: available,
                used_space: used,
                used_percent: percent(used, total),
                is_removable: disk.is_removable(),
            };
            // One device can be mounted many times (bind mounts, btrfs subvolumes): keep the
            // shortest mount point, which is the one an administrator recognizes.
            match entries.iter_mut().find(|e| e.name == entry.name) {
                Some(existing) => {
                    if entry.mount_point.len() < existing.mount_point.len() {
                        *existing = entry;
                    }
                }
                None => entries.push(entry),
            }
        }
        entries.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
        entries
    }

    fn temperatures(&self) -> Vec<TempReading> {
        let mut temps: Vec<TempReading> = self
            .components
            .iter()
            .filter_map(|c| {
                c.temperature().map(|t| TempReading {
                    label: c.label().to_string(),
                    celsius: (t * 10.0).round() / 10.0,
                })
            })
            .filter(|t| t.celsius > 5.0 && t.celsius < 125.0)
            .collect();
        if let Some(gpu_t) = self.gpu.as_ref().and_then(|g| g.temperature_c) {
            if gpu_t > 5.0 && gpu_t < 125.0 {
                temps.push(TempReading {
                    label: "GPU".to_string(),
                    celsius: (gpu_t * 10.0).round() / 10.0,
                });
            }
        }
        temps.sort_by(|a, b| b.celsius.total_cmp(&a.celsius));
        temps
    }
}

fn percent(part: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (part as f64 / total as f64 * 100.0) as f32
    }
}

fn rate(delta: u64, elapsed_secs: f64) -> u64 {
    if elapsed_secs <= 0.0 {
        0
    } else {
        (delta as f64 / elapsed_secs) as u64
    }
}

fn read_load_average() -> [f64; 3] {
    System::load_average()
        .map(|l| [l.one, l.five, l.fifteen])
        .unwrap_or([0.0; 3])
}

fn is_kernel_thread(proc_: &Process) -> bool {
    proc_.thread_kind() == Some(ThreadKind::Kernel)
}

/// Snap, container and other per-application mounts that are not real server storage.
fn is_noise_mount(mount_point: &str, file_system: &str) -> bool {
    const NOISE_PREFIXES: &[&str] = &[
        "/snap/",
        "/var/snap/",
        "/var/lib/docker/",
        "/var/lib/containers/",
        "/var/lib/kubelet/",
        "/var/lib/lxcfs",
        "/dev/",
        "/boot/efi",
    ];
    if NOISE_PREFIXES.iter().any(|p| mount_point.starts_with(p)) {
        return true;
    }
    // Inside a container the root file system itself is an overlay; keep that one.
    (file_system == "overlay" && mount_point != "/")
        || file_system.starts_with("fuse.")
        // Read-only image file systems are always 100% full by design.
        || matches!(
            file_system,
            "squashfs" | "iso9660" | "erofs" | "ramfs" | "nsfs" | "efivarfs" | "fusectl" | "binfmt_misc"
        )
}

/// The kernel truncates process names to 15 bytes; recover the full name when possible.
fn display_name(proc_: &Process) -> String {
    let comm = proc_.name().to_string_lossy();
    if comm.len() >= 15 {
        let exe_name = proc_.exe().and_then(|e| e.file_name()).map(|f| {
            f.to_string_lossy()
                .trim_end_matches(" (deleted)")
                .to_string()
        });
        if let Some(full) = exe_name.filter(|f| f.starts_with(comm.as_ref())) {
            return full;
        }
        if let Some(first) = proc_.cmd().first() {
            let first = first.to_string_lossy();
            let base = first.rsplit('/').next().unwrap_or(&first);
            if base.starts_with(comm.as_ref()) && !base.contains(char::is_whitespace) {
                return base.to_string();
            }
        }
    }
    comm.into_owned()
}

fn command_line(proc_: &Process) -> String {
    let joined = proc_
        .cmd()
        .iter()
        .map(|part| part.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.chars().count() > MAX_COMMAND_CHARS {
        let mut truncated: String = joined.chars().take(MAX_COMMAND_CHARS - 1).collect();
        truncated.push('…');
        truncated
    } else {
        joined
    }
}

/// Sums sectors read/written of whole block devices from `/proc/diskstats`.
fn read_disk_io_counters() -> Option<DiskIoCounters> {
    let content = std::fs::read_to_string("/proc/diskstats").ok()?;
    Some(parse_diskstats(&content, |name| {
        Path::new("/sys/block").join(name).exists()
    }))
}

fn parse_diskstats(content: &str, is_whole_device: impl Fn(&str) -> bool) -> DiskIoCounters {
    // Stacked and virtual devices would double count the I/O of the disks below them.
    const SKIPPED_PREFIXES: &[&str] = &["loop", "ram", "zram", "dm-", "md", "sr", "fd"];
    const SECTOR_BYTES: u64 = 512;

    let mut counters = DiskIoCounters {
        read_bytes: 0,
        written_bytes: 0,
    };
    for line in content.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        let name = fields[2];
        if SKIPPED_PREFIXES.iter().any(|p| name.starts_with(p)) || !is_whole_device(name) {
            continue;
        }
        let sectors_read: u64 = fields[5].parse().unwrap_or(0);
        let sectors_written: u64 = fields[9].parse().unwrap_or(0);
        counters.read_bytes = counters
            .read_bytes
            .saturating_add(sectors_read.saturating_mul(SECTOR_BYTES));
        counters.written_bytes = counters
            .written_bytes
            .saturating_add(sectors_written.saturating_mul(SECTOR_BYTES));
    }
    counters
}

/// Queries the first NVIDIA GPU through `nvidia-smi`; `None` when the tool is missing or fails.
fn fetch_nvidia_gpu_metric() -> Option<GpuMetric> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_nvidia_smi(&String::from_utf8_lossy(&output.stdout))
}

fn parse_nvidia_smi(text: &str) -> Option<GpuMetric> {
    let line = text.lines().next()?;
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 5 {
        return None;
    }
    Some(GpuMetric {
        name: parts[0].to_string(),
        utilization_percent: parts[1].parse().ok(),
        memory_used_mb: parts[2].parse().ok(),
        memory_total_mb: parts[3].parse().ok(),
        temperature_c: parts[4].parse().ok(),
        source: "nvidia-smi".to_string(),
    })
}

pub fn capture_snapshot(state: &Mutex<MonitorState>) -> SystemSnapshot {
    // nvidia-smi takes tens of milliseconds: run it without holding the monitor lock.
    let poll_gpu = {
        let mut guard = lock(state);
        if guard.has_nvidia_smi && guard.last_gpu_poll.elapsed() >= GPU_POLL_INTERVAL {
            guard.last_gpu_poll = Instant::now();
            true
        } else {
            false
        }
    };
    let polled_gpu = poll_gpu.then(fetch_nvidia_gpu_metric);

    let mut guard = lock(state);
    if let Some(Some(gpu)) = polled_gpu {
        guard.gpu = Some(gpu);
    }
    guard.refresh_core();
    guard.refresh_processes();
    guard.refresh_slow();

    let cpus = guard.sys.cpus();
    let cpu_cores: Vec<f32> = cpus.iter().map(|c| c.usage()).collect();
    let memory_total = guard.sys.total_memory();
    let memory_used = guard.sys.used_memory();

    SystemSnapshot {
        timestamp: Utc::now().timestamp_millis(),
        hostname: guard.hostname.clone(),
        os_version: guard.os_version.clone(),
        kernel_version: guard.kernel_version.clone(),
        uptime_secs: System::uptime().unwrap_or(0),
        username: guard.username.clone(),
        is_root: guard.is_root,
        cpu_brand: cpus
            .first()
            .map(|c| c.brand().trim().to_string())
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| "Unknown CPU".to_string()),
        cpu_usage: guard.sys.global_cpu_usage(),
        cpu_frequency_mhz: cpus.first().map(|c| c.frequency()).unwrap_or(0),
        physical_cores: System::physical_core_count().unwrap_or(cpu_cores.len()),
        cpu_cores,
        load_average: guard.load_average,
        memory_total,
        memory_used,
        memory_available: guard.sys.available_memory(),
        memory_free: guard.sys.free_memory(),
        memory_percent: percent(memory_used, memory_total),
        swap_total: guard.sys.total_swap(),
        swap_used: guard.sys.used_swap(),
        disks: guard.disk_entries(),
        disk_read_bytes_per_sec: guard.disk_io_rate.0,
        disk_write_bytes_per_sec: guard.disk_io_rate.1,
        net_rx_bytes_per_sec: guard.net.rx_bytes_per_sec,
        net_tx_bytes_per_sec: guard.net.tx_bytes_per_sec,
        net_total_rx: guard.net.total_rx,
        net_total_tx: guard.net.total_tx,
        network_interfaces: guard.net.interfaces.clone(),
        process_count: guard.user_processes().count(),
        gpu: guard.gpu.clone(),
        temperatures: guard.temperatures(),
        top_processes: guard.top_processes(),
    }
}

/// Cheap periodic tick that keeps the 24-hour history recording while no browser is open.
pub fn sample_background(state: &Mutex<MonitorState>) {
    lock(state).refresh_core();
}

pub fn list_processes(state: &Mutex<MonitorState>) -> Vec<ProcessEntry> {
    let mut guard = lock(state);
    guard.refresh_processes();
    let mut items: Vec<ProcessEntry> = guard
        .user_processes()
        .map(|(pid, proc_)| guard.process_entry(pid, proc_))
        .collect();
    items.sort_by_key(|e| std::cmp::Reverse(e.memory_bytes));
    items
}

pub fn telemetry_history(state: &Mutex<MonitorState>, hours: u32) -> Vec<HistoryPoint> {
    lock(state).history.query_hours(hours)
}

/// Display name and protection flag for a set of PIDs (used by the listening-ports view).
pub fn describe_pids(state: &Mutex<MonitorState>, pids: &[u32]) -> HashMap<u32, (String, bool)> {
    let mut guard = lock(state);
    guard.refresh_processes();
    pids.iter()
        .filter_map(|&pid| {
            let key = Pid::from_u32(pid);
            let proc_ = guard.sys.process(key)?;
            Some((pid, (display_name(proc_), guard.is_protected(key, proc_))))
        })
        .collect()
}

#[derive(Debug, Clone)]
struct Target {
    pid: Pid,
    start_time: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct TerminateOutcome {
    /// Exited after SIGTERM (or were already gone).
    stopped: usize,
    /// Needed SIGKILL.
    forced: usize,
    /// Could not be signalled or survived SIGKILL.
    failed: usize,
}

fn alive_targets(state: &Mutex<MonitorState>, targets: &[Target]) -> Vec<Target> {
    let pids: Vec<Pid> = targets.iter().map(|t| t.pid).collect();
    let mut guard = lock(state);
    guard.sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    targets
        .iter()
        .filter(|t| {
            guard.sys.process(t.pid).is_some_and(|p| {
                p.start_time() == t.start_time && p.status() != ProcessStatus::Zombie
            })
        })
        .cloned()
        .collect()
}

fn wait_for_exit(state: &Mutex<MonitorState>, targets: &[Target], grace: Duration) -> Vec<Target> {
    let deadline = Instant::now() + grace;
    let mut alive = alive_targets(state, targets);
    while !alive.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        alive = alive_targets(state, &alive);
    }
    alive
}

fn send_signal(state: &Mutex<MonitorState>, targets: &[Target], signal: Signal) -> Vec<Target> {
    let guard = lock(state);
    targets
        .iter()
        .filter(|t| {
            guard
                .sys
                .process(t.pid)
                .filter(|p| p.start_time() == t.start_time)
                .is_some_and(|p| p.kill_with(signal).unwrap_or(false))
        })
        .cloned()
        .collect()
}

/// SIGTERM first so services can shut down cleanly, then SIGKILL for whatever is still running.
fn terminate(state: &Mutex<MonitorState>, targets: &[Target]) -> TerminateOutcome {
    let mut outcome = TerminateOutcome::default();

    let signalled = send_signal(state, targets, Signal::Term);
    // Targets that could not be signalled either vanished already or belong to another user.
    let unsignalled: Vec<Target> = targets
        .iter()
        .filter(|t| !signalled.iter().any(|s| s.pid == t.pid))
        .cloned()
        .collect();
    let denied = alive_targets(state, &unsignalled);
    outcome.failed += denied.len();
    outcome.stopped += unsignalled.len() - denied.len();

    let survivors = wait_for_exit(state, &signalled, TERM_GRACE);
    outcome.stopped += signalled.len() - survivors.len();
    if survivors.is_empty() {
        return outcome;
    }

    send_signal(state, &survivors, Signal::Kill);
    let unkillable = wait_for_exit(state, &survivors, KILL_GRACE);
    outcome.forced += survivors.len() - unkillable.len();
    outcome.failed += unkillable.len();
    outcome
}

fn permission_hint(is_root: bool, lang: Lang) -> &'static str {
    if is_root {
        lang.tr(
            "Proses tidak merespons sinyal penghentian.",
            "The process did not respond to the stop signal.",
        )
    } else {
        lang.tr(
            "Izin ditolak: jalankan server MyDevice sebagai root untuk menghentikan proses milik pengguna lain.",
            "Permission denied: run the MyDevice server as root to stop processes of other users.",
        )
    }
}

pub fn kill_process_by_pid(
    state: &Mutex<MonitorState>,
    pid: u32,
    kill_tree: bool,
    expected_start_time: Option<u64>,
    lang: Lang,
) -> Result<String, KillError> {
    let en = lang.is_en();
    let (name, targets, is_root) = {
        let mut guard = lock(state);
        guard.force_refresh_processes();
        let key = Pid::from_u32(pid);
        let Some(proc_) = guard.sys.process(key) else {
            return Err(KillError::NotFound(if en {
                format!("Process with PID {pid} not found.")
            } else {
                format!("Proses dengan PID {pid} tidak ditemukan.")
            }));
        };
        let name = display_name(proc_);
        if expected_start_time.is_some_and(|t| t != proc_.start_time()) {
            return Err(KillError::Stale(if en {
                format!("PID {pid} now belongs to a different process ('{name}'). Refresh the list and try again.")
            } else {
                format!("PID {pid} sekarang dipakai proses lain ('{name}'). Segarkan daftar lalu coba lagi.")
            }));
        }
        if guard.is_protected(key, proc_) {
            return Err(KillError::Protected(if en {
                format!("'{name}' (PID {pid}) is a critical system process and is protected from termination.")
            } else {
                format!("'{name}' (PID {pid}) adalah proses sistem penting dan dilindungi agar tidak dihentikan.")
            }));
        }

        let mut targets = vec![Target {
            pid: key,
            start_time: proc_.start_time(),
        }];
        if kill_tree {
            // Breadth-first walk over parent links; protected descendants are left running.
            let mut seen: HashSet<Pid> = HashSet::from([key]);
            let mut frontier = vec![key];
            while let Some(parent) = frontier.pop() {
                for (child_pid, child) in guard.sys.processes() {
                    if child.parent() == Some(parent)
                        && seen.insert(*child_pid)
                        && !guard.is_protected(*child_pid, child)
                    {
                        targets.push(Target {
                            pid: *child_pid,
                            start_time: child.start_time(),
                        });
                        frontier.push(*child_pid);
                    }
                }
            }
            // Children first, so a supervisor cannot respawn them while it is being stopped.
            targets.reverse();
        }
        (name, targets, guard.is_root)
    };

    let children = targets.len() - 1;
    let outcome = terminate(state, &targets);
    if outcome.failed > 0 {
        return Err(KillError::Failed(if en {
            format!(
                "Failed to stop '{name}' (PID {pid}). {}",
                permission_hint(is_root, lang)
            )
        } else {
            format!(
                "Gagal menghentikan '{name}' (PID {pid}). {}",
                permission_hint(is_root, lang)
            )
        }));
    }

    let forced_note = if outcome.forced > 0 {
        lang.tr(
            " (dipaksa dengan SIGKILL karena tidak merespons SIGTERM)",
            " (forced with SIGKILL after SIGTERM was ignored)",
        )
    } else {
        ""
    };
    Ok(match (en, children) {
        (true, 0) => format!("Process '{name}' (PID {pid}) stopped{forced_note}."),
        (true, n) => {
            format!("Process '{name}' (PID {pid}) and {n} child processes stopped{forced_note}.")
        }
        (false, 0) => format!("Proses '{name}' (PID {pid}) berhasil dihentikan{forced_note}."),
        (false, n) => format!(
            "Proses '{name}' (PID {pid}) beserta {n} sub-proses berhasil dihentikan{forced_note}."
        ),
    })
}

/// Stops every process whose display name matches exactly (for example all `php-fpm` workers).
pub fn kill_processes_by_name(
    state: &Mutex<MonitorState>,
    name: &str,
    lang: Lang,
) -> Result<String, KillError> {
    let en = lang.is_en();
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_PROCESS_NAME_CHARS
        || trimmed.chars().any(char::is_control)
    {
        return Err(KillError::Invalid(
            lang.tr("Nama proses tidak valid.", "Invalid process name.")
                .to_string(),
        ));
    }

    let (targets, protected, is_root) = {
        let mut guard = lock(state);
        guard.force_refresh_processes();
        let mut targets = Vec::new();
        let mut protected = 0usize;
        for (pid, proc_) in guard.user_processes() {
            if display_name(proc_) != trimmed {
                continue;
            }
            if guard.is_protected(pid, proc_) {
                protected += 1;
            } else {
                targets.push(Target {
                    pid,
                    start_time: proc_.start_time(),
                });
            }
        }
        (targets, protected, guard.is_root)
    };

    if targets.is_empty() {
        return Err(if protected > 0 {
            KillError::Protected(if en {
                format!(
                    "'{trimmed}' is a critical system process and is protected from termination."
                )
            } else {
                format!("'{trimmed}' adalah proses sistem penting dan dilindungi agar tidak dihentikan.")
            })
        } else {
            KillError::NotFound(if en {
                format!("No running process named '{trimmed}'.")
            } else {
                format!("Tidak ada proses berjalan bernama '{trimmed}'.")
            })
        });
    }

    let outcome = terminate(state, &targets);
    let stopped = outcome.stopped + outcome.forced;
    if stopped == 0 {
        return Err(KillError::Failed(if en {
            format!(
                "Failed to close '{trimmed}'. {}",
                permission_hint(is_root, lang)
            )
        } else {
            format!(
                "Gagal menutup '{trimmed}'. {}",
                permission_hint(is_root, lang)
            )
        }));
    }

    let skipped = outcome.failed + protected;
    Ok(match (en, skipped) {
        (true, 0) => format!("Application '{trimmed}' closed ({stopped} processes stopped)."),
        (true, n) => format!(
            "Application '{trimmed}': {stopped} processes stopped, {n} could not be stopped."
        ),
        (false, 0) => {
            format!("Aplikasi '{trimmed}' berhasil ditutup ({stopped} proses dihentikan).")
        }
        (false, n) => format!(
            "Aplikasi '{trimmed}': {stopped} proses dihentikan, {n} tidak dapat dihentikan."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn test_state() -> Mutex<MonitorState> {
        let path = std::env::temp_dir().join(format!(
            "mydevice-monitor-test-{}-{:?}.json",
            std::process::id(),
            std::thread::current().id()
        ));
        Mutex::new(MonitorState::new(path).expect("monitor state"))
    }

    #[test]
    fn diskstats_counts_whole_devices_only() {
        let content = "\
   7       0 loop0 10 0 800 0 0 0 0 0 0 0 0
 253       0 vda 100 0 2000 0 50 0 1000 0 0 0 0
 253       1 vda1 90 0 1800 0 50 0 1000 0 0 0 0
 254       0 dm-0 90 0 1800 0 50 0 1000 0 0 0 0
 259       0 nvme0n1 5 0 16 0 2 0 8 0 0 0 0
garbage line";
        let counters = parse_diskstats(content, |name| name != "vda1");
        assert_eq!(counters.read_bytes, (2000 + 16) * 512);
        assert_eq!(counters.written_bytes, (1000 + 8) * 512);
    }

    #[test]
    fn nvidia_smi_csv_is_parsed() {
        let gpu = parse_nvidia_smi("Tesla T4, 37, 1024, 15360, 55\n").expect("gpu");
        assert_eq!(gpu.name, "Tesla T4");
        assert_eq!(gpu.utilization_percent, Some(37.0));
        assert_eq!(gpu.memory_total_mb, Some(15360));
        assert!(parse_nvidia_smi("").is_none());
        assert!(parse_nvidia_smi("only, three, fields").is_none());
    }

    #[test]
    fn noise_mounts_are_hidden() {
        assert!(is_noise_mount("/snap/core22/1234", "squashfs"));
        assert!(is_noise_mount(
            "/var/lib/docker/overlay2/abc/merged",
            "overlay"
        ));
        assert!(is_noise_mount("/boot/efi", "vfat"));
        assert!(is_noise_mount("/mnt/image", "squashfs"));
        assert!(!is_noise_mount("/", "overlay"));
        assert!(!is_noise_mount("/", "ext4"));
        assert!(!is_noise_mount("/boot", "ext4"));
        assert!(!is_noise_mount("/mnt/data", "xfs"));
    }

    #[test]
    fn snapshot_reports_sane_values() {
        let state = test_state();
        let snap = capture_snapshot(&state);
        assert!(snap.memory_total > 0);
        assert!(!snap.cpu_cores.is_empty());
        assert!(snap.process_count > 0);
        assert!(snap.memory_percent >= 0.0 && snap.memory_percent <= 100.0);
        assert!(!snap.hostname.is_empty());
    }

    #[test]
    fn own_process_and_init_are_protected() {
        let state = test_state();
        let own = kill_process_by_pid(&state, std::process::id(), false, None, Lang::En);
        assert!(matches!(own, Err(KillError::Protected(_))));
        let init = kill_process_by_pid(&state, 1, true, None, Lang::En);
        assert!(matches!(init, Err(KillError::Protected(_))));
        let listed = list_processes(&state);
        let me = listed
            .iter()
            .find(|p| p.pid == std::process::id())
            .expect("own process is listed");
        assert!(me.is_protected);
    }

    #[test]
    fn rejects_invalid_or_unknown_names_and_pids() {
        let state = test_state();
        assert!(matches!(
            kill_processes_by_name(&state, "  ", Lang::En),
            Err(KillError::Invalid(_))
        ));
        assert!(matches!(
            kill_processes_by_name(&state, "bad\nname", Lang::Id),
            Err(KillError::Invalid(_))
        ));
        assert!(matches!(
            kill_processes_by_name(&state, "mydevice-no-such-process", Lang::En),
            Err(KillError::NotFound(_))
        ));
        assert!(matches!(
            kill_process_by_pid(&state, u32::MAX - 1, false, None, Lang::En),
            Err(KillError::NotFound(_))
        ));
    }

    #[test]
    fn stale_start_time_is_refused_and_matching_one_kills() {
        let state = test_state();
        let mut child = Command::new("sleep")
            .arg("300")
            .stdout(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();

        let start_time = list_processes_fresh(&state)
            .into_iter()
            .find(|p| p.pid == pid)
            .expect("child is listed")
            .start_time;

        let stale = kill_process_by_pid(&state, pid, false, Some(start_time + 1000), Lang::En);
        assert!(matches!(stale, Err(KillError::Stale(_))));

        let msg = kill_process_by_pid(&state, pid, false, Some(start_time), Lang::En)
            .expect("kill succeeds");
        assert!(msg.contains(&pid.to_string()));
        let status = child.wait().expect("child reaped");
        assert!(!status.success());
    }

    #[test]
    fn kill_tree_stops_children_too() {
        let state = test_state();
        let mut parent = Command::new("sh")
            .args(["-c", "sleep 301 & sleep 302 & wait"])
            .stdout(Stdio::null())
            .spawn()
            .expect("spawn sh");
        let pid = parent.id();
        // Give the shell a moment to fork its two children.
        std::thread::sleep(Duration::from_millis(300));

        let msg = kill_process_by_pid(&state, pid, true, None, Lang::En).expect("kill tree");
        assert!(
            msg.contains("2 child processes"),
            "unexpected message: {msg}"
        );
        let _ = parent.wait();

        let remaining = list_processes_fresh(&state)
            .into_iter()
            .filter(|p| p.parent_pid == Some(pid))
            .count();
        assert_eq!(remaining, 0);
    }

    fn list_processes_fresh(state: &Mutex<MonitorState>) -> Vec<ProcessEntry> {
        lock(state).force_refresh_processes();
        list_processes(state)
    }
}
