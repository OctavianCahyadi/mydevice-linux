//! JSON models shared with the web client (camelCase on the wire).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSnapshot {
    pub timestamp: i64,
    pub hostname: String,
    pub os_version: String,
    pub kernel_version: String,
    pub uptime_secs: u64,
    /// OS account the server process runs as (not the web login).
    pub username: String,
    pub is_root: bool,
    pub cpu_brand: String,
    pub cpu_usage: f32,
    pub cpu_frequency_mhz: u64,
    pub cpu_cores: Vec<f32>,
    pub physical_cores: usize,
    /// 1, 5 and 15 minute load averages.
    pub load_average: [f64; 3],
    pub memory_total: u64,
    pub memory_used: u64,
    pub memory_available: u64,
    pub memory_free: u64,
    pub memory_percent: f32,
    pub swap_total: u64,
    pub swap_used: u64,
    pub disks: Vec<DiskEntry>,
    pub disk_read_bytes_per_sec: u64,
    pub disk_write_bytes_per_sec: u64,
    pub net_rx_bytes_per_sec: u64,
    pub net_tx_bytes_per_sec: u64,
    pub net_total_rx: u64,
    pub net_total_tx: u64,
    pub network_interfaces: Vec<NetInterface>,
    pub process_count: usize,
    pub gpu: Option<GpuMetric>,
    pub temperatures: Vec<TempReading>,
    pub top_processes: Vec<ProcessEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskEntry {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub kind: String,
    pub total_space: u64,
    pub available_space: u64,
    pub used_space: u64,
    pub used_percent: f32,
    pub is_removable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetInterface {
    pub name: String,
    /// IPv4 addresses first, then global IPv6 addresses (CIDR notation).
    pub addresses: Vec<String>,
    pub is_up: bool,
    /// False for bridges, tunnels and other software interfaces.
    pub is_physical: bool,
    pub rx_bytes_per_sec: u64,
    pub tx_bytes_per_sec: u64,
    pub total_rx: u64,
    pub total_tx: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuMetric {
    pub name: String,
    pub utilization_percent: Option<f32>,
    pub memory_used_mb: Option<u64>,
    pub memory_total_mb: Option<u64>,
    pub temperature_c: Option<f32>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TempReading {
    pub label: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    /// Share of the whole machine (0–100), not of a single core.
    pub cpu_usage: f32,
    pub memory_bytes: u64,
    pub disk_read_bytes: u64,
    pub disk_written_bytes: u64,
    pub exe_path: String,
    pub command: String,
    pub user: String,
    pub status: String,
    /// Seconds since the Unix epoch; sent back on kill to detect PID reuse.
    pub start_time: u64,
    /// True when the server refuses to terminate this process.
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub timestamp: i64,
    pub cpu_percent: f32,
    pub ram_percent: f32,
    #[serde(default)]
    pub load_avg1: f32,
    pub net_bytes_per_sec: u64,
    pub disk_bytes_per_sec: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListeningPort {
    pub protocol: String,
    pub local_address: String,
    pub local_port: u16,
    pub state: String,
    /// 0 when the owning process is not visible to the server account.
    pub pid: u32,
    pub process_name: String,
    /// True when bound to a wildcard or non-loopback address.
    pub is_exposed: bool,
    /// True when the server refuses to terminate the owning process.
    pub is_protected: bool,
    /// What the firewall does with the port: `open`, `limited`, `restricted`, `blocked`,
    /// `inactive` (firewall off) or `bypass` (published by Docker). `null` for local-only
    /// ports and when the firewall state is not known.
    pub firewall: Option<String>,
}
