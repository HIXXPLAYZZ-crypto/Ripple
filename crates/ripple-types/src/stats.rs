//! Strongly typed bot statistics, shard aggregation, command breakdown,
//! and interactive statistics control IDs.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Stable, versioned button IDs for interactive bot statistics panels.
pub const BOTSTATS_REFRESH_BTN_ID: &str = "ripple:v1:stats:refresh";
pub const BOTSTATS_DETAILS_BTN_ID: &str = "ripple:v1:stats:details";
pub const BOTSTATS_SHARDS_BTN_ID: &str = "ripple:v1:stats:shards";
pub const BOTSTATS_LIVE_BTN_ID: &str = "ripple:v1:stats:live";
pub const BOTSTATS_STOP_BTN_ID: &str = "ripple:v1:stats:stop";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClusterTopology {
    Standalone,
    Sharded,
    Distributed,
}

impl ClusterTopology {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Standalone => "Standalone",
            Self::Sharded => "Sharded",
            Self::Distributed => "Distributed",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ShardMetric {
    pub shard_id: u32,
    pub total_shards: u32,
    pub healthy: bool,
    pub gateway_ping_ms: Option<u64>,
    pub guild_count: u64,
    pub channel_count: u64,
    /// Summed guild member counts (memberships, NOT unique users).
    pub memberships: u64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, ToSchema)]
pub struct CommandBreakdown {
    pub top_level: usize,
    pub subcommands: usize,
    pub aliases: usize,
}

impl CommandBreakdown {
    pub fn total_invocable(&self) -> usize {
        self.top_level + self.subcommands + self.aliases
    }
}

/// Only explicitly designated public team identities may appear here.
#[derive(Clone, Debug, Default, Serialize, Deserialize, ToSchema)]
pub struct TeamPublicInfo {
    pub root_owner_id: Option<u64>,
    pub public_owner_ids: Vec<u64>,
    pub developer_ids: Vec<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct BotSystemSnapshot {
    pub uptime_secs: u64,
    pub cpu_usage_percent: Option<f32>,
    pub process_rss_bytes: Option<u64>,
    pub peak_rss_bytes: Option<u64>,
    /// Container cgroup memory limit if running in Docker/Kubernetes.
    pub container_memory_limit_bytes: Option<u64>,
    pub host_memory_total_bytes: Option<u64>,
    pub host_memory_used_bytes: Option<u64>,
    pub cpu_logical_cores: usize,
    pub process_thread_count: Option<u64>,
    pub in_container: bool,
    pub sampled_at: DateTime<Utc>,
}

impl BotSystemSnapshot {
    /// Returns the effective memory denominator for the bot process:
    /// container cgroup limit when inside a container, otherwise host total RAM.
    pub fn effective_memory_limit_bytes(&self) -> Option<u64> {
        self.container_memory_limit_bytes
            .or(self.host_memory_total_bytes)
            .filter(|v| *v > 0)
    }

    pub fn memory_utilization_percent(&self) -> Option<f64> {
        let rss = self.process_rss_bytes?;
        let limit = self.effective_memory_limit_bytes()?;
        Some((rss as f64 / limit as f64) * 100.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct BotStatsReport {
    pub bot_id: Option<u64>,
    pub bot_name: String,
    pub bot_avatar_url: Option<String>,
    pub version: String,
    pub cluster_topology: ClusterTopology,
    pub current_shard_id: u32,
    pub active_shards: u32,
    pub total_shards: u32,
    pub total_guilds: u64,
    pub memberships: u64,
    pub total_channels: u64,
    pub active_players: usize,
    pub active_workloads: usize,
    pub commands: CommandBreakdown,
    pub gateway_ping_ms: Option<u64>,
    pub rest_latency_ms: Option<u64>,
    pub response_time_ms: Option<u64>,
    pub database_status: String,
    pub cache_status: String,
    pub cache_hit_rate_percent: Option<f64>,
    pub lavalink_healthy: usize,
    pub lavalink_total: usize,
    pub system: BotSystemSnapshot,
    pub history_cpu_samples: Vec<f32>,
    pub history_rss_mb_samples: Vec<f64>,
    pub shards: Vec<ShardMetric>,
    pub team: TeamPublicInfo,
    pub sampled_at: DateTime<Utc>,
}

/// Format seconds cleanly as `2d 14h 32m 16s`, `14h 32m 16s`, `32m 16s`, or `16s`.
pub fn format_uptime_human(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let s = secs % 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m {s}s")
    } else if hours > 0 {
        format!("{hours}h {mins}m {s}s")
    } else if mins > 0 {
        format!("{mins}m {s}s")
    } else {
        format!("{s}s")
    }
}

pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_mib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}
