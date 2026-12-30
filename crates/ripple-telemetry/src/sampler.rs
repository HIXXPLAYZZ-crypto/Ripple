//! Shared, non-blocking process/container/host telemetry sampler.
//!
//! - Uses a monotonic `Instant` for bot uptime.
//! - Computes real CPU utilization over sampled intervals (never a single-tick zero).
//! - Distinguishes process RSS, container cgroup memory limits, and host total RAM.
//! - Never spawns per-command polling loops; commands read the cached snapshot.

use chrono::Utc;
use parking_lot::RwLock;
use ripple_types::BotSystemSnapshot;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};

use crate::METRICS;

const MAX_HISTORY_SAMPLES: usize = 60;

#[derive(Clone, Debug)]
pub struct TelemetrySampler {
    started_at: Instant,
    pid: Pid,
    peak_rss_bytes: Arc<AtomicU64>,
    last_response_time_ms: Arc<AtomicU64>,
    last_rest_latency_ms: Arc<AtomicU64>,
    active_workloads: Arc<AtomicU64>,
    snapshot: Arc<RwLock<BotSystemSnapshot>>,
    cpu_history: Arc<RwLock<VecDeque<f32>>>,
    rss_mb_history: Arc<RwLock<VecDeque<f64>>>,
    sys: Arc<RwLock<System>>,
}

impl TelemetrySampler {
    pub fn new() -> Self {
        let pid = Pid::from_u32(std::process::id());
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_memory(MemoryRefreshKind::everything())
                .with_processes(ProcessRefreshKind::everything()),
        );
        sys.refresh_memory();
        sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);

        let initial_rss = sys.process(pid).map(|p| p.memory()).filter(|v| *v > 0);
        let peak = Arc::new(AtomicU64::new(initial_rss.unwrap_or(0)));
        let (container_limit, in_container) = detect_container_memory_limit();
        let cpu_cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);

        let snap = BotSystemSnapshot {
            uptime_secs: 0,
            cpu_usage_percent: None, // populated after first real interval sample
            process_rss_bytes: initial_rss,
            peak_rss_bytes: initial_rss,
            container_memory_limit_bytes: container_limit,
            host_memory_total_bytes: non_zero(sys.total_memory()),
            host_memory_used_bytes: non_zero(sys.used_memory()),
            cpu_logical_cores: cpu_cores,
            process_thread_count: read_process_thread_count(),
            in_container,
            sampled_at: Utc::now(),
        };

        Self {
            started_at: Instant::now(),
            pid,
            peak_rss_bytes: peak,
            last_response_time_ms: Arc::new(AtomicU64::new(u64::MAX)),
            last_rest_latency_ms: Arc::new(AtomicU64::new(u64::MAX)),
            active_workloads: Arc::new(AtomicU64::new(0)),
            snapshot: Arc::new(RwLock::new(snap)),
            cpu_history: Arc::new(RwLock::new(VecDeque::with_capacity(MAX_HISTORY_SAMPLES))),
            rss_mb_history: Arc::new(RwLock::new(VecDeque::with_capacity(MAX_HISTORY_SAMPLES))),
            sys: Arc::new(RwLock::new(sys)),
        }
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn record_response_time_ms(&self, ms: u64) {
        self.last_response_time_ms.store(ms, Ordering::Relaxed);
    }

    pub fn last_response_time_ms(&self) -> Option<u64> {
        let v = self.last_response_time_ms.load(Ordering::Relaxed);
        (v != u64::MAX).then_some(v)
    }

    pub fn record_rest_latency_ms(&self, ms: u64) {
        self.last_rest_latency_ms.store(ms, Ordering::Relaxed);
    }

    pub fn last_rest_latency_ms(&self) -> Option<u64> {
        let v = self.last_rest_latency_ms.load(Ordering::Relaxed);
        (v != u64::MAX).then_some(v)
    }

    pub fn set_active_workloads(&self, count: u64) {
        self.active_workloads.store(count, Ordering::Relaxed);
    }

    pub fn active_workloads(&self) -> usize {
        self.active_workloads.load(Ordering::Relaxed) as usize
    }

    /// Reads the latest cached snapshot (zero blocking work, minimal allocation).
    pub fn snapshot(&self) -> BotSystemSnapshot {
        let mut s = self.snapshot.read().clone();
        s.uptime_secs = self.uptime_secs();
        s
    }

    pub fn history(&self) -> (Vec<f32>, Vec<f64>) {
        (
            self.cpu_history.read().iter().copied().collect(),
            self.rss_mb_history.read().iter().copied().collect(),
        )
    }

    /// Computes a real CPU/memory sample using the shared `System` handle.
    /// Intended to be invoked inside `tokio::task::spawn_blocking` on a shared interval.
    pub fn sample_now(&self) {
        let mut sys = self.sys.write();
        sys.refresh_memory();
        sys.refresh_processes(ProcessesToUpdate::Some(&[self.pid]), true);

        let (container_limit, in_container) = detect_container_memory_limit();
        let cpu_cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);

        let (cpu_pct, rss) = match sys.process(self.pid) {
            Some(proc_info) => {
                // Normalize multi-core CPU usage to 0–100% of total capacity.
                let raw_cpu = proc_info.cpu_usage();
                let norm = (raw_cpu / cpu_cores.max(1) as f32).clamp(0.0, 100.0);
                let rss_bytes = proc_info.memory();
                METRICS.process_rss_bytes.set(rss_bytes as f64);
                METRICS.process_cpu_percent.set(norm as f64);
                (Some(norm), non_zero(rss_bytes))
            }
            None => (None, None),
        };

        if let Some(r) = rss {
            let mut prev = self.peak_rss_bytes.load(Ordering::Relaxed);
            while r > prev {
                match self.peak_rss_bytes.compare_exchange(
                    prev,
                    r,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(actual) => prev = actual,
                }
            }
        }
        let peak = non_zero(self.peak_rss_bytes.load(Ordering::Relaxed));

        let snap = BotSystemSnapshot {
            uptime_secs: self.uptime_secs(),
            cpu_usage_percent: cpu_pct,
            process_rss_bytes: rss,
            peak_rss_bytes: peak,
            container_memory_limit_bytes: container_limit,
            host_memory_total_bytes: non_zero(sys.total_memory()),
            host_memory_used_bytes: non_zero(sys.used_memory()),
            cpu_logical_cores: cpu_cores,
            process_thread_count: read_process_thread_count(),
            in_container,
            sampled_at: Utc::now(),
        };

        if let Some(c) = cpu_pct {
            let mut h = self.cpu_history.write();
            if h.len() >= MAX_HISTORY_SAMPLES {
                h.pop_front();
            }
            h.push_back(c);
        }
        if let Some(r) = rss {
            let mut h = self.rss_mb_history.write();
            if h.len() >= MAX_HISTORY_SAMPLES {
                h.pop_front();
            }
            h.push_back(r as f64 / (1024.0 * 1024.0));
        }

        *self.snapshot.write() = snap;
    }

    /// Starts one shared background sampling loop (default every 5 seconds).
    /// Runs `sample_now` via `spawn_blocking` so Tokio executor threads never block.
    pub fn spawn_background_loop(&self, interval: Duration) {
        let sampler = self.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                let s = sampler.clone();
                let _ = tokio::task::spawn_blocking(move || s.sample_now()).await;
            }
        });
    }
}

impl Default for TelemetrySampler {
    fn default() -> Self {
        Self::new()
    }
}

fn non_zero(v: u64) -> Option<u64> {
    (v > 0).then_some(v)
}

/// Detects Docker/Kubernetes cgroup v2 or v1 memory limits on Linux.
/// Returns `(limit_bytes, in_container)`.
fn detect_container_memory_limit() -> (Option<u64>, bool) {
    #[cfg(target_os = "linux")]
    {
        let in_container = std::path::Path::new("/.dockerenv").exists()
            || std::fs::read_to_string("/proc/1/cgroup")
                .map(|s| s.contains("docker") || s.contains("kubepods") || s.contains("containerd"))
                .unwrap_or(false);

        // cgroup v2
        if let Ok(raw) = std::fs::read_to_string("/sys/fs/cgroup/memory.max") {
            let trimmed = raw.trim();
            if trimmed != "max" {
                if let Ok(val) = trimmed.parse::<u64>() {
                    if val > 0 && val < (1u64 << 50) {
                        return (Some(val), true);
                    }
                }
            }
        }
        // cgroup v1 fallback
        if let Ok(raw) = std::fs::read_to_string("/sys/fs/cgroup/memory/memory.limit_in_bytes") {
            if let Ok(val) = raw.trim().parse::<u64>() {
                // Ignore sentinel values (~9e18) meaning "unlimited"
                if val > 0 && val < (1u64 << 50) {
                    return (Some(val), true);
                }
            }
        }
        (None, in_container)
    }
    #[cfg(not(target_os = "linux"))]
    {
        (None, false)
    }
}

/// Reads current OS thread count for the bot process when supported (Linux `/proc/self/status`).
fn read_process_thread_count() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let raw = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in raw.lines() {
            if let Some(rest) = line.strip_prefix("Threads:") {
                return rest.trim().parse::<u64>().ok();
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Calculates overall cache hit rate percentage from Prometheus counters, or `None` if no lookups yet.
pub fn cache_hit_rate_percent() -> Option<f64> {
    let hits = METRICS.cache_hits_total.with_label_values(&["local"]).get()
        + METRICS.cache_hits_total.with_label_values(&["redis"]).get();
    let misses = METRICS
        .cache_misses_total
        .with_label_values(&["local"])
        .get()
        + METRICS
            .cache_misses_total
            .with_label_values(&["redis"])
            .get();
    let total = hits + misses;
    if total <= 0.0 {
        None
    } else {
        Some((hits / total) * 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampler_measures_real_process_memory_and_uptime() {
        let s = TelemetrySampler::new();
        std::thread::sleep(Duration::from_millis(60));
        s.sample_now();
        let snap = s.snapshot();
        assert!(snap.process_rss_bytes.unwrap_or(0) > 0);
        assert!(snap.cpu_logical_cores >= 1);
        assert!(snap.peak_rss_bytes.unwrap_or(0) >= snap.process_rss_bytes.unwrap_or(0));
    }

    #[test]
    fn response_and_rest_latency_return_none_when_unset() {
        let s = TelemetrySampler::new();
        assert_eq!(s.last_response_time_ms(), None);
        assert_eq!(s.last_rest_latency_ms(), None);
        s.record_response_time_ms(42);
        s.record_rest_latency_ms(24);
        assert_eq!(s.last_response_time_ms(), Some(42));
        assert_eq!(s.last_rest_latency_ms(), Some(24));
    }
}
