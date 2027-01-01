/**
 * Per-guild serialized player actor (bounded Promise mailbox, no lock races).
 * Handles revisioned snapshots, fencing tokens, duplicate suppression, queue ops,
 * history, loop modes, autoplay, 24/7 persistence, filters, and stale event rejection.
 */

import { RippleError } from '../../utils/errors.js';
import { defaultActiveFilters, toggleFilterPreset } from '../filters/index.js';

export const MAX_QUEUE_SIZE = 500;
export const MAX_HISTORY_SIZE = 50;
export const MAX_MAILBOX_DEPTH = 64;

export const LoopMode = Object.freeze({
  OFF: 'off',
  TRACK: 'track',
  QUEUE: 'queue',
});

export function cycleLoopMode(mode) {
  if (mode === LoopMode.OFF) return LoopMode.TRACK;
  if (mode === LoopMode.TRACK) return LoopMode.QUEUE;
  return LoopMode.OFF;
}

export function loopModeLabel(mode) {
  if (mode === LoopMode.TRACK) return 'Track';
  if (mode === LoopMode.QUEUE) return 'Queue';
  return 'Off';
}

export function emptyPlayerSnapshot(guildId) {
  return {
    guild_id: String(guildId),
    voice_channel_id: null,
    text_channel_id: null,
    connected: false,
    playing: false,
    paused: false,
    volume: 80,
    position_ms: 0,
    loop_mode: LoopMode.OFF,
    autoplay: false,
    stay_247: false,
    current: null,
    queue: [],
    history_size: 0,
    filters: defaultActiveFilters(),
    node_name: null,
    revision: 0,
    fencing_token: 0,
    updated_at: new Date().toISOString(),
  };
}

class GuildPlayerActor {
  constructor(guildId, defaultVolume = 80, fencingToken = 1) {
    this.state = emptyPlayerSnapshot(guildId);
    this.state.volume = Math.min(150, Math.max(0, Number(defaultVolume ?? 80)));
    this.state.fencing_token = fencingToken;
    this.history = [];
    this.voteSkips = new Set();
    this.lastEventKey = null;
    this.tail = Promise.resolve();
    this.pendingCount = 0;
  }

  enqueue(fn) {
    if (this.pendingCount >= MAX_MAILBOX_DEPTH) {
      return Promise.reject(
        RippleError.rateLimited(1),
      );
    }
    this.pendingCount += 1;
    const run = this.tail.then(
      () => fn(this),
      () => fn(this),
    );
    this.tail = run.finally(() => {
      this.pendingCount -= 1;
    });
    return run;
  }

  bumpRevision() {
    this.state.revision += 1;
    this.state.updated_at = new Date().toISOString();
  }

  snapshot() {
    return {
      ...this.state,
      current: this.state.current ? { ...this.state.current } : null,
      queue: this.state.queue.map((t) => ({ ...t })),
      history_size: this.history.length,
      filters: {
        presets: [...this.state.filters.presets],
        voice_effects: { ...this.state.filters.voice_effects },
      },
    };
  }
}

export class PlayerManager {
  constructor() {
    this.actors = new Map(); // guildId -> GuildPlayerActor
  }

  #getOrCreate(guildId, defaultVolume = 80, fencingToken = 1) {
    const gid = String(guildId);
    let actor = this.actors.get(gid);
    if (!actor) {
      actor = new GuildPlayerActor(gid, defaultVolume, fencingToken);
      this.actors.set(gid, actor);
    }
    return actor;
  }

  getSnapshot(guildId) {
    const actor = this.actors.get(String(guildId));
    return actor ? actor.snapshot() : emptyPlayerSnapshot(guildId);
  }

  activeCount() {
    let count = 0;
    for (const actor of this.actors.values()) {
      if (actor.state.connected || actor.state.current || actor.state.queue.length > 0) {
        count += 1;
      }
    }
    return count;
  }

  totalQueuedTracks() {
    let total = 0;
    for (const actor of this.actors.values()) {
      total += actor.state.queue.length + (actor.state.current ? 1 : 0);
    }
    return total;
  }

  activeGuildIds() {
    const out = [];
    for (const [gid, actor] of this.actors) {
      if (actor.state.playing && !actor.state.paused && actor.state.current) {
        out.push(gid);
      }
    }
    return out;
  }

  async send(guildId, cmd, defaultVolume = 80, fencingToken = 1) {
    const actor = this.#getOrCreate(guildId, defaultVolume, fencingToken);
    return actor.enqueue(() => this.#apply(actor, cmd));
  }

  async #apply(actor, cmd) {
    const s = actor.state;
    const type = cmd.type;

    if (type === 'connect') {
      s.voice_channel_id = String(cmd.voiceChannelId);
      s.text_channel_id = cmd.textChannelId ? String(cmd.textChannelId) : s.text_channel_id;
      s.connected = true;
      actor.bumpRevision();
      return { startedTrack: null, snapshot: actor.snapshot() };
    }

    if (type === 'disconnect') {
      s.connected = false;
      s.playing = false;
      s.paused = false;
      s.voice_channel_id = null;
      s.current = null;
      s.position_ms = 0;
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'enqueue') {
      const tracks = Array.isArray(cmd.tracks) ? cmd.tracks : [];
      let added = 0;
      let startedTrack = null;

      for (const track of tracks) {
        if (s.queue.length >= MAX_QUEUE_SIZE) break;
        const dupInCurrent =
          s.current &&
          s.current.identifier === track.identifier &&
          s.current.source === track.source;
        const dupInQueue = s.queue.some(
          (q) => q.identifier === track.identifier && q.source === track.source,
        );
        if (cmd.rejectDuplicates && (dupInCurrent || dupInQueue)) continue;
        s.queue.push(track);
        added += 1;
      }

      if (!s.current && s.queue.length > 0) {
        startedTrack = s.queue.shift();
        s.current = startedTrack;
        s.playing = true;
        s.paused = false;
        s.position_ms = 0;
      }

      if (cmd.voiceChannelId) {
        s.voice_channel_id = String(cmd.voiceChannelId);
        s.connected = true;
      }
      if (cmd.textChannelId) {
        s.text_channel_id = String(cmd.textChannelId);
      }
      actor.bumpRevision();
      return { added, startedTrack, snapshot: actor.snapshot() };
    }

    if (type === 'pause') {
      if (!s.current) throw RippleError.conflict('Nothing is currently playing.');
      s.paused = true;
      s.playing = false;
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'resume') {
      if (!s.current) throw RippleError.conflict('Nothing is currently paused.');
      s.paused = false;
      s.playing = true;
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'skip') {
      if (!s.current && s.queue.length === 0) {
        throw RippleError.conflict('Nothing is queued to skip.');
      }
      const prev = s.current;
      if (prev) {
        actor.history.unshift(prev);
        if (actor.history.length > MAX_HISTORY_SIZE) actor.history.pop();
        if (s.loop_mode === LoopMode.QUEUE) {
          s.queue.push(prev);
        }
      }
      const next = s.queue.shift() ?? null;
      s.current = next;
      s.position_ms = 0;
      s.playing = Boolean(next);
      s.paused = false;
      actor.voteSkips.clear();
      actor.bumpRevision();
      return { nextTrack: next, snapshot: actor.snapshot() };
    }

    if (type === 'swap') {
      const a = Math.floor(Number(cmd.a)) - 1;
      const b = Math.floor(Number(cmd.b)) - 1;
      if (a < 0 || a >= s.queue.length || b < 0 || b >= s.queue.length) {
        throw RippleError.validation(`Positions must be between 1 and ${s.queue.length}.`);
      }
      if (a === b) throw RippleError.validation('Choose two different queue positions to swap.');
      [s.queue[a], s.queue[b]] = [s.queue[b], s.queue[a]];
      actor.bumpRevision();
      return { first: s.queue[a], second: s.queue[b], snapshot: actor.snapshot() };
    }

    if (type === 'removedupes') {
      const seen = new Set();
      if (s.current) seen.add(`${s.current.source}:${s.current.identifier}`);
      const before = s.queue.length;
      s.queue = s.queue.filter((t) => {
        const key = `${t.source}:${t.identifier}`;
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
      });
      const removed = before - s.queue.length;
      actor.bumpRevision();
      return { removed, snapshot: actor.snapshot() };
    }

    if (type === 'leavecleanup') {
      const present = new Set((cmd.memberIds || []).map(String));
      const before = s.queue.length;
      s.queue = s.queue.filter((t) => present.has(String(t.requester_id)));
      const removed = before - s.queue.length;
      actor.bumpRevision();
      return { removed, snapshot: actor.snapshot() };
    }

    if (type === 'voteSkip') {
      if (!s.current) throw RippleError.conflict('Nothing is currently playing.');
      actor.voteSkips.add(String(cmd.userId));
      const votes = actor.voteSkips.size;
      const required = Math.max(1, Math.ceil(Number(cmd.listenerCount || 1) * Number(cmd.ratio || 0.5)));
      if (votes >= required) {
        const prev = s.current;
        actor.history.unshift(prev);
        if (actor.history.length > MAX_HISTORY_SIZE) actor.history.pop();
        if (s.loop_mode === LoopMode.QUEUE) s.queue.push(prev);
        const next = s.queue.shift() ?? null;
        s.current = next;
        s.position_ms = 0;
        s.playing = Boolean(next);
        s.paused = false;
        actor.voteSkips.clear();
        actor.bumpRevision();
        return { skipped: true, votes, required, nextTrack: next, snapshot: actor.snapshot() };
      }
      return { skipped: false, votes, required, snapshot: actor.snapshot() };
    }

    if (type === 'previous') {
      const prev = actor.history.shift();
      if (!prev) throw RippleError.conflict('No previous track in history.');
      if (s.current) s.queue.unshift(s.current);
      s.current = prev;
      s.position_ms = 0;
      s.playing = true;
      s.paused = false;
      actor.bumpRevision();
      return { nextTrack: prev, snapshot: actor.snapshot() };
    }

    if (type === 'stop') {
      s.current = null;
      s.queue = [];
      s.position_ms = 0;
      s.playing = false;
      s.paused = false;
      if (!s.stay_247 && !cmd.keepConnected) {
        s.connected = false;
        s.voice_channel_id = null;
      }
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'setVolume') {
      s.volume = Math.min(150, Math.max(0, Math.round(Number(cmd.volume))));
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'seek') {
      if (!s.current) throw RippleError.conflict('No active track to seek.');
      if (s.current.is_stream || !s.current.is_seekable) {
        throw RippleError.validation('Seeking is not supported for live streams.');
      }
      s.position_ms = Math.min(s.current.length_ms, Math.max(0, Math.round(cmd.positionMs)));
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'seekRelative') {
      if (!s.current) throw RippleError.conflict('No active track to seek.');
      if (s.current.is_stream || !s.current.is_seekable) {
        throw RippleError.validation('Seeking is not supported for live streams.');
      }
      const target = s.position_ms + Math.round(cmd.deltaMs);
      s.position_ms = Math.min(s.current.length_ms, Math.max(0, target));
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'replay') {
      if (!s.current) throw RippleError.conflict('Nothing is currently playing.');
      s.position_ms = 0;
      s.paused = false;
      s.playing = true;
      actor.bumpRevision();
      return { nextTrack: s.current, snapshot: actor.snapshot() };
    }

    if (type === 'shuffle') {
      if (s.queue.length < 2) throw RippleError.conflict('Need at least 2 queued tracks to shuffle.');
      for (let i = s.queue.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [s.queue[i], s.queue[j]] = [s.queue[j], s.queue[i]];
      }
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'remove') {
      const idx = Math.floor(Number(cmd.index)) - 1;
      if (idx < 0 || idx >= s.queue.length) {
        throw RippleError.validation(`Queue position must be between 1 and ${s.queue.length}.`);
      }
      const [removed] = s.queue.splice(idx, 1);
      actor.bumpRevision();
      return { removed, snapshot: actor.snapshot() };
    }

    if (type === 'move') {
      const from = Math.floor(Number(cmd.from)) - 1;
      const to = Math.floor(Number(cmd.to)) - 1;
      if (from < 0 || from >= s.queue.length || to < 0 || to >= s.queue.length) {
        throw RippleError.validation(`Positions must be between 1 and ${s.queue.length}.`);
      }
      const [item] = s.queue.splice(from, 1);
      s.queue.splice(to, 0, item);
      actor.bumpRevision();
      return { moved: item, snapshot: actor.snapshot() };
    }

    if (type === 'jump') {
      const idx = Math.floor(Number(cmd.index)) - 1;
      if (idx < 0 || idx >= s.queue.length) {
        throw RippleError.validation(`Queue position must be between 1 and ${s.queue.length}.`);
      }
      if (s.current) {
        actor.history.unshift(s.current);
        if (actor.history.length > MAX_HISTORY_SIZE) actor.history.pop();
      }
      s.queue.splice(0, idx);
      const next = s.queue.shift();
      s.current = next;
      s.position_ms = 0;
      s.playing = true;
      s.paused = false;
      actor.bumpRevision();
      return { nextTrack: next, snapshot: actor.snapshot() };
    }

    if (type === 'clear') {
      const count = s.queue.length;
      s.queue = [];
      actor.bumpRevision();
      return { cleared: count, snapshot: actor.snapshot() };
    }

    if (type === 'setLoop') {
      s.loop_mode =
        cmd.mode === 'cycle'
          ? cycleLoopMode(s.loop_mode)
          : [LoopMode.OFF, LoopMode.TRACK, LoopMode.QUEUE].includes(cmd.mode)
            ? cmd.mode
            : LoopMode.OFF;
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'setAutoplay') {
      s.autoplay = typeof cmd.enabled === 'boolean' ? cmd.enabled : !s.autoplay;
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'set247') {
      s.stay_247 = typeof cmd.enabled === 'boolean' ? cmd.enabled : !s.stay_247;
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'toggleFilter') {
      toggleFilterPreset(s.filters, cmd.preset);
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'setVoiceEffects') {
      s.filters.voice_effects = {
        pitch: Math.min(2.0, Math.max(0.5, Number(cmd.pitch ?? 1.0))),
        speed: Math.min(2.0, Math.max(0.5, Number(cmd.speed ?? 1.0))),
        rate: Math.min(2.0, Math.max(0.5, Number(cmd.rate ?? 1.0))),
      };
      actor.bumpRevision();
      return { snapshot: actor.snapshot() };
    }

    if (type === 'trackEnded') {
      const eventKey = `${cmd.eventId || ''}:${cmd.reason || ''}:${cmd.encoded || ''}`;
      if (actor.lastEventKey && actor.lastEventKey === eventKey) {
        return { duplicate: true, nextTrack: null, snapshot: actor.snapshot() };
      }
      if (cmd.expectedRevision !== undefined && cmd.expectedRevision < s.revision) {
        return { stale: true, nextTrack: null, snapshot: actor.snapshot() };
      }
      actor.lastEventKey = eventKey;

      if (cmd.reason === 'replaced') {
        return { nextTrack: null, snapshot: actor.snapshot() };
      }

      const ended = s.current;
      // Ignore stale TrackEndEvents from an already-replaced or skipped track
      if (ended && cmd.encoded && ended.encoded && cmd.encoded !== ended.encoded) {
        return { stale: true, nextTrack: null, snapshot: actor.snapshot() };
      }
      if (ended && s.loop_mode === LoopMode.TRACK && cmd.reason !== 'stopped') {
        s.position_ms = 0;
        s.playing = true;
        s.paused = false;
        actor.bumpRevision();
        return { nextTrack: ended, snapshot: actor.snapshot() };
      }

      if (ended) {
        actor.history.unshift(ended);
        if (actor.history.length > MAX_HISTORY_SIZE) actor.history.pop();
        if (s.loop_mode === LoopMode.QUEUE && cmd.reason !== 'stopped') {
          s.queue.push(ended);
        }
      }

      const next = s.queue.shift() ?? null;
      s.current = next;
      s.position_ms = 0;
      s.playing = Boolean(next);
      s.paused = false;
      actor.bumpRevision();
      return { nextTrack: next, endedTrack: ended, snapshot: actor.snapshot() };
    }

    if (type === 'updatePosition') {
      if (s.current && !s.paused) {
        s.position_ms = Math.max(0, Math.round(cmd.positionMs));
      }
      return { snapshot: actor.snapshot() };
    }

    if (type === 'restore') {
      const row = cmd.row;
      if (!row) return { snapshot: actor.snapshot() };
      s.voice_channel_id = row.voice_channel_id ? String(row.voice_channel_id) : null;
      s.text_channel_id = row.text_channel_id ? String(row.text_channel_id) : null;
      s.volume = Math.min(150, Math.max(0, Number(row.volume ?? 80)));
      s.loop_mode = row.loop_mode || LoopMode.OFF;
      s.autoplay = Boolean(row.autoplay);
      s.stay_247 = Boolean(row.stay_247);
      s.paused = Boolean(row.paused);
      s.current = row.current_track || null;
      s.queue = Array.isArray(row.queue_tracks) ? row.queue_tracks.slice(0, MAX_QUEUE_SIZE) : [];
      s.position_ms = Math.max(0, Number(row.position_ms || 0));
      s.filters = row.filters?.presets ? row.filters : defaultActiveFilters();
      s.playing = Boolean(s.current && !s.paused);
      s.revision = Number(row.revision || 0) + 1;
      s.updated_at = new Date().toISOString();
      return { snapshot: actor.snapshot() };
    }

    throw RippleError.validation(`Unknown player command: ${type}`);
  }

  cleanupIdle() {
    let removed = 0;
    for (const [gid, actor] of this.actors) {
      if (
        !actor.state.connected &&
        !actor.state.current &&
        actor.state.queue.length === 0 &&
        actor.pendingCount === 0
      ) {
        this.actors.delete(gid);
        removed += 1;
      }
    }
    return removed;
  }
}
