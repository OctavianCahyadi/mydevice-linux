//! Persistent 24-hour telemetry ring buffer (one sample per minute, small JSON file on disk).

use crate::models::HistoryPoint;
use chrono::Utc;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

const MAX_POINTS: usize = 1440; // 24 hours at 1 sample/minute
const WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
const RECORD_INTERVAL_SECS: u64 = 60;

pub struct HistorySample {
    pub cpu_percent: f32,
    pub ram_percent: f32,
    pub load_avg1: f32,
    pub net_bytes_per_sec: u64,
    pub disk_bytes_per_sec: u64,
}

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

fn sanitize_load(v: f32) -> f32 {
    if v.is_finite() && v >= 0.0 {
        (v * 100.0).round() / 100.0
    } else {
        0.0
    }
}

impl TelemetryHistoryStore {
    pub fn load(storage_path: PathBuf) -> Self {
        let mut points: VecDeque<HistoryPoint> = fs::read_to_string(&storage_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<HistoryPoint>>(&s).ok())
            .map(|v| {
                v.into_iter()
                    .filter(|p| p.cpu_percent.is_finite() && p.ram_percent.is_finite())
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

    /// Records a sample if at least one minute has passed since the previous stored point.
    pub fn maybe_record(&mut self, sample: HistorySample) {
        if let Some(last) = self.last_recorded {
            if last.elapsed().as_secs() < RECORD_INTERVAL_SECS {
                return;
            }
        }
        let now_ms = Utc::now().timestamp_millis();
        self.points.push_back(HistoryPoint {
            timestamp: now_ms,
            cpu_percent: sanitize_pct(sample.cpu_percent),
            ram_percent: sanitize_pct(sample.ram_percent),
            load_avg1: sanitize_load(sample.load_avg1),
            net_bytes_per_sec: sample.net_bytes_per_sec,
            disk_bytes_per_sec: sample.disk_bytes_per_sec,
        });
        prune_points(&mut self.points, now_ms);
        self.last_recorded = Some(Instant::now());
        self.persist();
    }

    pub fn query_hours(&self, hours: u32) -> Vec<HistoryPoint> {
        let clamped = i64::from(hours.clamp(1, 24));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(cpu: f32) -> HistorySample {
        HistorySample {
            cpu_percent: cpu,
            ram_percent: 40.0,
            load_avg1: 0.5,
            net_bytes_per_sec: 10,
            disk_bytes_per_sec: 20,
        }
    }

    #[test]
    fn records_once_per_minute_and_survives_reload() {
        let dir = std::env::temp_dir().join(format!("mydevice-history-{}", std::process::id()));
        let path = dir.join("telemetry_24h.json");
        let _ = fs::remove_dir_all(&dir);

        let mut store = TelemetryHistoryStore::load(path.clone());
        store.maybe_record(sample(12.34));
        store.maybe_record(sample(99.0)); // ignored: inside the same minute
        assert_eq!(store.query_hours(1).len(), 1);

        let reloaded = TelemetryHistoryStore::load(path);
        let points = reloaded.query_hours(24);
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].cpu_percent, 12.3);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitizes_out_of_range_values() {
        assert_eq!(sanitize_pct(f32::NAN), 0.0);
        assert_eq!(sanitize_pct(250.0), 100.0);
        assert_eq!(sanitize_load(-1.0), 0.0);
    }

    #[test]
    fn prunes_points_older_than_24_hours() {
        let now = Utc::now().timestamp_millis();
        let mut points: VecDeque<HistoryPoint> = VecDeque::new();
        for age_hours in [30, 25, 2, 1] {
            points.push_back(HistoryPoint {
                timestamp: now - age_hours * 60 * 60 * 1000,
                cpu_percent: 1.0,
                ram_percent: 1.0,
                load_avg1: 0.0,
                net_bytes_per_sec: 0,
                disk_bytes_per_sec: 0,
            });
        }
        prune_points(&mut points, now);
        assert_eq!(points.len(), 2);
    }
}
