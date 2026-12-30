//! Structured tracing and bounded-cardinality Prometheus telemetry for Ripple.

pub mod sampler;

pub use sampler::*;

use once_cell::sync::Lazy;
use prometheus::{
    register_counter_vec_with_registry, register_gauge_with_registry,
    register_histogram_vec_with_registry, register_histogram_with_registry, CounterVec, Encoder,
    Gauge, Histogram, HistogramVec, Registry, TextEncoder,
};
use sysinfo::{Pid, ProcessRefreshKind, RefreshKind, System};
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

pub static REGISTRY: Lazy<Registry> = Lazy::new(Registry::new);

pub static METRICS: Lazy<RippleMetrics> = Lazy::new(|| RippleMetrics::new(&REGISTRY));

#[derive(Debug)]
pub struct RippleMetrics {
    pub command_executions_total: CounterVec,
    pub command_errors_total: CounterVec,
    pub interaction_ack_latency_seconds: Histogram,
    pub command_exec_latency_seconds: HistogramVec,
    pub active_guilds: Gauge,
    pub active_players: Gauge,
    pub total_queue_tracks: Gauge,
    pub gateway_latency_ms: Gauge,
    pub lavalink_node_latency_ms: Gauge,
    pub player_recoveries_total: CounterVec,
    pub database_query_latency_seconds: Histogram,
    pub redis_available: Gauge,
    pub cache_hits_total: CounterVec,
    pub cache_misses_total: CounterVec,
    pub ws_connections: Gauge,
    pub process_rss_bytes: Gauge,
    pub process_cpu_percent: Gauge,
}

impl RippleMetrics {
    fn new(registry: &Registry) -> Self {
        let ack_buckets = vec![0.005, 0.01, 0.025, 0.05, 0.1, 0.15, 0.25, 0.5, 1.0, 2.5];
        let exec_buckets = vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 3.0];

        Self {
            command_executions_total: register_counter_vec_with_registry!(
                "ripple_command_executions_total",
                "Total commands executed",
                &["source", "category"],
                registry
            )
            .expect("metric registration failed"),
            command_errors_total: register_counter_vec_with_registry!(
                "ripple_command_errors_total",
                "Total command errors by code",
                &["source", "code"],
                registry
            )
            .expect("metric registration failed"),
            interaction_ack_latency_seconds: register_histogram_with_registry!(
                "ripple_interaction_ack_latency_seconds",
                "Interaction acknowledgement latency in seconds",
                ack_buckets,
                registry
            )
            .expect("metric registration failed"),
            command_exec_latency_seconds: register_histogram_vec_with_registry!(
                "ripple_command_exec_latency_seconds",
                "Command execution duration in seconds",
                &["category"],
                exec_buckets.clone(),
                registry
            )
            .expect("metric registration failed"),
            active_guilds: register_gauge_with_registry!(
                "ripple_active_guilds",
                "Number of active guilds",
                registry
            )
            .expect("metric registration failed"),
            active_players: register_gauge_with_registry!(
                "ripple_active_players",
                "Number of active audio players",
                registry
            )
            .expect("metric registration failed"),
            total_queue_tracks: register_gauge_with_registry!(
                "ripple_total_queue_tracks",
                "Total tracks across active queues",
                registry
            )
            .expect("metric registration failed"),
            gateway_latency_ms: register_gauge_with_registry!(
                "ripple_gateway_latency_ms",
                "Discord gateway heartbeat latency in milliseconds",
                registry
            )
            .expect("metric registration failed"),
            lavalink_node_latency_ms: register_gauge_with_registry!(
                "ripple_lavalink_node_latency_ms",
                "Best Lavalink node latency in milliseconds",
                registry
            )
            .expect("metric registration failed"),
            player_recoveries_total: register_counter_vec_with_registry!(
                "ripple_player_recoveries_total",
                "Total player recovery attempts",
                &["outcome"],
                registry
            )
            .expect("metric registration failed"),
            database_query_latency_seconds: register_histogram_with_registry!(
                "ripple_database_query_latency_seconds",
                "PostgreSQL query latency in seconds",
                exec_buckets,
                registry
            )
            .expect("metric registration failed"),
            redis_available: register_gauge_with_registry!(
                "ripple_redis_available",
                "1 if Redis is healthy, 0 if degraded",
                registry
            )
            .expect("metric registration failed"),
            cache_hits_total: register_counter_vec_with_registry!(
                "ripple_cache_hits_total",
                "Cache hits by tier",
                &["tier"],
                registry
            )
            .expect("metric registration failed"),
            cache_misses_total: register_counter_vec_with_registry!(
                "ripple_cache_misses_total",
                "Cache misses by tier",
                &["tier"],
                registry
            )
            .expect("metric registration failed"),
            ws_connections: register_gauge_with_registry!(
                "ripple_ws_connections",
                "Active WebSocket client connections",
                registry
            )
            .expect("metric registration failed"),
            process_rss_bytes: register_gauge_with_registry!(
                "ripple_process_rss_bytes",
                "Resident set size in bytes",
                registry
            )
            .expect("metric registration failed"),
            process_cpu_percent: register_gauge_with_registry!(
                "ripple_process_cpu_percent",
                "Process CPU utilization percentage",
                registry
            )
            .expect("metric registration failed"),
        }
    }

    pub fn refresh_process_stats(&self) {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
        );
        let pid = Pid::from_u32(std::process::id());
        sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        if let Some(proc_info) = sys.process(pid) {
            self.process_rss_bytes.set(proc_info.memory() as f64);
            self.process_cpu_percent.set(proc_info.cpu_usage() as f64);
        }
    }
}

/// Initialize structured tracing. Uses JSON in production and compact colored output in dev.
pub fn init_tracing(rust_log: &str, json_format: bool) {
    let filter = EnvFilter::try_new(rust_log)
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new("info"));

    if json_format {
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(fmt::layer().json().with_target(true).with_thread_ids(false))
            .try_init();
    } else {
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(fmt::layer().compact().with_target(true))
            .try_init();
    }
}

/// Encode all registered Prometheus metrics in text exposition format.
pub fn render_prometheus_metrics() -> String {
    METRICS.refresh_process_stats();
    let encoder = TextEncoder::new();
    let families = REGISTRY.gather();
    let mut buf = Vec::new();
    if encoder.encode(&families, &mut buf).is_ok() {
        String::from_utf8(buf).unwrap_or_default()
    } else {
        String::new()
    }
}

/// Generate a correlation/request ID.
pub fn new_correlation_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
