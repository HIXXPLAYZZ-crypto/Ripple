/**
 * Tiered cache (bounded in-memory Map with TTL/LRU eviction + optional Redis)
 * and distributed IPC (Redis Streams + Pub/Sub with local EventEmitter fallback).
 */

import EventEmitter from 'node:events';
import crypto from 'node:crypto';
import Redis from 'ioredis';

export const GUILD_CONFIG_TTL_SECS = 60;
export const CACHE_INVALIDATION_CHANNEL = 'ripple:cache:invalidate';
export const IPC_COMMANDS_STREAM = 'ripple:ipc:commands';
export const IPC_EVENTS_CHANNEL = 'ripple:ipc:events';

export class BoundedCache {
  constructor(maxCapacity = 10_000, defaultTtlMs = 60_000) {
    this.maxCapacity = maxCapacity;
    this.defaultTtlMs = defaultTtlMs;
    this.store = new Map();
  }

  get(key) {
    const entry = this.store.get(key);
    if (!entry) return undefined;
    if (entry.expiresAt <= Date.now()) {
      this.store.delete(key);
      return undefined;
    }
    // Refresh LRU order
    this.store.delete(key);
    this.store.set(key, entry);
    return entry.value;
  }

  set(key, value, ttlMs = this.defaultTtlMs) {
    if (ttlMs <= 0) {
      this.store.delete(key);
      return;
    }
    if (this.store.has(key)) this.store.delete(key);
    while (this.store.size >= this.maxCapacity) {
      const oldestKey = this.store.keys().next().value;
      if (oldestKey === undefined) break;
      this.store.delete(oldestKey);
    }
    this.store.set(key, { value, expiresAt: Date.now() + ttlMs });
  }

  delete(key) {
    this.store.delete(key);
  }

  clear() {
    this.store.clear();
  }

  get size() {
    return this.store.size;
  }
}

class CircuitBreaker {
  constructor(threshold = 3, cooldownMs = 15_000) {
    this.failures = 0;
    this.threshold = threshold;
    this.cooldownMs = cooldownMs;
    this.openedAt = 0;
  }

  isOpen() {
    return this.openedAt > 0 && Date.now() - this.openedAt < this.cooldownMs;
  }

  recordSuccess() {
    this.failures = 0;
    this.openedAt = 0;
  }

  recordFailure() {
    this.failures += 1;
    if (this.failures >= this.threshold) {
      this.openedAt = Date.now();
    }
  }
}

const ACQUIRE_LEASE_LUA = `
local cur = redis.call('GET', KEYS[1])
if not cur or cur == ARGV[1] then
  redis.call('SET', KEYS[1], ARGV[1], 'EX', tonumber(ARGV[2]))
  if cur == ARGV[1] then
    return tonumber(redis.call('GET', KEYS[2]) or '1')
  else
    return redis.call('INCR', KEYS[2])
  end
end
return 0
`;

const RELEASE_LEASE_LUA = `
if redis.call('GET', KEYS[1]) == ARGV[1] then
  return redis.call('DEL', KEYS[1])
end
return 0
`;

export class RippleCache {
  constructor(redisCfg, instanceId, telemetry, logger) {
    this.redisCfg = redisCfg;
    this.instanceId = instanceId;
    this.prefix = redisCfg.keyPrefix || 'ripple';
    this.opTimeoutMs = Math.max(200, redisCfg.operationTimeoutMs || 1500);
    this.telemetry = telemetry;
    this.logger = logger;
    this.breaker = new CircuitBreaker(3, 15_000);
    this.redis = null;
    this.subscriber = null;
    this.redisHealthy = false;
    this.fencingSeq = 1;
    this.seq = 1;
    this.bus = new EventEmitter();
    this.bus.setMaxListeners(100);

    // Bounded local caches
    this.guildConfigs = new BoundedCache(10_000, GUILD_CONFIG_TTL_SECS * 1000);
    this.playerSnapshots = new BoundedCache(5_000, 120_000);
    this.panelRefs = new BoundedCache(10_000, 3_600_000);
    this.cooldowns = new BoundedCache(50_000, 300_000);
    this.idempotency = new BoundedCache(50_000, 600_000);
    this.sessions = new BoundedCache(20_000, 900_000);
    this.localOwnership = new BoundedCache(10_000, 45_000);
    this.entitlements = new BoundedCache(20_000, 60_000);
    this.botOwners = new BoundedCache(5_000, 60_000);
    this.featureOverrides = new BoundedCache(20_000, 60_000);
  }

  key(ns, id) {
    return `${this.prefix}:${ns}:${id}`;
  }

  isRedisHealthy() {
    return this.redisHealthy && !this.breaker.isOpen();
  }

  async connect() {
    const url = this.redisCfg.url?.expose();
    if (!url) {
      this.redisHealthy = false;
      if (this.telemetry) this.telemetry.redisAvailable = 0;
      this.logger?.warn('REDIS_URL not configured; running in local-only degraded cache mode');
      return false;
    }

    try {
      const client = new Redis(url, {
        connectTimeout: this.redisCfg.connectTimeoutMs || 2000,
        commandTimeout: this.opTimeoutMs,
        maxRetriesPerRequest: 1,
        lazyConnect: true,
        retryStrategy: (times) => {
          if (times > (this.redisCfg.maxRetries ?? 3)) return null;
          return Math.min(150 * 2 ** times, 2000);
        },
      });
      client.on('error', (err) => {
        this.breaker.recordFailure();
        if (this.breaker.isOpen()) {
          this.redisHealthy = false;
          if (this.telemetry) this.telemetry.redisAvailable = 0;
        }
        this.logger?.debug({ err: err.message }, 'Redis client error');
      });
      client.on('ready', () => {
        this.breaker.recordSuccess();
        this.redisHealthy = true;
        if (this.telemetry) this.telemetry.redisAvailable = 1;
      });

      await client.connect();
      this.redis = client;
      this.redisHealthy = true;
      this.breaker.recordSuccess();
      if (this.telemetry) this.telemetry.redisAvailable = 1;
      this.logger?.info('Connected to Redis distributed cache');

      // Subscribe to cross-instance cache invalidation & IPC event channels
      const sub = client.duplicate();
      sub.on('error', () => {});
      await sub.connect();
      await sub.subscribe(CACHE_INVALIDATION_CHANNEL, IPC_EVENTS_CHANNEL);
      sub.on('message', (channel, raw) => {
        try {
          const parsed = JSON.parse(raw);
          if (channel === CACHE_INVALIDATION_CHANNEL) {
            this.applyRemoteInvalidation(parsed);
          } else if (channel === IPC_EVENTS_CHANNEL) {
            this.bus.emit('ws_event', parsed);
          }
        } catch {
          // ignore malformed pub/sub message
        }
      });
      this.subscriber = sub;
      return true;
    } catch (err) {
      this.redisHealthy = false;
      this.breaker.recordFailure();
      if (this.telemetry) this.telemetry.redisAvailable = 0;
      this.logger?.warn({ err: err.message }, 'Redis unavailable; degraded to bounded local memory cache');
      return false;
    }
  }

  async probeRecovery() {
    if (!this.redisCfg.url?.expose() || this.isRedisHealthy() || this.breaker.isOpen()) return;
    if (!this.redis) {
      await this.connect();
      return;
    }
    try {
      const start = Date.now();
      const pong = await this.redis.ping();
      if (pong === 'PONG') {
        this.breaker.recordSuccess();
        this.redisHealthy = true;
        if (this.telemetry) {
          this.telemetry.redisAvailable = 1;
          this.telemetry.recordRedisLatencyMs(Date.now() - start);
        }
      }
    } catch {
      this.breaker.recordFailure();
      this.redisHealthy = false;
      if (this.telemetry) this.telemetry.redisAvailable = 0;
    }
  }

  async #execRedis(opName, fn) {
    if (!this.redis || this.breaker.isOpen()) return null;
    try {
      const start = Date.now();
      const res = await fn(this.redis);
      this.breaker.recordSuccess();
      this.redisHealthy = true;
      if (this.telemetry) {
        this.telemetry.redisAvailable = 1;
        this.telemetry.recordRedisLatencyMs(Date.now() - start);
      }
      return res;
    } catch (err) {
      this.breaker.recordFailure();
      if (this.breaker.isOpen()) {
        this.redisHealthy = false;
        if (this.telemetry) this.telemetry.redisAvailable = 0;
        this.logger?.warn({ opName }, 'Redis circuit breaker opened; operating in degraded mode');
      }
      return null;
    }
  }

  async #publishInvalidation(keyType, id) {
    await this.#execRedis('publish_inv', (r) =>
      r.publish(
        CACHE_INVALIDATION_CHANNEL,
        JSON.stringify({ keyType, id: String(id), originInstance: this.instanceId }),
      ),
    );
  }

  applyRemoteInvalidation(msg) {
    if (!msg || msg.originInstance === this.instanceId) return;
    if (msg.keyType === 'guild_cfg') this.guildConfigs.delete(String(msg.id));
    else if (msg.keyType === 'panel') this.panelRefs.delete(String(msg.id));
    else if (msg.keyType === 'entitlement') this.entitlements.delete(String(msg.id));
    else if (msg.keyType === 'bot_owner') this.botOwners.delete(String(msg.id));
    else if (msg.keyType === 'feature_override') this.featureOverrides.delete(String(msg.id));
  }

  // --- Guild Config (60s TTL) ---
  async getGuildConfig(guildId) {
    const id = String(guildId);
    const local = this.guildConfigs.get(id);
    if (local !== undefined) {
      if (this.telemetry) this.telemetry.cacheHitsLocal += 1;
      return local;
    }
    if (this.telemetry) this.telemetry.cacheMissesLocal += 1;
    const raw = await this.#execRedis('get_guild_cfg', (r) => r.get(this.key('guild_cfg', id)));
    if (raw) {
      try {
        const parsed = JSON.parse(raw);
        this.guildConfigs.set(id, parsed, GUILD_CONFIG_TTL_SECS * 1000);
        if (this.telemetry) this.telemetry.cacheHitsRedis += 1;
        return parsed;
      } catch {
        // ignore corrupt entry
      }
    }
    if (this.telemetry) this.telemetry.cacheMissesRedis += 1;
    return null;
  }

  async setGuildConfig(guildId, cfg) {
    const id = String(guildId);
    this.guildConfigs.set(id, cfg, GUILD_CONFIG_TTL_SECS * 1000);
    await this.#execRedis('set_guild_cfg', (r) =>
      r.set(this.key('guild_cfg', id), JSON.stringify(cfg), 'EX', GUILD_CONFIG_TTL_SECS),
    );
  }

  async invalidateGuildConfig(guildId) {
    const id = String(guildId);
    this.guildConfigs.delete(id);
    await this.#execRedis('del_guild_cfg', (r) => r.del(this.key('guild_cfg', id)));
    await this.#publishInvalidation('guild_cfg', id);
  }

  // --- Player Snapshots ---
  async setPlayerSnapshot(guildId, snap) {
    const id = String(guildId);
    this.playerSnapshots.set(id, snap, 120_000);
    await this.#execRedis('set_player', (r) =>
      r.set(this.key('player', id), JSON.stringify(snap), 'EX', 120),
    );
  }

  async getPlayerSnapshot(guildId) {
    const id = String(guildId);
    const local = this.playerSnapshots.get(id);
    if (local !== undefined) return local;
    const raw = await this.#execRedis('get_player', (r) => r.get(this.key('player', id)));
    if (raw) {
      try {
        const parsed = JSON.parse(raw);
        this.playerSnapshots.set(id, parsed, 120_000);
        return parsed;
      } catch {
        return null;
      }
    }
    return null;
  }

  // --- Panel References ---
  async setPanelRef(guildId, pref) {
    const id = String(guildId);
    this.panelRefs.set(id, pref, 3_600_000);
    await this.#execRedis('set_panel', (r) =>
      r.set(this.key('panel', id), JSON.stringify(pref), 'EX', 3600),
    );
  }

  async getPanelRef(guildId) {
    const id = String(guildId);
    const local = this.panelRefs.get(id);
    if (local !== undefined) return local;
    const raw = await this.#execRedis('get_panel', (r) => r.get(this.key('panel', id)));
    if (raw) {
      try {
        const parsed = JSON.parse(raw);
        this.panelRefs.set(id, parsed, 3_600_000);
        return parsed;
      } catch {
        return null;
      }
    }
    return null;
  }

  async invalidatePanelRef(guildId) {
    const id = String(guildId);
    this.panelRefs.delete(id);
    await this.#execRedis('del_panel', (r) => r.del(this.key('panel', id)));
    await this.#publishInvalidation('panel', id);
  }

  // --- Cooldowns ---
  async checkAndSetCooldown(scopeKey, cooldownSecs) {
    if (!cooldownSecs || cooldownSecs <= 0) return null;
    const now = Date.now();
    const expiresAt = now + cooldownSecs * 1000;
    const existing = this.cooldowns.get(scopeKey);
    if (existing !== undefined && existing > now) {
      return Math.max(1, Math.ceil((existing - now) / 1000));
    }

    const rRes = await this.#execRedis('cooldown', async (r) => {
      const k = this.key('cd', scopeKey);
      const set = await r.set(k, String(expiresAt), 'EX', cooldownSecs, 'NX');
      if (set === 'OK') return { ok: true };
      const ttl = await r.ttl(k);
      return { ok: false, ttl: Math.max(1, ttl || cooldownSecs) };
    });

    if (rRes) {
      if (rRes.ok) {
        this.cooldowns.set(scopeKey, expiresAt, cooldownSecs * 1000);
        return null;
      }
      return rRes.ttl;
    }

    this.cooldowns.set(scopeKey, expiresAt, cooldownSecs * 1000);
    return null;
  }

  // --- Idempotency Keys ---
  async claimIdempotencyKey(key, ttlSecs = 120) {
    if (this.idempotency.get(key) !== undefined) return false;
    const rRes = await this.#execRedis('idem', (r) =>
      r.set(this.key('idem', key), '1', 'EX', ttlSecs, 'NX'),
    );
    if (rRes !== null) {
      this.idempotency.set(key, true, ttlSecs * 1000);
      return rRes === 'OK';
    }
    this.idempotency.set(key, true, ttlSecs * 1000);
    return true;
  }

  // --- Session State (OAuth PKCE, ephemeral state) ---
  async setSessionState(key, value, ttlSecs = 300) {
    this.sessions.set(key, value, ttlSecs * 1000);
    await this.#execRedis('set_sess', (r) => r.set(this.key('sess', key), value, 'EX', ttlSecs));
  }

  async getSessionState(key) {
    const local = this.sessions.get(key);
    if (local !== undefined) return local;
    const val = await this.#execRedis('get_sess', (r) => r.get(this.key('sess', key)));
    if (val !== null) this.sessions.set(key, val, 300_000);
    return val;
  }

  async deleteSessionState(key) {
    this.sessions.delete(key);
    await this.#execRedis('del_sess', (r) => r.del(this.key('sess', key)));
  }

  // --- Distributed Guild Ownership Lease with Fencing ---
  async tryAcquireGuildLease(guildId, leaseSecs = 45) {
    const id = String(guildId);
    const token = await this.#execRedis('acquire_lease', (r) =>
      r.eval(
        ACQUIRE_LEASE_LUA,
        2,
        this.key('owner', id),
        this.key('owner_fence', id),
        this.instanceId,
        String(leaseSecs),
      ),
    );
    if (token !== null) {
      const n = Number(token);
      if (n > 0) {
        this.localOwnership.set(id, { owner: this.instanceId, token: n }, leaseSecs * 1000);
        return n;
      }
      return null;
    }

    // Degraded local fallback
    const local = this.localOwnership.get(id);
    if (local) {
      return local.owner === this.instanceId ? local.token : null;
    }
    const nextToken = this.fencingSeq++;
    this.localOwnership.set(id, { owner: this.instanceId, token: nextToken }, leaseSecs * 1000);
    return nextToken;
  }

  async releaseGuildLease(guildId) {
    const id = String(guildId);
    const local = this.localOwnership.get(id);
    if (local && local.owner === this.instanceId) {
      this.localOwnership.delete(id);
    }
    await this.#execRedis('release_lease', (r) =>
      r.eval(RELEASE_LEASE_LUA, 1, this.key('owner', id), this.instanceId),
    );
  }

  // --- Premium Entitlements, Bot Owners, Overrides (TTL bounded by expiresAt) ---
  async getEntitlement(guildId) {
    const id = String(guildId);
    const now = Date.now();
    const local = this.entitlements.get(id);
    if (local !== undefined) {
      if (local.expires_at && new Date(local.expires_at).getTime() <= now) {
        this.entitlements.delete(id);
        return null;
      }
      if (this.telemetry) this.telemetry.cacheHitsLocal += 1;
      return local;
    }
    const raw = await this.#execRedis('get_ent', (r) => r.get(this.key('ent', id)));
    if (raw) {
      try {
        const ent = JSON.parse(raw);
        if (ent.expires_at && new Date(ent.expires_at).getTime() <= now) {
          await this.#execRedis('del_ent', (r) => r.del(this.key('ent', id)));
          return null;
        }
        const ttlMs = ent.expires_at
          ? Math.min(60_000, Math.max(1000, new Date(ent.expires_at).getTime() - now))
          : 60_000;
        this.entitlements.set(id, ent, ttlMs);
        if (this.telemetry) this.telemetry.cacheHitsRedis += 1;
        return ent;
      } catch {
        return null;
      }
    }
    return null;
  }

  async setEntitlement(guildId, ent) {
    const id = String(guildId);
    let ttlSecs = 60;
    if (ent.expires_at) {
      const remSecs = Math.floor((new Date(ent.expires_at).getTime() - Date.now()) / 1000);
      if (remSecs <= 0) {
        await this.invalidateEntitlement(id);
        return;
      }
      ttlSecs = Math.min(60, Math.max(1, remSecs));
    }
    this.entitlements.set(id, ent, ttlSecs * 1000);
    await this.#execRedis('set_ent', (r) =>
      r.set(this.key('ent', id), JSON.stringify(ent), 'EX', ttlSecs),
    );
  }

  async invalidateEntitlement(guildId) {
    const id = String(guildId);
    this.entitlements.delete(id);
    await this.#execRedis('del_ent', (r) => r.del(this.key('ent', id)));
    await this.#publishInvalidation('entitlement', id);
  }

  async getBotOwnerStatus(userId) {
    const id = String(userId);
    const local = this.botOwners.get(id);
    if (local !== undefined) return local;
    const raw = await this.#execRedis('get_owner', (r) => r.get(this.key('owner_auth', id)));
    if (raw !== null) {
      const val = raw === '1';
      this.botOwners.set(id, val, 60_000);
      return val;
    }
    return null;
  }

  async setBotOwnerStatus(userId, isOwner) {
    const id = String(userId);
    this.botOwners.set(id, Boolean(isOwner), 60_000);
    await this.#execRedis('set_owner', (r) =>
      r.set(this.key('owner_auth', id), isOwner ? '1' : '0', 'EX', 60),
    );
  }

  async invalidateBotOwner(userId) {
    const id = String(userId);
    this.botOwners.delete(id);
    await this.#execRedis('del_owner', (r) => r.del(this.key('owner_auth', id)));
    await this.#publishInvalidation('bot_owner', id);
  }

  async getFeatureOverride(guildId, featureId) {
    const key = `${guildId}:${featureId}`;
    const val = this.featureOverrides.get(key);
    if (val === undefined) return undefined;
    if (val && val.expires_at && new Date(val.expires_at).getTime() <= Date.now()) {
      this.featureOverrides.delete(key);
      return undefined;
    }
    return val;
  }

  async setFeatureOverride(guildId, featureId, ov) {
    this.featureOverrides.set(`${guildId}:${featureId}`, ov ?? null, 60_000);
  }

  async invalidateFeatureOverride(guildId, featureId) {
    const key = `${guildId}:${featureId}`;
    this.featureOverrides.delete(key);
    await this.#publishInvalidation('feature_override', key);
  }

  // --- Distributed IPC (Events & Commands) ---
  nextSeq() {
    return this.seq++;
  }

  async publishEvent(guildId, payload) {
    const env = {
      event_id: crypto.randomUUID(),
      seq: this.nextSeq(),
      guild_id: guildId ? String(guildId) : null,
      timestamp: new Date().toISOString(),
      payload,
    };
    this.bus.emit('ws_event', env);
    await this.#execRedis('pub_evt', (r) => r.publish(IPC_EVENTS_CHANNEL, JSON.stringify(env)));
    return env;
  }

  onEvent(handler) {
    this.bus.on('ws_event', handler);
    return () => this.bus.off('ws_event', handler);
  }

  async dispatchCommand(cmd) {
    this.bus.emit('ipc_command', cmd);
    await this.#execRedis('xadd_cmd', (r) =>
      r.xadd(IPC_COMMANDS_STREAM, 'MAXLEN', '~', '10000', '*', 'payload', JSON.stringify(cmd)),
    );
  }

  onCommand(handler) {
    this.bus.on('ipc_command', handler);
    return () => this.bus.off('ipc_command', handler);
  }

  async close() {
    this.bus.removeAllListeners();
    try { await this.subscriber?.quit(); } catch { /* ignore */ }
    try { await this.redis?.quit(); } catch { /* ignore */ }
    this.redis = null;
    this.subscriber = null;
    this.redisHealthy = false;
  }
}
