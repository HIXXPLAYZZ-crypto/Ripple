/**
 * Shard statistics aggregation (deduplicating guilds across shards)
 * and bounded live-monitor session registry.
 */

export class ShardStatsRegistry {
  constructor(totalShards = 1, clusterTopology = 'Standalone') {
    this.totalShards = Math.max(1, totalShards);
    this.clusterTopology = clusterTopology;
    this.shards = new Map();
    this.guildShardMap = new Map();
  }

  updateShard({
    shardId,
    totalShards = this.totalShards,
    healthy = true,
    gatewayPingMs = null,
    guildIds = [],
    channelCount = 0,
    memberships = 0,
  }) {
    this.totalShards = Math.max(1, totalShards || this.totalShards);
    const sid = Number(shardId);
    // Remove previous guild ownership rows for this shard before recording updated list
    for (const [gid, ownerShard] of this.guildShardMap) {
      if (ownerShard === sid) this.guildShardMap.delete(gid);
    }
    const uniqueIds = new Set();
    for (const gid of guildIds) {
      const s = String(gid);
      uniqueIds.add(s);
      this.guildShardMap.set(s, sid);
    }
    this.shards.set(sid, {
      shard_id: sid,
      total_shards: this.totalShards,
      healthy: Boolean(healthy),
      gateway_ping_ms:
        typeof gatewayPingMs === 'number' && gatewayPingMs >= 0
          ? Math.round(gatewayPingMs)
          : null,
      guild_count: uniqueIds.size,
      channel_count: Math.max(0, Number(channelCount) || 0),
      memberships: Math.max(0, Number(memberships) || 0),
      updated_at: new Date().toISOString(),
    });
  }

  aggregate() {
    const shards = [...this.shards.values()].sort((a, b) => a.shard_id - b.shard_id);
    const healthyShards = shards.filter((s) => s.healthy);
    const totalGuilds = this.guildShardMap.size;
    let memberships = 0;
    let totalChannels = 0;
    let pingSum = 0;
    let pingCount = 0;

    for (const s of shards) {
      memberships += s.memberships;
      totalChannels += s.channel_count;
      if (s.gateway_ping_ms !== null) {
        pingSum += s.gateway_ping_ms;
        pingCount += 1;
      }
    }

    return {
      cluster_topology: this.clusterTopology,
      active_shards: healthyShards.length || shards.length || 0,
      total_shards: this.totalShards,
      total_guilds: totalGuilds,
      memberships,
      total_channels: totalChannels,
      avg_gateway_ping_ms: pingCount > 0 ? Math.round(pingSum / pingCount) : null,
      shards,
    };
  }
}

export class LiveMonitorRegistry {
  constructor(maxSessions = 25) {
    this.maxSessions = maxSessions;
    this.sessions = new Map(); // messageId -> { channelId, userId, timer, abort }
  }

  get activeCount() {
    return this.sessions.size;
  }

  has(messageId) {
    return this.sessions.has(String(messageId));
  }

  register(messageId, { channelId, userId, stopFn }) {
    const key = String(messageId);
    if (this.sessions.has(key)) return false;
    if (this.sessions.size >= this.maxSessions) {
      const oldestKey = this.sessions.keys().next().value;
      if (oldestKey !== undefined) this.stop(oldestKey);
    }
    this.sessions.set(key, {
      channelId: String(channelId),
      userId: String(userId),
      stopFn,
      startedAt: Date.now(),
    });
    return true;
  }

  stop(messageId) {
    const key = String(messageId);
    const entry = this.sessions.get(key);
    if (!entry) return false;
    this.sessions.delete(key);
    try { entry.stopFn?.(); } catch { /* ignore */ }
    return true;
  }

  stopAll() {
    for (const key of [...this.sessions.keys()]) {
      this.stop(key);
    }
  }
}
