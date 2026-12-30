//! Authoritative shard/guild aggregation registry (deduplicates guilds across shards),
//! bot identity tracking, and bounded live-monitor session coordinator.

use chrono::Utc;
use dashmap::DashMap;
use parking_lot::RwLock;
use ripple_types::{ClusterTopology, ShardMetric};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug)]
struct GuildStatEntry {
    shard_id: u32,
    member_count: u64,
    channel_count: u64,
}

/// Aggregates real Discord state across standalone, single-process sharded,
/// and multi-process / distributed cluster topologies without double-counting guilds.
#[derive(Clone, Debug)]
pub struct ShardStatsRegistry {
    guilds: Arc<DashMap<u64, GuildStatEntry>>,
    shards: Arc<DashMap<u32, ShardMetric>>,
    bot_id: Arc<AtomicU64>,
    bot_name: Arc<RwLock<String>>,
    bot_avatar_url: Arc<RwLock<Option<String>>>,
    topology: Arc<RwLock<ClusterTopology>>,
}

impl Default for ShardStatsRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ShardStatsRegistry {
    pub fn new() -> Self {
        Self {
            guilds: Arc::new(DashMap::new()),
            shards: Arc::new(DashMap::new()),
            bot_id: Arc::new(AtomicU64::new(0)),
            bot_name: Arc::new(RwLock::new("Ripple".to_owned())),
            bot_avatar_url: Arc::new(RwLock::new(None)),
            topology: Arc::new(RwLock::new(ClusterTopology::Standalone)),
        }
    }

    pub fn set_bot_identity(&self, id: u64, name: String, avatar_url: Option<String>) {
        self.bot_id.store(id, Ordering::Relaxed);
        *self.bot_name.write() = name;
        *self.bot_avatar_url.write() = avatar_url;
    }

    pub fn bot_identity(&self) -> (Option<u64>, String, Option<String>) {
        let id = self.bot_id.load(Ordering::Relaxed);
        (
            (id > 0).then_some(id),
            self.bot_name.read().clone(),
            self.bot_avatar_url.read().clone(),
        )
    }

    pub fn set_topology(&self, topology: ClusterTopology) {
        *self.topology.write() = topology;
    }

    pub fn topology(&self) -> ClusterTopology {
        self.topology.read().clone()
    }

    /// Upsert a guild's cached stats keyed by globally unique `guild_id` so shards never double-count.
    pub fn upsert_guild(
        &self,
        guild_id: u64,
        shard_id: u32,
        member_count: u64,
        channel_count: u64,
    ) {
        self.guilds.insert(
            guild_id,
            GuildStatEntry {
                shard_id,
                member_count,
                channel_count,
            },
        );
    }

    pub fn remove_guild(&self, guild_id: u64) {
        self.guilds.remove(&guild_id);
    }

    pub fn record_shard_health(
        &self,
        shard_id: u32,
        total_shards: u32,
        healthy: bool,
        gateway_ping_ms: Option<u64>,
    ) {
        let mut guild_count = 0u64;
        let mut channel_count = 0u64;
        let mut memberships = 0u64;
        for entry in self.guilds.iter() {
            if entry.value().shard_id == shard_id {
                guild_count += 1;
                channel_count += entry.value().channel_count;
                memberships += entry.value().member_count;
            }
        }
        self.shards.insert(
            shard_id,
            ShardMetric {
                shard_id,
                total_shards: total_shards.max(1),
                healthy,
                gateway_ping_ms,
                guild_count,
                channel_count,
                memberships,
                updated_at: Utc::now(),
            },
        );
        if total_shards > 1 && *self.topology.read() == ClusterTopology::Standalone {
            *self.topology.write() = ClusterTopology::Sharded;
        }
    }

    /// Returns `(total_guilds, memberships, total_channels, active_shards, total_shards, avg_gateway_ping, shard_list)`.
    pub fn aggregate(&self) -> (u64, u64, u64, u32, u32, Option<u64>, Vec<ShardMetric>) {
        // Deduplicated guild totals directly from the guild map (never double-counted).
        let mut total_guilds = 0u64;
        let mut memberships = 0u64;
        let mut total_channels = 0u64;
        let mut per_shard: HashMap<u32, (u64, u64, u64)> = HashMap::new();

        for g in self.guilds.iter() {
            total_guilds += 1;
            memberships = memberships.saturating_add(g.value().member_count);
            total_channels = total_channels.saturating_add(g.value().channel_count);
            let slot = per_shard.entry(g.value().shard_id).or_insert((0, 0, 0));
            slot.0 += 1;
            slot.1 += g.value().channel_count;
            slot.2 += g.value().member_count;
        }

        let mut shard_list: Vec<ShardMetric> = self
            .shards
            .iter()
            .map(|e| {
                let mut m = e.value().clone();
                if let Some((gc, cc, mem)) = per_shard.get(&m.shard_id) {
                    m.guild_count = *gc;
                    m.channel_count = *cc;
                    m.memberships = *mem;
                }
                m
            })
            .collect();
        shard_list.sort_by_key(|s| s.shard_id);

        let active_shards = shard_list.iter().filter(|s| s.healthy).count() as u32;
        let total_shards = shard_list
            .iter()
            .map(|s| s.total_shards)
            .max()
            .unwrap_or(1)
            .max(active_shards.max(1));

        let pings: Vec<u64> = shard_list
            .iter()
            .filter(|s| s.healthy)
            .filter_map(|s| s.gateway_ping_ms)
            .collect();
        let avg_ping = if pings.is_empty() {
            None
        } else {
            Some(pings.iter().sum::<u64>() / pings.len() as u64)
        };

        (
            total_guilds,
            memberships,
            total_channels,
            active_shards.max(if shard_list.is_empty() { 1 } else { 0 }),
            total_shards,
            avg_ping,
            shard_list,
        )
    }
}

/// Prevents duplicate live statistics monitor sessions and guarantees clean cancellation.
#[derive(Clone, Debug, Default)]
pub struct LiveMonitorRegistry {
    sessions: Arc<DashMap<u64, Arc<AtomicBool>>>,
}

impl LiveMonitorRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Attempts to start a live monitor keyed by `message_id`.
    /// Returns `Some(stop_flag)` if newly registered, `None` if already active.
    pub fn try_start(&self, message_id: u64) -> Option<Arc<AtomicBool>> {
        if self.sessions.contains_key(&message_id) {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        self.sessions.insert(message_id, flag.clone());
        Some(flag)
    }

    /// Signals an active live monitor session to stop cleanly.
    pub fn stop(&self, message_id: u64) -> bool {
        if let Some((_, flag)) = self.sessions.remove(&message_id) {
            flag.store(true, Ordering::Relaxed);
            return true;
        }
        false
    }

    pub fn remove(&self, message_id: u64) {
        self.sessions.remove(&message_id);
    }

    pub fn is_active(&self, message_id: u64) -> bool {
        self.sessions.contains_key(&message_id)
    }

    pub fn active_count(&self) -> usize {
        self.sessions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shard_aggregation_never_double_counts_guilds() {
        let reg = ShardStatsRegistry::new();
        reg.upsert_guild(100, 0, 500, 20);
        // Same guild arriving again on shard 1 updates in place instead of double counting
        reg.upsert_guild(100, 1, 520, 22);
        reg.upsert_guild(200, 1, 100, 5);
        reg.record_shard_health(0, 2, true, Some(18));
        reg.record_shard_health(1, 2, true, Some(22));

        let (guilds, memberships, channels, active, total, avg_ping, shards) = reg.aggregate();
        assert_eq!(guilds, 2);
        assert_eq!(memberships, 620);
        assert_eq!(channels, 27);
        assert_eq!(active, 2);
        assert_eq!(total, 2);
        assert_eq!(avg_ping, Some(20));
        assert_eq!(shards.len(), 2);
        assert_eq!(shards[0].guild_count, 0);
        assert_eq!(shards[1].guild_count, 2);
    }

    #[test]
    fn live_monitor_prevents_duplicates_and_stops_cleanly() {
        let reg = LiveMonitorRegistry::new();
        let flag = reg.try_start(999).expect("first start should succeed");
        assert!(reg.try_start(999).is_none());
        assert!(reg.is_active(999));
        assert!(reg.stop(999));
        assert!(flag.load(Ordering::Relaxed));
        assert!(!reg.is_active(999));
        assert!(reg.try_start(999).is_some());
    }
}
