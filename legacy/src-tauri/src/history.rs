//! Lightweight persistent 24-hour telemetry history ring-buffer (~90 KB max on disk, zero external DB bloat).

use crate::models::HistoryPoint;
use chrono::Utc;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

const MAX_POINTS: usize = 1440; // 24 hours at 1 sample/minute
const WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

pub struct TelemetryHistoryStore {
    points: VecDeque<HistoryPoint>,
    last_recorded: Option<Instant>,
    storage_path: PathBuf,
}

fn sanitize_pct(v: f32) -> f32 {
    if v.is_finite() {
        (v.clamp(0.0, 100.0) * 10.0).round() / 10.0
    } else {
        0.0
    }
}

impl TelemetryHistoryStore {
    pub fn load() -> Self {
        let storage_path = resolve_storage_path();
        let mut points: VecDeque<HistoryPoint> = fs::read_to_string(&storage_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<HistoryPoint>>(&s).ok())
            .map(|v| {
                v.into_iter()
                    .filter(|p| {
                        p.cpu_percent.is_finite()
                            && p.ram_percent.is_finite()
                            && p.gpu_percent.is_finite()
                    })
                    .collect()
            })
            .unwrap_or_default();

        prune_points(&mut points, Utc::now().timestamp_millis());

        Self {
            points,
            last_recorded: None,
            storage_path,
        }
    }

    /// Records a telemetry sample if at least 60s have elapsed since the previous persisted point.
    pub fn maybe_record(
        &mut self,
        cpu_percent: f32,
        ram_percent: f32,
        gpu_percent: f32,
        net_bytes_per_sec: u64,
        disk_bytes_per_sec: u64,
    ) {
        if let Some(last) = self.last_recorded {
            if last.elapsed().as_secs() < 60 {
                return;
            }
        }
        let now_ms = Utc::now().timestamp_millis();
        self.points.push_back(HistoryPoint {
            timestamp: now_ms,
            cpu_percent: sanitize_pct(cpu_percent),
            ram_percent: sanitize_pct(ram_percent),
            gpu_percent: sanitize_pct(gpu_percent),
            net_bytes_per_sec,
            disk_bytes_per_sec,
        });
        prune_points(&mut self.points, now_ms);
        self.last_recorded = Some(Instant::now());
        self.persist();
    }

    pub fn query_hours(&self, hours: u32) -> Vec<HistoryPoint> {
        let clamped = hours.clamp(1, 24) as i64;
        let cutoff = Utc::now().timestamp_millis() - (clamped * 60 * 60 * 1000);
        self.points
            .iter()
            .filter(|p| p.timestamp >= cutoff)
            .cloned()
            .collect()
    }

    fn persist(&self) {
        if let Some(parent) = self.storage_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&self.points) {
            let tmp = self.storage_path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &self.storage_path);
            }
        }
    }
}

fn prune_points(points: &mut VecDeque<HistoryPoint>, now_ms: i64) {
    let cutoff = now_ms - WINDOW_MS;
    while let Some(front) = points.front() {
        if front.timestamp < cutoff || points.len() > MAX_POINTS {
            points.pop_front();
        } else {
            break;
        }
    }
}

fn resolve_storage_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("MyDevice").join("telemetry_24h.json")
}
