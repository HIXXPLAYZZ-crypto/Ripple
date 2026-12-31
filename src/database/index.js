/**
 * PostgreSQL repository layer using `pg.Pool` with bounded connections,
 * query timeouts, exponential backoff retries, `ensureGuild()`/`ensureUser()` upserts,
 * transactional updates, all 17 core entities, all 5 premium entitlement entities,
 * panel lifecycle persistence, and tier-aware retention cleanup.
 */

import fs from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import pg from 'pg';
import { RippleError } from '../utils/errors.js';

const { Pool } = pg;

export const FREE_LOG_RETENTION_DAYS = 7;
export const PREMIUM_LOG_RETENTION_DAYS = 90;

function generateShareCode() {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
  const bytes = crypto.randomBytes(8);
  let out = '';
  for (const b of bytes) out += alphabet[b % alphabet.length];
  return out;
}

export class Database {
  constructor(pool, queryTimeoutMs = 15_000, telemetry = null, logger = null) {
    this.pool = pool;
    this.queryTimeoutMs = queryTimeoutMs;
    this.telemetry = telemetry;
    this.logger = logger;
  }

  static async connect(dbCfg, telemetry = null, logger = null) {
    const pool = new Pool({
      connectionString: dbCfg.url.expose(),
      max: dbCfg.maxConnections || 20,
      min: Math.min(dbCfg.minConnections || 2, dbCfg.maxConnections || 20),
      connectionTimeoutMillis: (dbCfg.connectTimeoutSecs || 10) * 1000,
      idleTimeoutMillis: 300_000,
      statement_timeout: (dbCfg.queryTimeoutSecs || 15) * 1000,
    });
    pool.on('error', (err) => {
      logger?.error({ err: err.message }, 'Unexpected PostgreSQL idle client error');
    });

    const maxAttempts = 5;
    for (let attempt = 1; attempt <= maxAttempts; attempt++) {
      try {
        await pool.query('SELECT 1');
        logger?.info({ max: dbCfg.maxConnections }, 'Connected to PostgreSQL');
        return new Database(pool, (dbCfg.queryTimeoutSecs || 15) * 1000, telemetry, logger);
      } catch (err) {
        if (attempt >= maxAttempts) {
          await pool.end().catch(() => {});
          throw RippleError.database(`Failed to connect to PostgreSQL after ${maxAttempts} attempts: ${err.message}`);
        }
        const backoffMs = Math.min(250 * 2 ** (attempt - 1), 5000);
        logger?.warn({ attempt, backoffMs, err: err.message }, 'PostgreSQL connection failed; retrying');
        await new Promise((r) => setTimeout(r, backoffMs));
      }
    }
    throw RippleError.database('Unreachable PostgreSQL connection state');
  }

  async query(text, params = [], context = 'query') {
    const start = Date.now();
    try {
      const res = await this.pool.query(text, params);
      this.telemetry?.recordDbLatencyMs(Date.now() - start);
      return res;
    } catch (err) {
      throw RippleError.database(`${context}: ${err.message}`);
    }
  }

  async healthCheck() {
    try {
      const start = Date.now();
      const res = await this.pool.query('SELECT 1 AS ok');
      this.telemetry?.recordDbLatencyMs(Date.now() - start);
      return res.rows[0]?.ok === 1;
    } catch {
      return false;
    }
  }

  /**
   * Idempotently applies SQL migrations from `./migrations` sorted by filename,
   * tracking applied files in `_ripple_migrations` (never destructive).
   */
  async runMigrations(migrationsDir = path.resolve(process.cwd(), 'migrations')) {
    await this.pool.query(`
      CREATE TABLE IF NOT EXISTS _ripple_migrations (
        filename TEXT PRIMARY KEY,
        applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
      )
    `);
    const entries = (await fs.readdir(migrationsDir))
      .filter((f) => f.endsWith('.sql'))
      .sort();

    for (const file of entries) {
      const seen = await this.pool.query(
        'SELECT 1 FROM _ripple_migrations WHERE filename = $1',
        [file],
      );
      if (seen.rowCount > 0) continue;
      const sql = await fs.readFile(path.join(migrationsDir, file), 'utf8');
      const client = await this.pool.connect();
      try {
        await client.query('BEGIN');
        await client.query(sql);
        await client.query('INSERT INTO _ripple_migrations (filename) VALUES ($1)', [file]);
        await client.query('COMMIT');
        this.logger?.info({ migration: file }, 'Applied PostgreSQL migration');
      } catch (err) {
        await client.query('ROLLBACK');
        throw RippleError.database(`Migration ${file} failed: ${err.message}`);
      } finally {
        client.release();
      }
    }
  }

  // --- Idempotent Upserts ---
  async ensureGuild(guildId, name = null, icon = null, ownerId = null) {
    const guildName = name || 'Unknown Server';
    await this.query(
      `INSERT INTO guilds (id, name, icon, owner_id, bot_present)
       VALUES ($1, $2, $3, $4, TRUE)
       ON CONFLICT (id) DO UPDATE SET
         name = CASE WHEN $2 <> 'Unknown Server' THEN $2 ELSE guilds.name END,
         icon = COALESCE($3, guilds.icon),
         owner_id = COALESCE($4, guilds.owner_id),
         bot_present = TRUE,
         updated_at = NOW()`,
      [String(guildId), guildName, icon, ownerId ? String(ownerId) : null],
      'ensure_guild',
    );
  }

  async ensureUser(userId, username = 'unknown', globalName = null, avatar = null) {
    await this.query(
      `INSERT INTO users (id, username, global_name, avatar)
       VALUES ($1, $2, $3, $4)
       ON CONFLICT (id) DO UPDATE SET
         username = $2,
         global_name = COALESCE($3, users.global_name),
         avatar = COALESCE($4, users.avatar),
         updated_at = NOW()`,
      [String(userId), username, globalName, avatar],
      'ensure_user',
    );
  }

  async getUser(userId) {
    const res = await this.query('SELECT * FROM users WHERE id = $1', [String(userId)], 'get_user');
    return res.rows[0] ?? null;
  }

  async setUserNoPrefix(userId, enabled) {
    await this.ensureUser(userId);
    await this.query(
      'UPDATE users SET no_prefix_authorized = $2, updated_at = NOW() WHERE id = $1',
      [String(userId), Boolean(enabled)],
      'set_user_no_prefix',
    );
  }

  async isUserNoPrefixAuthorized(userId) {
    const res = await this.query(
      'SELECT no_prefix_authorized FROM users WHERE id = $1',
      [String(userId)],
      'is_user_no_prefix',
    );
    return Boolean(res.rows[0]?.no_prefix_authorized);
  }

  async listNoPrefixUsers() {
    const res = await this.query(
      'SELECT id, username FROM users WHERE no_prefix_authorized = TRUE ORDER BY updated_at DESC LIMIT 50',
      [],
      'list_no_prefix_users',
    );
    return res.rows;
  }

  // --- Guild Config & Roles ---
  async getDjRoles(guildId) {
    const res = await this.query(
      'SELECT role_id FROM dj_roles WHERE guild_id = $1',
      [String(guildId)],
      'get_dj_roles',
    );
    return res.rows.map((r) => String(r.role_id));
  }

  async addDjRole(guildId, roleId, addedBy) {
    await this.ensureGuild(guildId);
    await this.ensureUser(addedBy);
    await this.query(
      'INSERT INTO dj_roles (guild_id, role_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING',
      [String(guildId), String(roleId), String(addedBy)],
      'add_dj_role',
    );
  }

  async removeDjRole(guildId, roleId) {
    await this.query(
      'DELETE FROM dj_roles WHERE guild_id = $1 AND role_id = $2',
      [String(guildId), String(roleId)],
      'remove_dj_role',
    );
  }

  async getGuildConfigDto(guildId) {
    await this.ensureGuild(guildId);
    const res = await this.query(
      `INSERT INTO guild_configs (guild_id)
       VALUES ($1)
       ON CONFLICT (guild_id) DO UPDATE SET guild_id = EXCLUDED.guild_id
       RETURNING *`,
      [String(guildId)],
      'get_guild_config',
    );
    const cfg = res.rows[0];
    const djRoleIds = await this.getDjRoles(guildId);
    return {
      guild_id: String(cfg.guild_id),
      prefix: cfg.prefix,
      no_prefix_enabled: Boolean(cfg.no_prefix_enabled),
      default_volume: Math.min(150, Math.max(0, Number(cfg.default_volume))),
      autoplay_enabled: Boolean(cfg.autoplay_enabled),
      stay_247: Boolean(cfg.stay_247),
      dj_mode: Boolean(cfg.dj_mode),
      vote_skip_enabled: Boolean(cfg.vote_skip_enabled),
      vote_skip_ratio: Number(cfg.vote_skip_ratio),
      music_channel_id: cfg.music_channel_id ? String(cfg.music_channel_id) : null,
      allowed_channel_ids: (cfg.allowed_channel_ids || []).map(String),
      dj_role_ids: djRoleIds,
      max_queue_size: Number(cfg.max_queue_size),
      updated_at: new Date(cfg.updated_at).toISOString(),
    };
  }

  async setGuildPrefix(guildId, prefix) {
    await this.ensureGuild(guildId);
    await this.query(
      `INSERT INTO guild_configs (guild_id, prefix)
       VALUES ($1, $2)
       ON CONFLICT (guild_id) DO UPDATE SET prefix = $2, updated_at = NOW()`,
      [String(guildId), prefix],
      'set_guild_prefix',
    );
    return this.getGuildConfigDto(guildId);
  }

  async updateGuildSettings(guildId, req) {
    await this.ensureGuild(guildId);
    const client = await this.pool.connect();
    try {
      await client.query('BEGIN');
      await client.query('INSERT INTO guild_configs (guild_id) VALUES ($1) ON CONFLICT DO NOTHING', [
        String(guildId),
      ]);
      if (req.reset_prefix === true) {
        await client.query('UPDATE guild_configs SET prefix = NULL WHERE guild_id = $1', [String(guildId)]);
      } else if (typeof req.prefix === 'string') {
        await client.query('UPDATE guild_configs SET prefix = $2 WHERE guild_id = $1', [
          String(guildId),
          req.prefix,
        ]);
      }
      const boolFields = [
        ['no_prefix_enabled', 'no_prefix_enabled'],
        ['autoplay_enabled', 'autoplay_enabled'],
        ['stay_247', 'stay_247'],
        ['dj_mode', 'dj_mode'],
        ['vote_skip_enabled', 'vote_skip_enabled'],
      ];
      for (const [prop, col] of boolFields) {
        if (typeof req[prop] === 'boolean') {
          await client.query(`UPDATE guild_configs SET ${col} = $2 WHERE guild_id = $1`, [
            String(guildId),
            req[prop],
          ]);
        }
      }
      if (typeof req.default_volume === 'number') {
        const vol = Math.min(150, Math.max(0, Math.round(req.default_volume)));
        await client.query('UPDATE guild_configs SET default_volume = $2 WHERE guild_id = $1', [
          String(guildId),
          vol,
        ]);
      }
      if (typeof req.vote_skip_ratio === 'number') {
        const ratio = Math.min(1.0, Math.max(0.1, req.vote_skip_ratio));
        await client.query('UPDATE guild_configs SET vote_skip_ratio = $2 WHERE guild_id = $1', [
          String(guildId),
          ratio,
        ]);
      }
      if (typeof req.music_channel_id === 'string') {
        const ch = req.music_channel_id === '' ? null : req.music_channel_id;
        if (ch !== null && !/^\d{5,25}$/.test(ch)) {
          throw RippleError.validation('Invalid music_channel_id snowflake');
        }
        await client.query('UPDATE guild_configs SET music_channel_id = $2 WHERE guild_id = $1', [
          String(guildId),
          ch,
        ]);
      }
      if (Array.isArray(req.allowed_channel_ids)) {
        const clean = req.allowed_channel_ids.map(String).filter((c) => /^\d{5,25}$/.test(c));
        await client.query('UPDATE guild_configs SET allowed_channel_ids = $2 WHERE guild_id = $1', [
          String(guildId),
          clean,
        ]);
      }
      if (Array.isArray(req.dj_role_ids)) {
        await client.query('DELETE FROM dj_roles WHERE guild_id = $1', [String(guildId)]);
        for (const r of req.dj_role_ids.map(String).filter((id) => /^\d{5,25}$/.test(id))) {
          await client.query(
            'INSERT INTO dj_roles (guild_id, role_id) VALUES ($1, $2) ON CONFLICT DO NOTHING',
            [String(guildId), r],
          );
        }
      }
      await client.query('COMMIT');
    } catch (err) {
      await client.query('ROLLBACK');
      throw err instanceof RippleError ? err : RippleError.database(`update_guild_settings: ${err.message}`);
    } finally {
      client.release();
    }
    return this.getGuildConfigDto(guildId);
  }

  async upsertGuildPermission(guildId, targetType, targetId, commandName, effect, createdBy) {
    await this.ensureGuild(guildId);
    await this.ensureUser(createdBy);
    await this.query(
      `INSERT INTO guild_permissions (guild_id, target_type, target_id, command_name, effect, created_by)
       VALUES ($1, $2, $3, $4, $5, $6)
       ON CONFLICT (guild_id, target_type, target_id, command_name)
       DO UPDATE SET effect = $5, created_by = $6`,
      [String(guildId), targetType, String(targetId), commandName, effect, String(createdBy)],
      'upsert_guild_permission',
    );
  }

  async listGuildPermissions(guildId) {
    const res = await this.query(
      'SELECT * FROM guild_permissions WHERE guild_id = $1 ORDER BY command_name, created_at',
      [String(guildId)],
      'list_guild_permissions',
    );
    return res.rows;
  }

  // --- Control Panel Lifecycle ---
  async upsertControlPanelFull(guildId, channelId, messageId, panelVersion = 'v1', playerSessionId = null) {
    await this.ensureGuild(guildId);
    const res = await this.query(
      `INSERT INTO control_panels (guild_id, channel_id, message_id, panel_version, revision, player_session_id, enabled)
       VALUES ($1, $2, $3, $4, 1, $5, TRUE)
       ON CONFLICT (guild_id) DO UPDATE SET
         channel_id = $2,
         message_id = $3,
         panel_version = $4,
         revision = control_panels.revision + 1,
         player_session_id = COALESCE($5, control_panels.player_session_id),
         updated_at = NOW()
       RETURNING revision`,
      [String(guildId), String(channelId), String(messageId), panelVersion, playerSessionId],
      'upsert_control_panel_full',
    );
    return Number(res.rows[0]?.revision ?? 1);
  }

  async getControlPanel(guildId) {
    const res = await this.query(
      'SELECT * FROM control_panels WHERE guild_id = $1',
      [String(guildId)],
      'get_control_panel',
    );
    return res.rows[0] ?? null;
  }

  async setControlPanelEnabled(guildId, enabled) {
    await this.ensureGuild(guildId);
    await this.query(
      `INSERT INTO control_panels (guild_id, channel_id, message_id, panel_version, enabled)
       VALUES ($1, 0, 0, 'v1', $2)
       ON CONFLICT (guild_id) DO UPDATE SET enabled = $2, updated_at = NOW()`,
      [String(guildId), Boolean(enabled)],
      'set_control_panel_enabled',
    );
  }

  async setControlPanelAutoReposition(guildId, autoReposition) {
    await this.ensureGuild(guildId);
    await this.query(
      `INSERT INTO control_panels (guild_id, channel_id, message_id, panel_version, auto_reposition)
       VALUES ($1, 0, 0, 'v1', $2)
       ON CONFLICT (guild_id) DO UPDATE SET auto_reposition = $2, updated_at = NOW()`,
      [String(guildId), Boolean(autoReposition)],
      'set_control_panel_auto_reposition',
    );
  }

  async deleteControlPanel(guildId) {
    await this.query('DELETE FROM control_panels WHERE guild_id = $1', [String(guildId)], 'delete_control_panel');
  }

  // --- Playlists ---
  async createPlaylist(ownerId, name, description = null, isPublic = false) {
    await this.ensureUser(ownerId);
    const shareCode = isPublic ? generateShareCode() : null;
    const res = await this.query(
      `INSERT INTO playlists (owner_id, name, description, is_public, share_code)
       VALUES ($1, $2, $3, $4, $5)
       RETURNING id, owner_id, name, description, is_public, share_code,
                 0::bigint AS track_count, created_at, updated_at`,
      [String(ownerId), name.trim(), description, Boolean(isPublic), shareCode],
      'create_playlist',
    );
    return res.rows[0];
  }

  async listUserPlaylists(ownerId) {
    const res = await this.query(
      `SELECT p.id, p.owner_id, p.name, p.description, p.is_public, p.share_code,
              COUNT(pt.id)::bigint AS track_count, p.created_at, p.updated_at
       FROM playlists p
       LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
       WHERE p.owner_id = $1
       GROUP BY p.id
       ORDER BY p.updated_at DESC
       LIMIT 100`,
      [String(ownerId)],
      'list_user_playlists',
    );
    return res.rows;
  }

  async getPlaylistByName(ownerId, name) {
    const res = await this.query(
      `SELECT p.id, p.owner_id, p.name, p.description, p.is_public, p.share_code,
              COUNT(pt.id)::bigint AS track_count, p.created_at, p.updated_at
       FROM playlists p
       LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
       WHERE p.owner_id = $1 AND LOWER(p.name) = LOWER($2)
       GROUP BY p.id`,
      [String(ownerId), name.trim()],
      'get_playlist_by_name',
    );
    return res.rows[0] ?? null;
  }

  async getPlaylistTracks(playlistId) {
    const res = await this.query(
      'SELECT * FROM playlist_tracks WHERE playlist_id = $1 ORDER BY position ASC LIMIT 500',
      [playlistId],
      'get_playlist_tracks',
    );
    return res.rows;
  }

  async addTrackToPlaylist(playlistId, track, addedBy) {
    await this.ensureUser(addedBy);
    const posRes = await this.query(
      'SELECT COALESCE(MAX(position) + 1, 0) AS next_pos FROM playlist_tracks WHERE playlist_id = $1',
      [playlistId],
      'next_playlist_pos',
    );
    const pos = Number(posRes.rows[0]?.next_pos ?? 0);
    const res = await this.query(
      `INSERT INTO playlist_tracks
         (playlist_id, position, track_identifier, encoded, title, author, length_ms, uri, artwork_url, source, added_by)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
       RETURNING *`,
      [
        playlistId,
        pos,
        track.identifier,
        track.encoded,
        track.title,
        track.author,
        Math.max(0, Math.round(track.length_ms || 0)),
        track.uri ?? null,
        track.artwork_url ?? null,
        track.source || 'youtube',
        String(addedBy),
      ],
      'add_track_to_playlist',
    );
    return res.rows[0];
  }

  async removePlaylistTrackByPos(playlistId, position) {
    const client = await this.pool.connect();
    try {
      await client.query('BEGIN');
      const del = await client.query(
        'DELETE FROM playlist_tracks WHERE playlist_id = $1 AND position = $2',
        [playlistId, position],
      );
      if (del.rowCount > 0) {
        await client.query(
          'UPDATE playlist_tracks SET position = position - 1 WHERE playlist_id = $1 AND position > $2',
          [playlistId, position],
        );
      }
      await client.query('COMMIT');
      return del.rowCount > 0;
    } catch (err) {
      await client.query('ROLLBACK');
      throw RippleError.database(`remove_playlist_track: ${err.message}`);
    } finally {
      client.release();
    }
  }

  async sharePlaylist(ownerId, playlistId) {
    const code = generateShareCode();
    const res = await this.query(
      `UPDATE playlists
       SET is_public = TRUE, share_code = COALESCE(share_code, $3), updated_at = NOW()
       WHERE id = $1 AND owner_id = $2
       RETURNING share_code`,
      [playlistId, String(ownerId), code],
      'share_playlist',
    );
    if (res.rowCount === 0) throw RippleError.notFound('Playlist not found or access denied');
    return res.rows[0].share_code;
  }

  async deletePlaylist(ownerId, playlistId) {
    const res = await this.query(
      'DELETE FROM playlists WHERE id = $1 AND owner_id = $2',
      [playlistId, String(ownerId)],
      'delete_playlist',
    );
    return res.rowCount > 0;
  }

  // --- Favorites ---
  async addFavorite(userId, track) {
    await this.ensureUser(userId);
    const res = await this.query(
      `INSERT INTO favorite_tracks
         (user_id, track_identifier, encoded, title, author, length_ms, uri, artwork_url, source)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
       ON CONFLICT (user_id, track_identifier, source) DO NOTHING`,
      [
        String(userId),
        track.identifier,
        track.encoded,
        track.title,
        track.author,
        Math.max(0, Math.round(track.length_ms || 0)),
        track.uri ?? null,
        track.artwork_url ?? null,
        track.source || 'youtube',
      ],
      'add_favorite',
    );
    return res.rowCount > 0;
  }

  async listFavorites(userId, limit = 20, offset = 0) {
    const res = await this.query(
      'SELECT * FROM favorite_tracks WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3',
      [String(userId), Math.min(100, Math.max(1, limit)), Math.max(0, offset)],
      'list_favorites',
    );
    return res.rows;
  }

  async removeFavorite(userId, favoriteId) {
    const res = await this.query(
      'DELETE FROM favorite_tracks WHERE id = $1 AND user_id = $2',
      [favoriteId, String(userId)],
      'remove_favorite',
    );
    return res.rowCount > 0;
  }

  // --- History & User Stats ---
  async recordHistory(userId, guildId, track) {
    await this.ensureUser(userId, track.requester_name || 'unknown');
    await this.ensureGuild(guildId);
    await this.query(
      `INSERT INTO listening_history
         (user_id, guild_id, track_identifier, title, author, length_ms, uri, artwork_url, source)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)`,
      [
        String(userId),
        String(guildId),
        track.identifier,
        track.title,
        track.author,
        Math.max(0, Math.round(track.length_ms || 0)),
        track.uri ?? null,
        track.artwork_url ?? null,
        track.source || 'youtube',
      ],
      'record_history',
    );
  }

  async listHistory(userId, limit = 20, offset = 0) {
    const res = await this.query(
      'SELECT * FROM listening_history WHERE user_id = $1 ORDER BY played_at DESC LIMIT $2 OFFSET $3',
      [String(userId), Math.min(100, Math.max(1, limit)), Math.max(0, offset)],
      'list_history',
    );
    return res.rows;
  }

  async getUserStats(userId) {
    const [totals, favs, pls, top] = await Promise.all([
      this.query(
        'SELECT COUNT(*)::bigint AS plays, COALESCE(SUM(length_ms),0)::bigint AS ms FROM listening_history WHERE user_id = $1',
        [String(userId)],
        'stats_totals',
      ),
      this.query('SELECT COUNT(*)::bigint AS cnt FROM favorite_tracks WHERE user_id = $1', [String(userId)], 'stats_favs'),
      this.query('SELECT COUNT(*)::bigint AS cnt FROM playlists WHERE owner_id = $1', [String(userId)], 'stats_pls'),
      this.query(
        `SELECT author AS artist, COUNT(*)::bigint AS play_count
         FROM listening_history WHERE user_id = $1
         GROUP BY author ORDER BY play_count DESC LIMIT 5`,
        [String(userId)],
        'stats_top',
      ),
    ]);
    return {
      total_tracks_played: Number(totals.rows[0]?.plays ?? 0),
      total_listen_time_ms: Number(totals.rows[0]?.ms ?? 0),
      favorite_count: Number(favs.rows[0]?.cnt ?? 0),
      playlist_count: Number(pls.rows[0]?.cnt ?? 0),
      top_artists: top.rows.map((r) => ({ artist: r.artist, play_count: Number(r.play_count) })),
    };
  }

  // --- Queue Persistence ---
  async savePlayerSnapshot(snap) {
    await this.ensureGuild(snap.guild_id);
    await this.query(
      `INSERT INTO queue_persistence
         (guild_id, voice_channel_id, text_channel_id, current_track, queue_tracks,
          position_ms, volume, loop_mode, autoplay, stay_247, paused, filters, revision)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
       ON CONFLICT (guild_id) DO UPDATE SET
         voice_channel_id = $2, text_channel_id = $3, current_track = $4, queue_tracks = $5,
         position_ms = $6, volume = $7, loop_mode = $8, autoplay = $9, stay_247 = $10,
         paused = $11, filters = $12, revision = $13, updated_at = NOW()`,
      [
        String(snap.guild_id),
        snap.voice_channel_id ? String(snap.voice_channel_id) : null,
        snap.text_channel_id ? String(snap.text_channel_id) : null,
        snap.current ? JSON.stringify(snap.current) : null,
        JSON.stringify(snap.queue || []),
        Math.max(0, Math.round(snap.position_ms || 0)),
        Math.min(150, Math.max(0, Math.round(snap.volume ?? 80))),
        snap.loop_mode || 'off',
        Boolean(snap.autoplay),
        Boolean(snap.stay_247),
        Boolean(snap.paused),
        JSON.stringify(snap.filters || {}),
        Number(snap.revision || 0),
      ],
      'save_player_snapshot',
    );
  }

  async loadQueuePersistence(guildId) {
    const res = await this.query(
      'SELECT * FROM queue_persistence WHERE guild_id = $1',
      [String(guildId)],
      'load_queue_persistence',
    );
    return res.rows[0] ?? null;
  }

  // --- Audit Logs ---
  async insertAuditLog({ guildId = null, actorId, action, source, target = null, metadata = {}, requestId = null }) {
    if (guildId) await this.ensureGuild(guildId);
    await this.query(
      `INSERT INTO audit_logs (guild_id, actor_id, action, source, target, metadata, request_id)
       VALUES ($1,$2,$3,$4,$5,$6,$7)`,
      [guildId ? String(guildId) : null, String(actorId), action, source, target, JSON.stringify(metadata), requestId],
      'insert_audit_log',
    );
  }

  async listAuditLogsWithinDays(guildId, retentionDays = FREE_LOG_RETENTION_DAYS, limit = 50, offset = 0) {
    const days = Math.min(PREMIUM_LOG_RETENTION_DAYS, Math.max(1, Number(retentionDays)));
    const res = await this.query(
      `SELECT * FROM audit_logs
       WHERE guild_id = $1 AND created_at >= NOW() - make_interval(days => $2::int)
       ORDER BY created_at DESC LIMIT $3 OFFSET $4`,
      [String(guildId), days, Math.min(100, Math.max(1, limit)), Math.max(0, offset)],
      'list_audit_logs_within_days',
    );
    return res.rows;
  }

  // --- Blacklist ---
  async isBlacklisted(targetType, targetId) {
    const res = await this.query(
      `SELECT 1 FROM blacklists
       WHERE target_type = $1 AND target_id = $2
         AND (expires_at IS NULL OR expires_at > NOW()) LIMIT 1`,
      [targetType, String(targetId)],
      'is_blacklisted',
    );
    return res.rowCount > 0;
  }

  async addBlacklist(targetType, targetId, reason, createdBy, expiresAt = null) {
    await this.query(
      `INSERT INTO blacklists (target_type, target_id, reason, created_by, expires_at)
       VALUES ($1,$2,$3,$4,$5)
       ON CONFLICT (target_type, target_id) DO UPDATE SET
         reason = $3, created_by = $4, expires_at = $5, created_at = NOW()`,
      [targetType, String(targetId), reason, String(createdBy), expiresAt],
      'add_blacklist',
    );
  }

  async removeBlacklist(targetType, targetId) {
    const res = await this.query(
      'DELETE FROM blacklists WHERE target_type = $1 AND target_id = $2',
      [targetType, String(targetId)],
      'remove_blacklist',
    );
    return res.rowCount > 0;
  }

  // --- Sessions ---
  async createSession(userId, refreshTokenHash, userAgent, ipAddress, expiresAt) {
    await this.ensureUser(userId);
    const res = await this.query(
      `INSERT INTO user_sessions (user_id, refresh_token_hash, user_agent, ip_address, expires_at)
       VALUES ($1,$2,$3,$4,$5)
       RETURNING id, user_id, refresh_token_hash, user_agent, ip_address, expires_at, revoked_at, created_at, last_used_at`,
      [String(userId), refreshTokenHash, userAgent, ipAddress, expiresAt],
      'create_session',
    );
    return res.rows[0];
  }

  async getActiveSessionByHash(hash) {
    const res = await this.query(
      `SELECT id, user_id, refresh_token_hash, user_agent, ip_address, expires_at, revoked_at, created_at, last_used_at
       FROM user_sessions WHERE refresh_token_hash = $1 AND revoked_at IS NULL AND expires_at > NOW()`,
      [hash],
      'get_active_session',
    );
    return res.rows[0] ?? null;
  }

  async revokeSession(sessionId) {
    await this.query('UPDATE user_sessions SET revoked_at = NOW() WHERE id = $1', [sessionId], 'revoke_session');
  }

  // --- Distributed Guild Ownership DB Fallback ---
  async acquireGuildOwnershipDb(guildId, instanceId, leaseSecs = 45) {
    await this.ensureGuild(guildId);
    const res = await this.query(
      `INSERT INTO guild_ownership (guild_id, owner_instance_id, fencing_token, lease_expires_at)
       VALUES ($1, $2, 1, NOW() + make_interval(secs => $3::double precision))
       ON CONFLICT (guild_id) DO UPDATE SET
         owner_instance_id = $2,
         fencing_token = CASE
           WHEN guild_ownership.owner_instance_id = $2 THEN guild_ownership.fencing_token
           ELSE guild_ownership.fencing_token + 1
         END,
         lease_expires_at = NOW() + make_interval(secs => $3::double precision),
         updated_at = NOW()
       WHERE guild_ownership.owner_instance_id = $2
          OR guild_ownership.lease_expires_at < NOW()
       RETURNING fencing_token`,
      [String(guildId), instanceId, leaseSecs],
      'acquire_guild_ownership_db',
    );
    return res.rows[0] ? Number(res.rows[0].fencing_token) : null;
  }

  // --- Maintenance State ---
  async getMaintenanceMode() {
    const res = await this.query(
      "SELECT value FROM system_state WHERE key = 'maintenance_mode'",
      [],
      'get_maintenance_mode',
    );
    return Boolean(res.rows[0]?.value?.enabled);
  }

  async setMaintenanceMode(enabled, reason, updatedBy) {
    await this.query(
      `INSERT INTO system_state (key, value, updated_by, updated_at)
       VALUES ('maintenance_mode', $1, $2, NOW())
       ON CONFLICT (key) DO UPDATE SET value = $1, updated_by = $2, updated_at = NOW()`,
      [JSON.stringify({ enabled: Boolean(enabled), reason: reason || 'Scheduled maintenance' }), String(updatedBy)],
      'set_maintenance_mode',
    );
  }

  // --- Premium Entitlements ---
  #entRowToDto(row, now = Date.now()) {
    const expiresIso = row.expires_at ? new Date(row.expires_at).toISOString() : null;
    const isEntitled =
      row.tier === 'premium' &&
      (row.status === 'lifetime' ||
        (row.status === 'active' && (!expiresIso || new Date(expiresIso).getTime() > now)));
    return {
      guild_id: String(row.guild_id),
      tier: row.tier,
      status: row.status,
      started_at: new Date(row.started_at).toISOString(),
      expires_at: expiresIso,
      source: row.source,
      granted_by: String(row.granted_by),
      revision: Number(row.revision),
      is_actively_entitled: isEntitled,
      created_at: new Date(row.created_at).toISOString(),
      updated_at: new Date(row.updated_at).toISOString(),
    };
  }

  async getGuildEntitlement(guildId) {
    const res = await this.query(
      'SELECT * FROM guild_premium_entitlements WHERE guild_id = $1',
      [String(guildId)],
      'get_guild_entitlement',
    );
    return res.rows[0] ? this.#entRowToDto(res.rows[0]) : null;
  }

  async grantGuildEntitlement({ guildId, tier, status, expiresAt, source, grantedBy, reason }) {
    await this.ensureGuild(guildId);
    const effExpiry = status === 'lifetime' ? null : expiresAt;
    const res = await this.query(
      `INSERT INTO guild_premium_entitlements
         (guild_id, tier, status, started_at, expires_at, source, granted_by, revision, metadata)
       VALUES ($1,$2,$3,NOW(),$4,$5,$6,1,$7)
       ON CONFLICT (guild_id) DO UPDATE SET
         tier = EXCLUDED.tier, status = EXCLUDED.status, started_at = EXCLUDED.started_at,
         expires_at = EXCLUDED.expires_at, source = EXCLUDED.source, granted_by = EXCLUDED.granted_by,
         revision = guild_premium_entitlements.revision + 1, metadata = EXCLUDED.metadata, updated_at = NOW()
       RETURNING *`,
      [String(guildId), tier, status, effExpiry, source, String(grantedBy), JSON.stringify({ reason: reason || '' })],
      'grant_guild_entitlement',
    );
    await this.insertPremiumAuditLog({
      guildId,
      actorId: grantedBy,
      action: 'grant_entitlement',
      source,
      reason,
      metadata: { tier, status, expires_at: effExpiry },
    });
    return this.#entRowToDto(res.rows[0]);
  }

  async extendGuildEntitlement({ guildId, additionalSecs, actorId, reason }) {
    if (!Number.isFinite(additionalSecs) || additionalSecs <= 0) {
      throw RippleError.validation('additional_secs must be positive');
    }
    const res = await this.query(
      `UPDATE guild_premium_entitlements
       SET tier = 'premium',
           status = CASE WHEN status = 'lifetime' THEN 'lifetime' ELSE 'active' END,
           expires_at = CASE
             WHEN status = 'lifetime' THEN NULL
             ELSE GREATEST(COALESCE(expires_at, NOW()), NOW()) + make_interval(secs => $2::double precision)
           END,
           revision = revision + 1, updated_at = NOW()
       WHERE guild_id = $1 RETURNING *`,
      [String(guildId), additionalSecs],
      'extend_guild_entitlement',
    );
    if (res.rowCount === 0) throw RippleError.notFound('Guild entitlement not found');
    await this.insertPremiumAuditLog({
      guildId,
      actorId,
      action: 'extend_entitlement',
      source: 'internal_service',
      reason,
      metadata: { additional_secs: additionalSecs, new_expires_at: res.rows[0].expires_at },
    });
    return this.#entRowToDto(res.rows[0]);
  }

  async setGuildEntitlementStatus({ guildId, status, action, actorId, reason }) {
    const res = await this.query(
      `UPDATE guild_premium_entitlements
       SET status = $2, revision = revision + 1, updated_at = NOW()
       WHERE guild_id = $1 RETURNING *`,
      [String(guildId), status],
      'set_guild_entitlement_status',
    );
    if (res.rowCount === 0) throw RippleError.notFound('Guild entitlement not found');
    await this.insertPremiumAuditLog({
      guildId,
      actorId,
      action,
      source: 'internal_service',
      reason,
      metadata: { status },
    });
    return this.#entRowToDto(res.rows[0]);
  }

  async expireDueEntitlements() {
    const res = await this.query(
      `UPDATE guild_premium_entitlements
       SET status = 'expired', revision = revision + 1, updated_at = NOW()
       WHERE status = 'active' AND expires_at IS NOT NULL AND expires_at <= NOW()
       RETURNING guild_id`,
      [],
      'expire_due_entitlements',
    );
    const ids = res.rows.map((r) => String(r.guild_id));
    for (const gid of ids) {
      await this.insertPremiumAuditLog({
        guildId: gid,
        actorId: '0',
        action: 'entitlement_expired',
        source: 'worker',
        reason: 'Subscription expiration elapsed',
      }).catch(() => {});
    }
    return ids;
  }

  async isDbAuthorizedBotOwner(userId) {
    const res = await this.query(
      'SELECT 1 FROM authorized_bot_owners WHERE user_id = $1 AND active = TRUE LIMIT 1',
      [String(userId)],
      'is_db_bot_owner',
    );
    return res.rowCount > 0;
  }

  async upsertAuthorizedBotOwner({ userId, role = 'delegated', grantedBy, reason }) {
    const safeRole = role === 'root' ? 'root' : 'delegated';
    const res = await this.query(
      `INSERT INTO authorized_bot_owners (user_id, role, granted_by, reason, active, revoked_at)
       VALUES ($1,$2,$3,$4,TRUE,NULL)
       ON CONFLICT (user_id) DO UPDATE SET
         role = EXCLUDED.role, granted_by = EXCLUDED.granted_by, reason = EXCLUDED.reason,
         active = TRUE, revoked_at = NULL, updated_at = NOW()
       RETURNING *`,
      [String(userId), safeRole, String(grantedBy), reason ?? null],
      'upsert_bot_owner',
    );
    await this.insertPremiumAuditLog({
      actorId: grantedBy,
      action: 'grant_bot_owner',
      targetUserId: userId,
      source: 'internal_service',
      reason,
      metadata: { role: safeRole },
    });
    return res.rows[0];
  }

  async revokeAuthorizedBotOwner(userId, actorId, reason = null) {
    const res = await this.query(
      `UPDATE authorized_bot_owners SET active = FALSE, revoked_at = NOW(), updated_at = NOW()
       WHERE user_id = $1 AND active = TRUE`,
      [String(userId)],
      'revoke_bot_owner',
    );
    if (res.rowCount > 0) {
      await this.insertPremiumAuditLog({
        actorId,
        action: 'revoke_bot_owner',
        targetUserId: userId,
        source: 'internal_service',
        reason,
      });
    }
    return res.rowCount > 0;
  }

  async upsertFeatureOverride({ guildId, featureId, enabled, customLimit, reason, grantedBy, expiresAt }) {
    await this.ensureGuild(guildId);
    const res = await this.query(
      `INSERT INTO premium_feature_overrides
         (guild_id, feature_id, enabled, custom_limit, reason, granted_by, expires_at)
       VALUES ($1,$2,$3,$4,$5,$6,$7)
       ON CONFLICT (guild_id, feature_id) DO UPDATE SET
         enabled = EXCLUDED.enabled, custom_limit = EXCLUDED.custom_limit,
         reason = EXCLUDED.reason, granted_by = EXCLUDED.granted_by,
         expires_at = EXCLUDED.expires_at, updated_at = NOW()
       RETURNING *`,
      [String(guildId), featureId, Boolean(enabled), customLimit ?? null, reason ?? null, String(grantedBy), expiresAt ?? null],
      'upsert_feature_override',
    );
    await this.insertPremiumAuditLog({
      guildId,
      actorId: grantedBy,
      action: 'sync_feature_override',
      featureId,
      source: 'internal_service',
      reason,
      metadata: { enabled: Boolean(enabled), custom_limit: customLimit ?? null },
    });
    return res.rows[0];
  }

  async getActiveFeatureOverride(guildId, featureId) {
    const res = await this.query(
      `SELECT * FROM premium_feature_overrides
       WHERE guild_id = $1 AND feature_id = $2
         AND (expires_at IS NULL OR expires_at > NOW())`,
      [String(guildId), featureId],
      'get_active_feature_override',
    );
    return res.rows[0] ?? null;
  }

  async insertPremiumAuditLog({
    guildId = null,
    actorId,
    action,
    featureId = null,
    targetUserId = null,
    source = 'internal_service',
    reason = null,
    metadata = {},
  }) {
    await this.query(
      `INSERT INTO premium_audit_logs
         (guild_id, actor_id, action, feature_id, target_user_id, source, reason, metadata)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8)`,
      [
        guildId ? String(guildId) : null,
        String(actorId),
        action,
        featureId,
        targetUserId ? String(targetUserId) : null,
        source,
        reason,
        JSON.stringify(metadata),
      ],
      'insert_premium_audit_log',
    );
  }

  // --- Tier-Aware Retention & General Cleanup ---
  async runTierAwareAuditRetention() {
    const freeRes = await this.query(
      `DELETE FROM audit_logs al
       WHERE al.created_at < NOW() - make_interval(days => $1::int)
         AND NOT EXISTS (
           SELECT 1 FROM guild_premium_entitlements gpe
           WHERE gpe.guild_id = al.guild_id AND gpe.tier = 'premium'
             AND (gpe.status = 'lifetime'
               OR (gpe.status = 'active' AND (gpe.expires_at IS NULL OR gpe.expires_at > NOW())))
         )`,
      [FREE_LOG_RETENTION_DAYS],
      'cleanup_free_audit_logs',
    );
    const premRes = await this.query(
      'DELETE FROM audit_logs WHERE created_at < NOW() - make_interval(days => $1::int)',
      [PREMIUM_LOG_RETENTION_DAYS],
      'cleanup_premium_audit_logs',
    );
    return { freeDeleted: freeRes.rowCount, premiumDeleted: premRes.rowCount };
  }

  async runRetentionCleanup() {
    const [hist, sess] = await Promise.all([
      this.query("DELETE FROM listening_history WHERE played_at < NOW() - INTERVAL '180 days'", [], 'cleanup_history'),
      this.query(
        "DELETE FROM user_sessions WHERE expires_at < NOW() OR revoked_at < NOW() - INTERVAL '7 days'",
        [],
        'cleanup_sessions',
      ),
    ]);
    return { historyDeleted: hist.rowCount, sessionsDeleted: sess.rowCount };
  }

  async close() {
    await this.pool.end();
  }
}
