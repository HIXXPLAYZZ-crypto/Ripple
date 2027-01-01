/**
 * Multi-node Lavalink v4 pool using native `fetch` (REST) and `ws` (event stream).
 * Supports health checks, load/latency scoring, circuit breakers, failover,
 * SSRF-checked URL loading, session resuming, and voice state forwarding.
 */

import EventEmitter from 'node:events';
import WebSocket from 'ws';
import { BoundedCache } from '../../cache/index.js';
import { validateExternalUrlSsrf } from '../../security/index.js';
import { RippleError } from '../../utils/errors.js';

export function detectTrackSource(sourceName = '', uri = '') {
  const s = `${sourceName} ${uri}`.toLowerCase();
  if (s.includes('youtube music') || s.includes('music.youtube')) return 'youtube_music';
  if (s.includes('youtube') || s.includes('youtu.be')) return 'youtube';
  if (s.includes('soundcloud')) return 'soundcloud';
  if (s.includes('spotify')) return 'spotify';
  if (s.includes('bandcamp')) return 'bandcamp';
  if (s.includes('twitch')) return 'twitch';
  if (s.includes('vimeo')) return 'vimeo';
  if (s.includes('http')) return 'http';
  return 'unknown';
}

export function sourceDisplayName(source) {
  switch (source) {
    case 'youtube_music': return 'YouTube Music';
    case 'youtube': return 'YouTube';
    case 'soundcloud': return 'SoundCloud';
    case 'spotify': return 'Spotify Metadata';
    case 'bandcamp': return 'Bandcamp';
    case 'twitch': return 'Twitch';
    case 'vimeo': return 'Vimeo';
    case 'http': return 'HTTP Stream';
    default: return 'Audio';
  }
}

function mapLavalinkTrack(raw, requesterId, requesterName) {
  const info = raw.info || {};
  return {
    entry_id: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
    encoded: String(raw.encoded || ''),
    identifier: String(info.identifier || raw.encoded || ''),
    title: String(info.title || 'Unknown Title'),
    author: String(info.author || 'Unknown Artist'),
    length_ms: Math.max(0, Math.round(Number(info.length) || 0)),
    is_stream: Boolean(info.isStream),
    is_seekable: info.isSeekable !== false,
    uri: typeof info.uri === 'string' ? info.uri : null,
    artwork_url: typeof info.artworkUrl === 'string' ? info.artworkUrl : null,
    source: detectTrackSource(info.sourceName, info.uri),
    requester_id: String(requesterId || '0'),
    requester_name: String(requesterName || 'Unknown'),
    added_at: new Date().toISOString(),
  };
}

class LavalinkNode {
  constructor(cfg, clientId, emitter, logger) {
    this.cfg = cfg;
    this.clientId = clientId;
    this.emitter = emitter;
    this.logger = logger;
    this.sessionId = null;
    this.healthy = false;
    this.latencyMs = 0;
    this.cpuLoad = 0;
    this.playingPlayers = 0;
    this.totalPlayers = 0;
    this.failures = 0;
    this.circuitOpenedAt = 0;
    this.ws = null;
    this.reconnectTimer = null;
    this.closed = false;
    this.guildSessions = new Set();
  }

  get name() {
    return this.cfg.name;
  }

  isAvailable() {
    if (this.circuitOpenedAt > 0 && Date.now() - this.circuitOpenedAt < 30_000) {
      return false;
    }
    return this.healthy;
  }

  score() {
    return this.latencyMs + this.cpuLoad * 500 + this.playingPlayers * 2;
  }

  recordSuccess(latencyMs) {
    this.failures = 0;
    this.circuitOpenedAt = 0;
    this.healthy = true;
    if (typeof latencyMs === 'number' && latencyMs >= 0) {
      this.latencyMs = Math.round(latencyMs);
    }
  }

  recordFailure() {
    this.failures += 1;
    if (this.failures >= 3) {
      this.healthy = false;
      this.circuitOpenedAt = Date.now();
    }
  }

  statusDto() {
    return {
      name: this.cfg.name,
      region: this.cfg.region,
      healthy: this.healthy,
      latency_ms: this.latencyMs,
      cpu_load: this.cpuLoad,
      playing_players: this.playingPlayers,
      total_players: this.totalPlayers,
      max_players: this.cfg.maxPlayers,
    };
  }

  async connectWs() {
    if (this.closed || !this.clientId) return;
    if (this.ws && (this.ws.readyState === WebSocket.OPEN || this.ws.readyState === WebSocket.CONNECTING)) {
      return;
    }
    try {
      const headers = {
        Authorization: this.cfg.password.expose(),
        'User-Id': String(this.clientId),
        'Client-Name': 'Ripple/1.0.0',
      };
      if (this.sessionId) headers['Session-Id'] = this.sessionId;

      const ws = new WebSocket(this.cfg.wsUrl, { headers, handshakeTimeout: 5000 });
      this.ws = ws;

      ws.on('open', () => {
        this.recordSuccess(0);
        this.logger?.info({ node: this.name }, 'Connected to Lavalink v4 WebSocket');
        fetch(`${this.cfg.restBaseUrl}/version`, {
          headers: { Authorization: this.cfg.password.expose() },
          signal: AbortSignal.timeout(5000),
        })
          .then((r) => (r.ok ? r.text() : ''))
          .then((ver) => {
            const clean = ver.trim();
            if (!clean) return;
            this.version = clean;
            const m = clean.match(/^(\d+)\.(\d+)/);
            const major = m ? Number(m[1]) : 0;
            const minor = m ? Number(m[2]) : 0;
            if (major < 4 || (major === 4 && minor < 2)) {
              this.logger?.warn(
                { node: this.name, version: clean },
                'Lavalink server is below v4.2.0 — Discord DAVE (E2EE) requires Lavalink >= 4.2.0 or voice audio will be silent/dropped (close code 4017)!',
              );
            } else {
              this.logger?.info({ node: this.name, version: clean }, 'Lavalink version supports Discord DAVE (E2EE)');
            }
          })
          .catch(() => {});
      });

      ws.on('message', (data) => {
        let msg;
        try { msg = JSON.parse(data.toString('utf8')); } catch { return; }
        if (msg.op === 'ready') {
          this.sessionId = msg.sessionId || null;
          this.recordSuccess(this.latencyMs);
          if (this.sessionId) {
            fetch(`${this.cfg.restBaseUrl}/v4/sessions/${encodeURIComponent(this.sessionId)}`, {
              method: 'PATCH',
              headers: {
                Authorization: this.cfg.password.expose(),
                'Content-Type': 'application/json',
              },
              body: JSON.stringify({ resuming: true, timeout: 60 }),
              signal: AbortSignal.timeout(5000),
            }).catch(() => {});
          }
          this.emitter.emit('ready', { node: this.name, sessionId: this.sessionId, resumed: Boolean(msg.resumed) });
        } else if (msg.op === 'stats') {
          this.playingPlayers = Number(msg.playingPlayers || 0);
          this.totalPlayers = Number(msg.players || 0);
          this.cpuLoad = Number(msg.cpu?.lavalinkLoad || 0);
        } else if (msg.op === 'playerUpdate') {
          this.emitter.emit('playerUpdate', { node: this.name, ...msg });
        } else if (msg.op === 'event') {
          this.emitter.emit('trackEvent', { node: this.name, ...msg });
        }
      });

      ws.on('close', () => {
        this.ws = null;
        if (!this.closed) {
          this.recordFailure();
          this.scheduleReconnect();
        }
      });

      ws.on('error', (err) => {
        this.recordFailure();
        this.logger?.debug({ node: this.name, err: err.message }, 'Lavalink WebSocket error');
      });
    } catch {
      this.recordFailure();
      this.scheduleReconnect();
    }
  }

  scheduleReconnect() {
    if (this.closed || this.reconnectTimer) return;
    const delayMs = Math.min(2000 * 2 ** Math.min(this.failures, 4), 30_000);
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this.connectWs();
    }, delayMs);
    this.reconnectTimer.unref?.();
  }

  async probeHealth() {
    const start = Date.now();
    try {
      const res = await fetch(`${this.cfg.restBaseUrl}/v4/stats`, {
        headers: { Authorization: this.cfg.password.expose() },
        signal: AbortSignal.timeout(5000),
      });
      if (!res.ok) {
        this.recordFailure();
        return false;
      }
      const stats = await res.json();
      this.playingPlayers = Number(stats.playingPlayers || 0);
      this.totalPlayers = Number(stats.players || 0);
      this.cpuLoad = Number(stats.cpu?.lavalinkLoad || 0);
      this.recordSuccess(Date.now() - start);
      if (!this.ws && !this.closed) this.connectWs();
      return true;
    } catch {
      this.recordFailure();
      return false;
    }
  }

  async restJson(method, path, body = undefined, timeoutMs = 8000) {
    const start = Date.now();
    const res = await fetch(`${this.cfg.restBaseUrl}${path}`, {
      method,
      headers: {
        Authorization: this.cfg.password.expose(),
        ...(body !== undefined ? { 'Content-Type': 'application/json' } : {}),
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: AbortSignal.timeout(timeoutMs),
    });
    this.recordSuccess(Date.now() - start);
    if (res.status === 204) return null;
    if (!res.ok) {
      const text = await res.text().catch(() => '');
      throw RippleError.audio(`Lavalink ${method} ${path} failed (${res.status}): ${text.slice(0, 120)}`);
    }
    return res.json();
  }

  close() {
    this.closed = true;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    try { this.ws?.close(1000, 'shutdown'); } catch { /* ignore */ }
    this.ws = null;
  }
}

export class LavalinkNodePool extends EventEmitter {
  constructor(nodeConfigs = [], clientId = '', telemetry = null, logger = null) {
    super();
    this.telemetry = telemetry;
    this.logger = logger;
    this.nodes = nodeConfigs.map((cfg) => new LavalinkNode(cfg, clientId, this, logger));
    this.guildNode = new Map(); // guildId -> nodeName
    this.searchCache = new BoundedCache(1000, 15 * 60 * 1000); // 15-min search result cache
    this.inFlightSearches = new Map();
    this.healthTimer = null;
  }

  start() {
    for (const node of this.nodes) {
      node.connectWs();
    }
    this.healthTimer = setInterval(() => {
      this.probeAll().catch(() => {});
    }, 30_000);
    this.healthTimer.unref?.();
    this.probeAll().catch(() => {});
  }

  async probeAll() {
    await Promise.all(this.nodes.map((n) => n.probeHealth()));
    if (this.telemetry) {
      const best = this.selectBestNode();
      if (best) this.telemetry.lastLavalinkLatencyMs = best.latencyMs;
    }
  }

  selectBestNode() {
    const healthy = this.nodes.filter((n) => n.isAvailable());
    if (healthy.length === 0) return this.nodes[0] ?? null;
    healthy.sort((a, b) => a.score() - b.score());
    return healthy[0];
  }

  getNodeForGuild(guildId) {
    const gid = String(guildId);
    const assigned = this.guildNode.get(gid);
    if (assigned) {
      const node = this.nodes.find((n) => n.name === assigned);
      if (node && node.isAvailable()) return node;
    }
    const best = this.selectBestNode();
    if (best) this.guildNode.set(gid, best.name);
    return best;
  }

  statuses() {
    return this.nodes.map((n) => n.statusDto());
  }

  healthyCount() {
    return this.nodes.filter((n) => n.healthy).length;
  }

  totalCount() {
    return this.nodes.length;
  }

  async loadTracks(identifier, requesterId, requesterName) {
    let query = String(identifier || '').trim();
    if (!query) throw RippleError.validation('Please provide a track query or URL.');

    if (/^https?:\/\//i.test(query)) {
      await validateExternalUrlSsrf(query);
    } else if (
      !query.startsWith('ytsearch:') &&
      !query.startsWith('ytmsearch:') &&
      !query.startsWith('scsearch:') &&
      !query.startsWith('spsearch:') &&
      !query.startsWith('dzsearch:')
    ) {
      const defSource = (process.env.DEFAULT_SEARCH_SOURCE || 'ytsearch').trim().toLowerCase().replace(/:$/, '');
      const allowed = new Set(['ytsearch', 'ytmsearch', 'scsearch', 'spsearch', 'dzsearch']);
      query = `${allowed.has(defSource) ? defSource : 'ytsearch'}:${query}`;
    }

    const cacheKey = query.toLowerCase();
    const cached = this.searchCache.get(cacheKey);
    if (cached) {
      return {
        tracks: cached.tracks.map((t) => ({
          ...t,
          entry_id: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
          requester_id: String(requesterId || '0'),
          requester_name: String(requesterName || 'Unknown'),
          added_at: new Date().toISOString(),
        })),
        playlistName: cached.playlistName,
        loadType: cached.loadType,
      };
    }

    // Deduplicate concurrent identical searches
    if (this.inFlightSearches.has(cacheKey)) {
      const shared = await this.inFlightSearches.get(cacheKey);
      return {
        tracks: shared.tracks.map((t) => ({
          ...t,
          entry_id: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
          requester_id: String(requesterId || '0'),
          requester_name: String(requesterName || 'Unknown'),
          added_at: new Date().toISOString(),
        })),
        playlistName: shared.playlistName,
        loadType: shared.loadType,
      };
    }

    const candidates = [
      ...this.nodes.filter((n) => n.isAvailable()).sort((a, b) => a.score() - b.score()),
      ...this.nodes.filter((n) => !n.isAvailable()),
    ];
    if (candidates.length === 0) {
      throw RippleError.serviceUnavailable('No Lavalink audio nodes are configured.');
    }

    const fetchPromise = (async () => {
      let lastErr = null;
      for (const node of candidates) {
        try {
          const t0 = Date.now();
          const res = await node.restJson(
            'GET',
            `/v4/loadtracks?identifier=${encodeURIComponent(query)}`,
          );
          const elapsed = Date.now() - t0;
          if (elapsed > 1500) {
            this.logger?.warn({ node: node.name, query: query.slice(0, 50), elapsedMs: elapsed }, 'Slow Lavalink loadtracks');
          }
          if (!res || res.loadType === 'empty' || res.loadType === 'error') {
            return { tracks: [], playlistName: null, loadType: res?.loadType || 'empty' };
          }
          let result = null;
          if (res.loadType === 'track' && res.data) {
            result = {
              tracks: [mapLavalinkTrack(res.data, requesterId, requesterName)],
              playlistName: null,
              loadType: 'track',
            };
          } else if (res.loadType === 'playlist' && res.data?.tracks) {
            result = {
              tracks: res.data.tracks
                .slice(0, 100)
                .map((t) => mapLavalinkTrack(t, requesterId, requesterName)),
              playlistName: res.data.info?.name || 'Playlist',
              loadType: 'playlist',
            };
          } else if (res.loadType === 'search' && Array.isArray(res.data)) {
            result = {
              tracks: res.data
                .slice(0, 10)
                .map((t) => mapLavalinkTrack(t, requesterId, requesterName)),
              playlistName: null,
              loadType: 'search',
            };
          } else {
            return { tracks: [], playlistName: null, loadType: 'empty' };
          }
          if (result.tracks.length > 0 && result.loadType !== 'playlist') {
            this.searchCache.set(cacheKey, result);
          }
          return result;
        } catch (err) {
          node.recordFailure();
          lastErr = err;
        }
      }
      throw RippleError.serviceUnavailable(
        lastErr?.message || 'All Lavalink audio nodes are currently unreachable.',
      );
    })();

    this.inFlightSearches.set(cacheKey, fetchPromise);
    try {
      return await fetchPromise;
    } finally {
      this.inFlightSearches.delete(cacheKey);
    }
  }

  async updatePlayer(guildId, payload, noReplace = false) {
    const node = this.getNodeForGuild(guildId);
    if (!node || !node.sessionId) {
      this.logger?.warn({ guildId, node: node?.name || null }, 'Skipping Lavalink player PATCH (node WebSocket session not ready)');
      return null;
    }
    node.guildSessions.add(String(guildId));
    return node.restJson(
      'PATCH',
      `/v4/sessions/${encodeURIComponent(node.sessionId)}/players/${encodeURIComponent(String(guildId))}?noReplace=${noReplace ? 'true' : 'false'}`,
      payload,
    );
  }

  async destroyPlayer(guildId) {
    const gid = String(guildId);
    const node = this.getNodeForGuild(gid);
    this.guildNode.delete(gid);
    if (!node || !node.sessionId) return null;
    node.guildSessions.delete(gid);
    return node
      .restJson(
        'DELETE',
        `/v4/sessions/${encodeURIComponent(node.sessionId)}/players/${encodeURIComponent(gid)}`,
      )
      .catch(() => null);
  }

  close() {
    if (this.healthTimer) {
      clearInterval(this.healthTimer);
      this.healthTimer = null;
    }
    for (const node of this.nodes) node.close();
    this.removeAllListeners();
  }
}
