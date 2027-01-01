/**
 * Shared RippleCore application orchestrator uniting config, PostgreSQL, Redis/Moka cache,
 * telemetry, Lavalink v4 node pool, per-guild player actors, Spotify metadata,
 * authorized lyrics, premium entitlements, shard stats, live monitors, and panel coordination.
 */

import crypto from 'node:crypto';
import { RippleCache } from '../cache/index.js';
import { Database } from '../database/index.js';
import { commandBreakdown } from '../commands/registry.js';
import { LiveMonitorRegistry, ShardStatsRegistry } from '../monitoring/shards.js';
import { TelemetrySampler } from '../monitoring/telemetry.js';
import { PanelCoordinator } from '../music/dashboard/index.js';
import { buildLavalinkFiltersPayload } from '../music/filters/index.js';
import { PlayerManager } from '../music/player/index.js';
import { LavalinkNodePool } from '../music/sources/nodes.js';
import { AuthorizedLyricsClient, SpotifyMetadataClient } from '../music/sources/providers.js';
import { EntitlementService } from '../premium/service.js';
import { freeDefaultEntitlement } from '../premium/registry.js';
import { RippleError } from '../utils/errors.js';

export class RippleCore {
  constructor({ config, db, cache, telemetry, logger }) {
    this.config = config;
    this.db = db;
    this.cache = cache;
    this.telemetry = telemetry;
    this.logger = logger;
    this.instanceId = `ripple-${crypto.randomUUID().slice(0, 8)}`;
    this.maintenance = false;
    this.botId = config.discord.clientId || null;
    this.botAvatarUrl = null;
    this.botName = 'Ripple';

    this.nodes = new LavalinkNodePool(config.lavalinkNodes, config.discord.clientId, telemetry, logger);
    this.players = new PlayerManager();
    this.spotify = new SpotifyMetadataClient(config.spotify);
    this.lyrics = new AuthorizedLyricsClient(config.lyrics);
    this.entitlements = new EntitlementService(config, db, cache, logger);
    this.shardStats = new ShardStatsRegistry(
      Math.max(1, config.discord.shardCount || 1),
      config.discord.shardCount > 1 ? 'Sharded' : 'Standalone',
    );
    this.liveMonitors = new LiveMonitorRegistry(25);
    this.panelCoord = new PanelCoordinator();
    this.timers = [];
    this.voiceSender = null; // Set by Discord client to send OP 4 voice state updates
    this.panelHooks = null; // Set by panelSync to trigger edits/repositions
    this.ipcUnsub = null;
  }

  static async create(config, logger, { skipDb = false, skipRedis = false } = {}) {
    const telemetry = new TelemetrySampler();
    telemetry.startBackgroundLoop(5000);

    let db = null;
    if (!skipDb) {
      db = await Database.connect(config.database, telemetry, logger);
      await db.runMigrations();
    }

    const instanceId = `ripple-${crypto.randomUUID().slice(0, 8)}`;
    const cache = new RippleCache(config.redis, instanceId, telemetry, logger);
    if (!skipRedis) {
      await cache.connect();
    }

    const core = new RippleCore({ config, db, cache, telemetry, logger });
    core.instanceId = instanceId;
    cache.instanceId = instanceId;

    if (db) {
      core.maintenance = await db.getMaintenanceMode().catch(() => false);
    }

    // Wire Lavalink v4 node events to player actors
    core.nodes.on('playerUpdate', (msg) => {
      const gid = msg.guildId;
      const pos = msg.state?.position;
      if (gid && typeof pos === 'number') {
        core.players.send(gid, { type: 'updatePosition', positionMs: pos }).catch(() => {});
      }
    });

    core.nodes.on('trackEvent', (msg) => {
      core.handleLavalinkTrackEvent(msg).catch((err) => {
        logger?.warn({ err: err.message }, 'Failed to handle Lavalink track event');
      });
    });

    // Wire Redis/local IPC commands (e.g. from REST API or Dashboard)
    core.ipcUnsub = cache.onCommand((cmd) => {
      if (cmd?.guild_id && cmd?.action) {
        core.executePlaybackAction(cmd.guild_id, cmd.action, cmd.actor_id || '0').catch((err) => {
          logger?.debug({ err: err.message, guildId: cmd.guild_id }, 'IPC playback action failed');
        });
      }
    });

    // Periodic recovery probe & idle cleanup
    const recoveryTimer = setInterval(() => {
      cache.probeRecovery().catch(() => {});
      core.players.cleanupIdle();
      telemetry.activePlayers = core.players.activeCount();
      telemetry.totalQueueTracks = core.players.totalQueuedTracks();
      telemetry.activeGuilds = core.shardStats.aggregate().total_guilds;
    }, 15_000);
    recoveryTimer.unref?.();
    core.timers.push(recoveryTimer);

    return core;
  }

  isMaintenance() {
    return this.maintenance;
  }

  async setMaintenance(enabled, reason, actorId) {
    this.maintenance = Boolean(enabled);
    if (this.db) await this.db.setMaintenanceMode(this.maintenance, reason, actorId);
    await this.cache.publishEvent(null, {
      type: 'SERVICE_STATUS',
      maintenance: this.maintenance,
      redis_healthy: this.cache.isRedisHealthy(),
      db_healthy: this.db ? await this.db.healthCheck() : false,
    });
  }

  async getGuildConfig(guildId) {
    const gid = String(guildId);
    const cached = await this.cache.getGuildConfig(gid);
    if (cached) return cached;
    if (!this.db) {
      return {
        guild_id: gid,
        prefix: null,
        no_prefix_enabled: false,
        default_volume: 80,
        autoplay_enabled: false,
        stay_247: false,
        dj_mode: false,
        vote_skip_enabled: true,
        vote_skip_ratio: 0.5,
        music_channel_id: null,
        allowed_channel_ids: [],
        dj_role_ids: [],
        max_queue_size: 500,
        updated_at: new Date().toISOString(),
      };
    }
    const dto = await this.db.getGuildConfigDto(gid);
    await this.cache.setGuildConfig(gid, dto);
    return dto;
  }

  async updateGuildConfigCache(guildId, dto) {
    await this.cache.setGuildConfig(guildId, dto);
    await this.cache.invalidateGuildConfig(guildId);
    await this.cache.setGuildConfig(guildId, dto);
    await this.cache.publishEvent(guildId, { type: 'GUILD_CONFIG_UPDATE', config: dto });
  }

  async resolveTracks(query, requesterId, requesterName) {
    let searchInput = String(query || '').trim();
    const spotifyQuery = await this.spotify.resolveTrackMetadataQuery(searchInput).catch(() => null);
    if (spotifyQuery) searchInput = spotifyQuery;
    return this.nodes.loadTracks(searchInput, requesterId, requesterName);
  }

  async syncPlayerToLavalink(guildId, snapshot, { playTrack = null, seekMs = null, includeFilters = false } = {}) {
    const payload = { volume: snapshot.volume };
    if (playTrack) {
      payload.track = { encoded: playTrack.encoded };
      payload.paused = false;
      payload.position = seekMs ?? 0;
      const voice = this.getVoicePayload?.(guildId);
      if (voice) payload.voice = voice;
    } else if (seekMs !== null) {
      payload.position = seekMs;
    }
    payload.paused = Boolean(playTrack ? false : snapshot.paused);
    const filtersPayload = buildLavalinkFiltersPayload(snapshot.filters);
    if (includeFilters || Object.keys(filtersPayload).length > 0) {
      payload.filters = filtersPayload;
    }
    try {
      const res = await this.nodes.updatePlayer(guildId, payload, false);
      return Boolean(res);
    } catch (err) {
      this.logger?.warn({ guildId, err: err.message }, 'Lavalink player PATCH failed');
      return false;
    }
  }

  async persistAndPublishSnapshot(guildId, snapshot, eventType = 'PLAYER_STATE') {
    await this.cache.setPlayerSnapshot(guildId, snapshot);
    if (this.db) {
      this.db.savePlayerSnapshot(snapshot).catch((err) => {
        this.logger?.debug({ guildId, err: err.message }, 'Async player snapshot persist failed');
      });
    }
    await this.cache.publishEvent(guildId, { type: eventType, snapshot });
  }

  async handleLavalinkTrackEvent(msg) {
    const gid = msg.guildId;
    if (!gid) return;
    if (msg.type === 'TrackExceptionEvent') {
      this.logger?.warn(
        {
          guildId: gid,
          track: msg.track?.info?.title,
          severity: msg.exception?.severity,
          message: msg.exception?.message,
          cause: msg.exception?.cause,
        },
        'Lavalink TrackExceptionEvent — waiting for paired TrackEndEvent',
      );
      return;
    }
    if (msg.type === 'WebSocketClosedEvent') {
      const hint =
        msg.code === 4017
          ? 'DAVE/E2EE protocol required — upgrade Lavalink server to v4.2.0+'
          : msg.code === 4006
            ? 'Voice session invalidated'
            : msg.code === 4014
              ? 'Disconnected from voice channel'
              : null;
      this.logger?.warn(
        { guildId: gid, code: msg.code, reason: msg.reason, byRemote: msg.byRemote, ...(hint ? { hint } : {}) },
        'Lavalink Discord voice WebSocket closed',
      );
      if (msg.byRemote && msg.code !== 4014) {
        this.clearVoiceState?.(gid);
      }
      return;
    }
    if (msg.type === 'TrackEndEvent') {
      if (msg.reason === 'loadFailed') {
        this.logger?.warn(
          { guildId: gid, track: msg.track?.info?.title, reason: msg.reason },
          'Lavalink TrackEndEvent (loadFailed)',
        );
      }
      const cfg = await this.getGuildConfig(gid).catch(() => null);
      const res = await this.players.send(
        gid,
        {
          type: 'trackEnded',
          eventId: `${msg.track?.encoded || ''}:${msg.reason || ''}:${Date.now()}`,
          reason: msg.reason || 'finished',
          encoded: msg.track?.encoded || '',
        },
        cfg?.default_volume ?? 80,
      );
      if (res.duplicate || res.stale) {
        this.logger?.debug({ guildId: gid, reason: msg.reason, stale: Boolean(res.stale) }, 'Ignored duplicate/stale TrackEndEvent');
        return;
      }
      if (msg.reason === 'replaced') return;

      this.logger?.info(
        {
          guildId: gid,
          reason: msg.reason || 'finished',
          ended: res.endedTrack?.title || msg.track?.info?.title || null,
          next: res.nextTrack?.title || null,
          queueRemaining: res.snapshot.queue.length,
        },
        'Lavalink TrackEndEvent processed',
      );

      let nextTrack = res.nextTrack;
      // One-time SoundCloud fallback if a YouTube track fails to load (e.g. AWS IP login wall)
      if (
        msg.reason === 'loadFailed' &&
        res.endedTrack &&
        (res.endedTrack.source === 'youtube' || res.endedTrack.source === 'youtube_music') &&
        !res.endedTrack._scFallback
      ) {
        try {
          const scQuery = `scsearch:${res.endedTrack.title} ${res.endedTrack.author}`.trim();
          const scRes = await this.nodes.loadTracks(
            scQuery,
            res.endedTrack.requester_id,
            res.endedTrack.requester_name,
          );
          const candidate = scRes.tracks?.[0];
          if (candidate) {
            candidate._scFallback = true;
            this.logger?.warn(
              { guildId: gid, failedTitle: res.endedTrack.title, fallbackTitle: candidate.title },
              'YouTube playback failed; falling back to SoundCloud',
            );
            const enq = await this.players.send(gid, { type: 'enqueue', tracks: [candidate] });
            if (enq.startedTrack) {
              nextTrack = enq.startedTrack;
              res.snapshot = enq.snapshot;
            }
          }
        } catch (err) {
          this.logger?.warn({ guildId: gid, err: err.message }, 'SoundCloud fallback failed');
        }
      }

      // Optional autoplay lookup if queue exhausted
      if (!nextTrack && res.snapshot.autoplay && res.endedTrack && msg.reason !== 'loadFailed') {
        try {
          const related = await this.resolveTracks(
            `${res.endedTrack.author} ${res.endedTrack.title}`,
            this.botId || '0',
            'Autoplay',
          );
          const candidate = related.tracks.find((t) => t.identifier !== res.endedTrack.identifier);
          if (candidate) {
            const enq = await this.players.send(gid, { type: 'enqueue', tracks: [candidate] });
            nextTrack = enq.startedTrack;
            res.snapshot = enq.snapshot;
          }
        } catch {
          // ignore autoplay failures gracefully
        }
      }

      if (nextTrack) {
        let ok = await this.syncPlayerToLavalink(gid, res.snapshot, { playTrack: nextTrack });
        if (!ok) {
          this.logger?.warn({ guildId: gid, track: nextTrack.title }, 'Retrying next queued track start once');
          await new Promise((r) => setTimeout(r, 400));
          ok = await this.syncPlayerToLavalink(gid, res.snapshot, { playTrack: nextTrack });
        }
        if (!ok) {
          this.logger?.warn({ guildId: gid, track: nextTrack.title }, 'Failed to start next queued track on Lavalink');
        }
        if (this.db) {
          this.db.recordHistory(nextTrack.requester_id, gid, nextTrack).catch(() => {});
        }
        this.panelHooks?.warmSuggestions?.(gid, nextTrack);
        await this.persistAndPublishSnapshot(gid, res.snapshot, 'TRACK_START');
        await this.panelHooks?.editActive?.(gid, true);
      } else if (!res.snapshot.stay_247 && msg.reason !== 'loadFailed') {
        const disc = await this.players.send(gid, { type: 'disconnect' }).catch(() => ({ snapshot: res.snapshot }));
        await this.nodes.destroyPlayer(gid).catch(() => {});
        this.clearVoiceState?.(gid);
        this.voiceSender?.(gid, null);
        await this.persistAndPublishSnapshot(gid, disc.snapshot, 'TRACK_END');
        await this.panelHooks?.removeActive?.(gid);
      } else {
        await this.persistAndPublishSnapshot(gid, res.snapshot, 'TRACK_END');
        await this.panelHooks?.editActive?.(gid, true);
      }
    } else if (msg.type === 'TrackStuckEvent') {
      this.logger?.warn({ guildId: gid, thresholdMs: msg.thresholdMs, track: msg.track?.info?.title }, 'Lavalink TrackStuckEvent; advancing');
      const res = await this.players.send(gid, {
        type: 'trackEnded',
        eventId: `stuck:${msg.track?.encoded || ''}:${Date.now()}`,
        reason: 'loadFailed',
        encoded: msg.track?.encoded || '',
      });
      if (res.nextTrack) {
        await this.syncPlayerToLavalink(gid, res.snapshot, { playTrack: res.nextTrack });
      }
      await this.persistAndPublishSnapshot(gid, res.snapshot, 'TRACK_ERROR');
      await this.panelHooks?.editActive(gid, true);
    }
  }

  async executePlaybackAction(guildId, action, actorId = '0') {
    const gid = String(guildId);
    const type = action?.type;
    const cfg = await this.getGuildConfig(gid);
    const defaultVol = cfg?.default_volume ?? 80;
    const lease = await this.cache.tryAcquireGuildLease(gid);
    const token = lease ?? 1;

    if (type === 'pause') {
      const r = await this.players.send(gid, { type: 'pause' }, defaultVol, token);
      await this.syncPlayerToLavalink(gid, r.snapshot);
      await this.persistAndPublishSnapshot(gid, r.snapshot);
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'resume') {
      const r = await this.players.send(gid, { type: 'resume' }, defaultVol, token);
      await this.syncPlayerToLavalink(gid, r.snapshot);
      await this.persistAndPublishSnapshot(gid, r.snapshot);
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'skip') {
      const r = await this.players.send(gid, { type: 'skip' }, defaultVol, token);
      if (r.nextTrack) {
        if (!this.hasVoiceSession?.(gid, r.snapshot.voice_channel_id) && r.snapshot.voice_channel_id) {
          this.voiceSender?.(gid, r.snapshot.voice_channel_id);
          await this.ensureVoiceReady?.(gid, r.snapshot.voice_channel_id, 5000);
        }
        await this.syncPlayerToLavalink(gid, r.snapshot, { playTrack: r.nextTrack });
        await this.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_START');
        await this.panelHooks?.editActive(gid, true);
      } else {
        await this.nodes.destroyPlayer(gid);
        if (!cfg?.stay_247) {
          const disc = await this.players.send(gid, { type: 'disconnect' }).catch(() => ({ snapshot: r.snapshot }));
          this.clearVoiceState?.(gid);
          this.voiceSender?.(gid, null);
          await this.persistAndPublishSnapshot(gid, disc.snapshot, 'TRACK_END');
          await this.panelHooks?.removeActive?.(gid);
          return disc.snapshot;
        }
        await this.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_END');
        await this.panelHooks?.editActive(gid, true);
      }
      return r.snapshot;
    }
    if (type === 'previous') {
      const r = await this.players.send(gid, { type: 'previous' }, defaultVol, token);
      if (r.nextTrack) await this.syncPlayerToLavalink(gid, r.snapshot, { playTrack: r.nextTrack });
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_START');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'stop') {
      const r = await this.players.send(gid, { type: 'stop', keepConnected: cfg?.stay_247 }, defaultVol, token);
      if (!cfg?.stay_247) {
        await this.nodes.destroyPlayer(gid);
        this.clearVoiceState?.(gid);
        this.voiceSender?.(gid, null);
        await this.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_END');
        await this.panelHooks?.removeActive?.(gid);
      } else {
        await this.nodes.updatePlayer(gid, { track: { encoded: null } });
        await this.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_END');
        await this.panelHooks?.editActive?.(gid, true);
      }
      return r.snapshot;
    }
    if (type === 'set_volume') {
      const r = await this.players.send(gid, { type: 'setVolume', volume: action.volume }, defaultVol, token);
      await this.syncPlayerToLavalink(gid, r.snapshot);
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'VOLUME_UPDATE');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'seek') {
      const r = await this.players.send(gid, { type: 'seek', positionMs: action.position_ms }, defaultVol, token);
      await this.syncPlayerToLavalink(gid, r.snapshot, { seekMs: r.snapshot.position_ms });
      await this.persistAndPublishSnapshot(gid, r.snapshot);
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'shuffle') {
      const r = await this.players.send(gid, { type: 'shuffle' }, defaultVol, token);
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'set_loop') {
      const r = await this.players.send(gid, { type: 'setLoop', mode: action.mode }, defaultVol, token);
      await this.persistAndPublishSnapshot(gid, r.snapshot);
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'set_autoplay') {
      const r = await this.players.send(gid, { type: 'setAutoplay', enabled: action.enabled }, defaultVol, token);
      await this.persistAndPublishSnapshot(gid, r.snapshot);
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'toggle_filter') {
      const r = await this.players.send(gid, { type: 'toggleFilter', preset: action.preset }, defaultVol, token);
      await this.syncPlayerToLavalink(gid, r.snapshot, { includeFilters: true });
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'FILTER_UPDATE');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'remove') {
      const r = await this.players.send(gid, { type: 'remove', index: action.index }, defaultVol, token);
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'move') {
      const r = await this.players.send(gid, { type: 'move', from: action.from, to: action.to }, defaultVol, token);
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'clear') {
      const r = await this.players.send(gid, { type: 'clear' }, defaultVol, token);
      await this.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await this.panelHooks?.editActive(gid, true);
      return r.snapshot;
    }
    if (type === 'play_query') {
      const res = await this.resolveTracks(action.query, actorId, 'Dashboard');
      if (!res.tracks.length) throw RippleError.notFound('No matching tracks found.');
      const enq = await this.players.send(gid, { type: 'enqueue', tracks: res.tracks }, defaultVol, token);
      if (enq.startedTrack) {
        await this.syncPlayerToLavalink(gid, enq.snapshot, { playTrack: enq.startedTrack });
      }
      await this.persistAndPublishSnapshot(gid, enq.snapshot, 'QUEUE_UPDATE');
      await this.panelHooks?.reposition(gid);
      return enq.snapshot;
    }
    throw RippleError.validation(`Unsupported playback action: ${type}`);
  }

  recordAuditAsync(entry) {
    if (!this.db) return;
    this.db.insertAuditLog(entry).catch((err) => {
      this.logger?.debug({ err: err.message }, 'Async audit log write failed');
    });
  }

  async buildBotstatsReport(responseTimeMs = null) {
    const sys = this.telemetry.sampleNow();
    const hist = this.telemetry.history();
    const shardAgg = this.shardStats.aggregate();
    const dbHealthy = this.db ? await this.db.healthCheck() : false;
    const redisHealthy = this.cache.isRedisHealthy();
    const entDefault = freeDefaultEntitlement; // keep imported check clean
    void entDefault;

    return {
      botId: this.botId,
      botName: this.botName,
      botAvatarUrl: this.botAvatarUrl,
      version: 'v1.0.0',
      clusterTopology: shardAgg.cluster_topology,
      activeShards: shardAgg.active_shards,
      totalShards: shardAgg.total_shards,
      totalGuilds: shardAgg.total_guilds,
      memberships: shardAgg.memberships,
      totalChannels: shardAgg.total_channels,
      activePlayers: this.players.activeCount(),
      activeWorkloads: this.players.activeCount() + this.liveMonitors.activeCount,
      commands: commandBreakdown(),
      gatewayPingMs: shardAgg.avg_gateway_ping_ms ?? this.telemetry.gatewayLatencyMs,
      restLatencyMs: this.telemetry.lastRestLatencyMs,
      responseTimeMs: responseTimeMs ?? this.telemetry.lastResponseTimeMs,
      databaseStatus: dbHealthy ? 'Operational' : this.db ? 'Unavailable' : 'Disconnected',
      cacheStatus: redisHealthy ? 'Operational' : 'Degraded (Local)',
      cacheHitRatePercent: this.telemetry.cacheHitRatePercent(),
      lavalinkHealthy: this.nodes.healthyCount(),
      lavalinkTotal: this.nodes.totalCount(),
      system: sys,
      historyCpuSamples: hist.cpu,
      historyRssMbSamples: hist.rssMb,
      shards: shardAgg.shards,
      team: this.config.publicTeam,
      sampledAt: sys.sampledAt,
    };
  }

  async shutdown() {
    for (const t of this.timers) clearInterval(t);
    this.timers = [];
    this.liveMonitors.stopAll();
    this.ipcUnsub?.();
    this.nodes.close();
    this.telemetry.stop();
    await this.cache.close();
    if (this.db) await this.db.close();
  }
}
