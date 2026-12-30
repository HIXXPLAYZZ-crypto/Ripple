use chrono::{DateTime, Utc};
use rand::Rng;
use ripple_telemetry::METRICS;
use ripple_types::{
    ArtistStatDto, GuildConfigDto, LoopMode, PlayerSnapshot, RippleError, RippleResult, TrackInfo,
    UserStatsDto,
};
use std::time::Instant;
use uuid::Uuid;

use crate::models::*;
use crate::Database;

fn map_db_err(context: &str, err: sqlx::Error) -> RippleError {
    RippleError::Database(format!("{context}: {err}"))
}

impl Database {
    async fn timed<T, F>(&self, context: &str, fut: F) -> RippleResult<T>
    where
        F: std::future::Future<Output = Result<T, sqlx::Error>>,
    {
        let start = Instant::now();
        let res = tokio::time::timeout(self.query_timeout(), fut)
            .await
            .map_err(|_| RippleError::Timeout(format!("Database query timed out: {context}")))?
            .map_err(|e| map_db_err(context, e));
        METRICS
            .database_query_latency_seconds
            .observe(start.elapsed().as_secs_f64());
        res
    }

    /// Idempotent guild upsert required before dependent writes.
    pub async fn ensure_guild(
        &self,
        guild_id: i64,
        name: Option<&str>,
        icon: Option<&str>,
        owner_id: Option<i64>,
    ) -> RippleResult<()> {
        let guild_name = name.unwrap_or("Unknown Server");
        self.timed(
            "ensure_guild",
            sqlx::query(
                r#"
                INSERT INTO guilds (id, name, icon, owner_id, bot_present)
                VALUES ($1, $2, $3, $4, TRUE)
                ON CONFLICT (id) DO UPDATE SET
                    name = CASE WHEN $2 <> 'Unknown Server' THEN $2 ELSE guilds.name END,
                    icon = COALESCE($3, guilds.icon),
                    owner_id = COALESCE($4, guilds.owner_id),
                    bot_present = TRUE,
                    updated_at = NOW()
                "#,
            )
            .bind(guild_id)
            .bind(guild_name)
            .bind(icon)
            .bind(owner_id)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    /// Idempotent user upsert required before dependent writes.
    pub async fn ensure_user(
        &self,
        user_id: i64,
        username: &str,
        global_name: Option<&str>,
        avatar: Option<&str>,
    ) -> RippleResult<()> {
        self.timed(
            "ensure_user",
            sqlx::query(
                r#"
                INSERT INTO users (id, username, global_name, avatar)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (id) DO UPDATE SET
                    username = $2,
                    global_name = COALESCE($3, users.global_name),
                    avatar = COALESCE($4, users.avatar),
                    updated_at = NOW()
                "#,
            )
            .bind(user_id)
            .bind(username)
            .bind(global_name)
            .bind(avatar)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn get_user(&self, user_id: i64) -> RippleResult<Option<UserRow>> {
        self.timed(
            "get_user",
            sqlx::query_as::<_, UserRow>("SELECT * FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_optional(self.pool()),
        )
        .await
    }

    pub async fn set_user_no_prefix(&self, user_id: i64, enabled: bool) -> RippleResult<()> {
        self.ensure_user(user_id, "unknown", None, None).await?;
        self.timed(
            "set_user_no_prefix",
            sqlx::query(
                "UPDATE users SET no_prefix_authorized = $2, updated_at = NOW() WHERE id = $1",
            )
            .bind(user_id)
            .bind(enabled)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn is_user_no_prefix_authorized(&self, user_id: i64) -> RippleResult<bool> {
        let row = self
            .timed(
                "is_user_no_prefix_authorized",
                sqlx::query_scalar::<_, bool>(
                    "SELECT no_prefix_authorized FROM users WHERE id = $1",
                )
                .bind(user_id)
                .fetch_optional(self.pool()),
            )
            .await?;
        Ok(row.unwrap_or(false))
    }

    pub async fn get_guild_config_dto(&self, guild_id: i64) -> RippleResult<GuildConfigDto> {
        self.ensure_guild(guild_id, None, None, None).await?;
        let cfg = self
            .timed(
                "get_guild_config",
                sqlx::query_as::<_, GuildConfigRow>(
                    r#"
                    INSERT INTO guild_configs (guild_id)
                    VALUES ($1)
                    ON CONFLICT (guild_id) DO UPDATE SET guild_id = EXCLUDED.guild_id
                    RETURNING *
                    "#,
                )
                .bind(guild_id)
                .fetch_one(self.pool()),
            )
            .await?;

        let dj_roles = self.get_dj_roles(guild_id).await?;
        Ok(GuildConfigDto {
            guild_id: cfg.guild_id.to_string(),
            prefix: cfg.prefix,
            no_prefix_enabled: cfg.no_prefix_enabled,
            default_volume: cfg.default_volume.clamp(0, 150) as u8,
            autoplay_enabled: cfg.autoplay_enabled,
            stay_247: cfg.stay_247,
            dj_mode: cfg.dj_mode,
            vote_skip_enabled: cfg.vote_skip_enabled,
            vote_skip_ratio: cfg.vote_skip_ratio,
            music_channel_id: cfg.music_channel_id.map(|id| id.to_string()),
            allowed_channel_ids: cfg
                .allowed_channel_ids
                .into_iter()
                .map(|id| id.to_string())
                .collect(),
            dj_role_ids: dj_roles.into_iter().map(|r| r.to_string()).collect(),
            max_queue_size: cfg.max_queue_size as u32,
            updated_at: cfg.updated_at,
        })
    }

    /// Persist a validated prefix (`None` = reset to default, `Some("")` = intentionally empty).
    pub async fn set_guild_prefix(
        &self,
        guild_id: i64,
        prefix: Option<&str>,
    ) -> RippleResult<GuildConfigDto> {
        self.ensure_guild(guild_id, None, None, None).await?;
        self.timed(
            "set_guild_prefix",
            sqlx::query(
                r#"
                INSERT INTO guild_configs (guild_id, prefix)
                VALUES ($1, $2)
                ON CONFLICT (guild_id) DO UPDATE SET prefix = $2, updated_at = NOW()
                "#,
            )
            .bind(guild_id)
            .bind(prefix)
            .execute(self.pool()),
        )
        .await?;
        self.get_guild_config_dto(guild_id).await
    }

    pub async fn update_guild_settings(
        &self,
        guild_id: i64,
        req: &ripple_types::UpdateGuildConfigRequest,
    ) -> RippleResult<GuildConfigDto> {
        self.ensure_guild(guild_id, None, None, None).await?;
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| map_db_err("begin tx update_guild_settings", e))?;

        sqlx::query("INSERT INTO guild_configs (guild_id) VALUES ($1) ON CONFLICT DO NOTHING")
            .bind(guild_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err("ensure guild_config row", e))?;

        if req.reset_prefix == Some(true) {
            sqlx::query("UPDATE guild_configs SET prefix = NULL WHERE guild_id = $1")
                .bind(guild_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("reset prefix", e))?;
        } else if let Some(prefix) = &req.prefix {
            sqlx::query("UPDATE guild_configs SET prefix = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(prefix.as_str())
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update prefix", e))?;
        }

        if let Some(v) = req.no_prefix_enabled {
            sqlx::query("UPDATE guild_configs SET no_prefix_enabled = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(v)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update no_prefix_enabled", e))?;
        }
        if let Some(v) = req.default_volume {
            sqlx::query("UPDATE guild_configs SET default_volume = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind((v as i16).clamp(0, 150))
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update default_volume", e))?;
        }
        if let Some(v) = req.autoplay_enabled {
            sqlx::query("UPDATE guild_configs SET autoplay_enabled = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(v)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update autoplay_enabled", e))?;
        }
        if let Some(v) = req.stay_247 {
            sqlx::query("UPDATE guild_configs SET stay_247 = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(v)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update stay_247", e))?;
        }
        if let Some(v) = req.dj_mode {
            sqlx::query("UPDATE guild_configs SET dj_mode = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(v)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update dj_mode", e))?;
        }
        if let Some(v) = req.vote_skip_enabled {
            sqlx::query("UPDATE guild_configs SET vote_skip_enabled = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(v)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update vote_skip_enabled", e))?;
        }
        if let Some(v) = req.vote_skip_ratio {
            sqlx::query("UPDATE guild_configs SET vote_skip_ratio = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(v.clamp(0.1, 1.0))
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update vote_skip_ratio", e))?;
        }
        if let Some(ch) = &req.music_channel_id {
            let parsed = if ch.is_empty() {
                None
            } else {
                Some(ch.parse::<i64>().map_err(|_| {
                    RippleError::Validation("Invalid music_channel_id snowflake".to_owned())
                })?)
            };
            sqlx::query("UPDATE guild_configs SET music_channel_id = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(parsed)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update music_channel_id", e))?;
        }
        if let Some(channels) = &req.allowed_channel_ids {
            let parsed: Vec<i64> = channels
                .iter()
                .filter_map(|c| c.parse::<i64>().ok())
                .collect();
            sqlx::query("UPDATE guild_configs SET allowed_channel_ids = $2 WHERE guild_id = $1")
                .bind(guild_id)
                .bind(parsed)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("update allowed_channel_ids", e))?;
        }
        if let Some(roles) = &req.dj_role_ids {
            sqlx::query("DELETE FROM dj_roles WHERE guild_id = $1")
                .bind(guild_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("clear dj_roles", e))?;
            for r in roles {
                if let Ok(role_id) = r.parse::<i64>() {
                    sqlx::query(
                        "INSERT INTO dj_roles (guild_id, role_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
                    )
                    .bind(guild_id)
                    .bind(role_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| map_db_err("insert dj_role", e))?;
                }
            }
        }

        tx.commit()
            .await
            .map_err(|e| map_db_err("commit tx update_guild_settings", e))?;
        self.get_guild_config_dto(guild_id).await
    }

    pub async fn get_dj_roles(&self, guild_id: i64) -> RippleResult<Vec<i64>> {
        self.timed(
            "get_dj_roles",
            sqlx::query_scalar::<_, i64>("SELECT role_id FROM dj_roles WHERE guild_id = $1")
                .bind(guild_id)
                .fetch_all(self.pool()),
        )
        .await
    }

    pub async fn add_dj_role(
        &self,
        guild_id: i64,
        role_id: i64,
        added_by: i64,
    ) -> RippleResult<()> {
        self.ensure_guild(guild_id, None, None, None).await?;
        self.ensure_user(added_by, "unknown", None, None).await?;
        self.timed(
            "add_dj_role",
            sqlx::query(
                "INSERT INTO dj_roles (guild_id, role_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(guild_id)
            .bind(role_id)
            .bind(added_by)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn remove_dj_role(&self, guild_id: i64, role_id: i64) -> RippleResult<()> {
        self.timed(
            "remove_dj_role",
            sqlx::query("DELETE FROM dj_roles WHERE guild_id = $1 AND role_id = $2")
                .bind(guild_id)
                .bind(role_id)
                .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn upsert_guild_permission(
        &self,
        guild_id: i64,
        target_type: &str,
        target_id: i64,
        command_name: &str,
        effect: &str,
        created_by: i64,
    ) -> RippleResult<()> {
        self.ensure_guild(guild_id, None, None, None).await?;
        self.ensure_user(created_by, "unknown", None, None).await?;
        self.timed(
            "upsert_guild_permission",
            sqlx::query(
                r#"
                INSERT INTO guild_permissions (guild_id, target_type, target_id, command_name, effect, created_by)
                VALUES ($1, $2, $3, $4, $5, $6)
                ON CONFLICT (guild_id, target_type, target_id, command_name)
                DO UPDATE SET effect = $5, created_by = $6
                "#,
            )
            .bind(guild_id)
            .bind(target_type)
            .bind(target_id)
            .bind(command_name)
            .bind(effect)
            .bind(created_by)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn list_guild_permissions(
        &self,
        guild_id: i64,
    ) -> RippleResult<Vec<GuildPermissionRow>> {
        self.timed(
            "list_guild_permissions",
            sqlx::query_as::<_, GuildPermissionRow>(
                "SELECT * FROM guild_permissions WHERE guild_id = $1 ORDER BY command_name, created_at",
            )
            .bind(guild_id)
            .fetch_all(self.pool()),
        )
        .await
    }

    // --- Control Panel ---

    pub async fn upsert_control_panel(
        &self,
        guild_id: i64,
        channel_id: i64,
        message_id: i64,
        panel_version: &str,
    ) -> RippleResult<()> {
        self.upsert_control_panel_full(guild_id, channel_id, message_id, panel_version, None)
            .await
            .map(|_| ())
    }

    pub async fn upsert_control_panel_full(
        &self,
        guild_id: i64,
        channel_id: i64,
        message_id: i64,
        panel_version: &str,
        player_session_id: Option<&str>,
    ) -> RippleResult<i64> {
        self.ensure_guild(guild_id, None, None, None).await?;
        self.timed(
            "upsert_control_panel_full",
            sqlx::query_scalar::<_, i64>(
                r#"
                INSERT INTO control_panels (guild_id, channel_id, message_id, panel_version, revision, player_session_id, enabled)
                VALUES ($1, $2, $3, $4, 1, $5, TRUE)
                ON CONFLICT (guild_id) DO UPDATE SET
                    channel_id = $2,
                    message_id = $3,
                    panel_version = $4,
                    revision = control_panels.revision + 1,
                    player_session_id = COALESCE($5, control_panels.player_session_id),
                    updated_at = NOW()
                RETURNING revision
                "#,
            )
            .bind(guild_id)
            .bind(channel_id)
            .bind(message_id)
            .bind(panel_version)
            .bind(player_session_id)
            .fetch_one(self.pool()),
        )
        .await
    }

    pub async fn set_control_panel_enabled(
        &self,
        guild_id: i64,
        enabled: bool,
    ) -> RippleResult<()> {
        self.ensure_guild(guild_id, None, None, None).await?;
        self.timed(
            "set_control_panel_enabled",
            sqlx::query(
                r#"
                INSERT INTO control_panels (guild_id, channel_id, message_id, panel_version, enabled)
                VALUES ($1, 0, 0, 'v1', $2)
                ON CONFLICT (guild_id) DO UPDATE SET enabled = $2, updated_at = NOW()
                "#,
            )
            .bind(guild_id)
            .bind(enabled)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn set_control_panel_auto_reposition(
        &self,
        guild_id: i64,
        auto_reposition: bool,
    ) -> RippleResult<()> {
        self.ensure_guild(guild_id, None, None, None).await?;
        self.timed(
            "set_control_panel_auto_reposition",
            sqlx::query(
                r#"
                INSERT INTO control_panels (guild_id, channel_id, message_id, panel_version, auto_reposition)
                VALUES ($1, 0, 0, 'v1', $2)
                ON CONFLICT (guild_id) DO UPDATE SET auto_reposition = $2, updated_at = NOW()
                "#,
            )
            .bind(guild_id)
            .bind(auto_reposition)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn get_control_panel(&self, guild_id: i64) -> RippleResult<Option<ControlPanelRow>> {
        self.timed(
            "get_control_panel",
            sqlx::query_as::<_, ControlPanelRow>(
                "SELECT * FROM control_panels WHERE guild_id = $1",
            )
            .bind(guild_id)
            .fetch_optional(self.pool()),
        )
        .await
    }

    pub async fn delete_control_panel(&self, guild_id: i64) -> RippleResult<()> {
        self.timed(
            "delete_control_panel",
            sqlx::query("DELETE FROM control_panels WHERE guild_id = $1")
                .bind(guild_id)
                .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    // --- Playlists ---

    pub async fn create_playlist(
        &self,
        owner_id: i64,
        name: &str,
        description: Option<&str>,
        is_public: bool,
    ) -> RippleResult<PlaylistRow> {
        self.ensure_user(owner_id, "unknown", None, None).await?;
        let share_code = is_public.then(generate_share_code);
        self.timed(
            "create_playlist",
            sqlx::query_as::<_, PlaylistRow>(
                r#"
                INSERT INTO playlists (owner_id, name, description, is_public, share_code)
                VALUES ($1, $2, $3, $4, $5)
                RETURNING id, owner_id, name, description, is_public, share_code,
                          0::bigint AS track_count, created_at, updated_at
                "#,
            )
            .bind(owner_id)
            .bind(name.trim())
            .bind(description)
            .bind(is_public)
            .bind(share_code)
            .fetch_one(self.pool()),
        )
        .await
    }

    pub async fn list_user_playlists(&self, owner_id: i64) -> RippleResult<Vec<PlaylistRow>> {
        self.timed(
            "list_user_playlists",
            sqlx::query_as::<_, PlaylistRow>(
                r#"
                SELECT p.id, p.owner_id, p.name, p.description, p.is_public, p.share_code,
                       COUNT(pt.id)::bigint AS track_count, p.created_at, p.updated_at
                FROM playlists p
                LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
                WHERE p.owner_id = $1
                GROUP BY p.id
                ORDER BY p.updated_at DESC
                LIMIT 100
                "#,
            )
            .bind(owner_id)
            .fetch_all(self.pool()),
        )
        .await
    }

    pub async fn get_playlist_by_name(
        &self,
        owner_id: i64,
        name: &str,
    ) -> RippleResult<Option<PlaylistRow>> {
        self.timed(
            "get_playlist_by_name",
            sqlx::query_as::<_, PlaylistRow>(
                r#"
                SELECT p.id, p.owner_id, p.name, p.description, p.is_public, p.share_code,
                       COUNT(pt.id)::bigint AS track_count, p.created_at, p.updated_at
                FROM playlists p
                LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
                WHERE p.owner_id = $1 AND LOWER(p.name) = LOWER($2)
                GROUP BY p.id
                "#,
            )
            .bind(owner_id)
            .bind(name.trim())
            .fetch_optional(self.pool()),
        )
        .await
    }

    pub async fn get_playlist_by_share_code(
        &self,
        code: &str,
    ) -> RippleResult<Option<PlaylistRow>> {
        self.timed(
            "get_playlist_by_share_code",
            sqlx::query_as::<_, PlaylistRow>(
                r#"
                SELECT p.id, p.owner_id, p.name, p.description, p.is_public, p.share_code,
                       COUNT(pt.id)::bigint AS track_count, p.created_at, p.updated_at
                FROM playlists p
                LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
                WHERE p.share_code = $1 AND p.is_public = TRUE
                GROUP BY p.id
                "#,
            )
            .bind(code.trim())
            .fetch_optional(self.pool()),
        )
        .await
    }

    pub async fn get_playlist_tracks(
        &self,
        playlist_id: Uuid,
    ) -> RippleResult<Vec<PlaylistTrackRow>> {
        self.timed(
            "get_playlist_tracks",
            sqlx::query_as::<_, PlaylistTrackRow>(
                "SELECT * FROM playlist_tracks WHERE playlist_id = $1 ORDER BY position ASC LIMIT 500",
            )
            .bind(playlist_id)
            .fetch_all(self.pool()),
        )
        .await
    }

    pub async fn add_track_to_playlist(
        &self,
        playlist_id: Uuid,
        track: &TrackInfo,
        added_by: i64,
    ) -> RippleResult<PlaylistTrackRow> {
        self.ensure_user(added_by, "unknown", None, None).await?;
        let next_pos = self
            .timed(
                "next_playlist_pos",
                sqlx::query_scalar::<_, Option<i32>>(
                    "SELECT MAX(position) + 1 FROM playlist_tracks WHERE playlist_id = $1",
                )
                .bind(playlist_id)
                .fetch_one(self.pool()),
            )
            .await?
            .unwrap_or(0);

        self.timed(
            "add_track_to_playlist",
            sqlx::query_as::<_, PlaylistTrackRow>(
                r#"
                INSERT INTO playlist_tracks
                    (playlist_id, position, track_identifier, encoded, title, author, length_ms, uri, artwork_url, source, added_by)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
                RETURNING *
                "#,
            )
            .bind(playlist_id)
            .bind(next_pos)
            .bind(&track.identifier)
            .bind(&track.encoded)
            .bind(&track.title)
            .bind(&track.author)
            .bind(track.length_ms as i64)
            .bind(&track.uri)
            .bind(&track.artwork_url)
            .bind(track.source.display_name())
            .bind(added_by)
            .fetch_one(self.pool()),
        )
        .await
    }

    pub async fn remove_playlist_track_by_pos(
        &self,
        playlist_id: Uuid,
        position: i32,
    ) -> RippleResult<bool> {
        let mut tx = self
            .pool()
            .begin()
            .await
            .map_err(|e| map_db_err("begin tx remove_playlist_track", e))?;
        let deleted =
            sqlx::query("DELETE FROM playlist_tracks WHERE playlist_id = $1 AND position = $2")
                .bind(playlist_id)
                .bind(position)
                .execute(&mut *tx)
                .await
                .map_err(|e| map_db_err("delete playlist track", e))?
                .rows_affected();

        if deleted > 0 {
            sqlx::query(
                "UPDATE playlist_tracks SET position = position - 1 WHERE playlist_id = $1 AND position > $2",
            )
            .bind(playlist_id)
            .bind(position)
            .execute(&mut *tx)
            .await
            .map_err(|e| map_db_err("reindex playlist tracks", e))?;
        }
        tx.commit()
            .await
            .map_err(|e| map_db_err("commit tx remove_playlist_track", e))?;
        Ok(deleted > 0)
    }

    pub async fn share_playlist(&self, owner_id: i64, playlist_id: Uuid) -> RippleResult<String> {
        let code = generate_share_code();
        let row = self
            .timed(
                "share_playlist",
                sqlx::query_scalar::<_, String>(
                    r#"
                    UPDATE playlists
                    SET is_public = TRUE,
                        share_code = COALESCE(share_code, $3),
                        updated_at = NOW()
                    WHERE id = $1 AND owner_id = $2
                    RETURNING share_code
                    "#,
                )
                .bind(playlist_id)
                .bind(owner_id)
                .bind(code)
                .fetch_optional(self.pool()),
            )
            .await?;
        row.ok_or_else(|| RippleError::NotFound("Playlist not found or access denied".to_owned()))
    }

    pub async fn delete_playlist(&self, owner_id: i64, playlist_id: Uuid) -> RippleResult<bool> {
        let affected = self
            .timed(
                "delete_playlist",
                sqlx::query("DELETE FROM playlists WHERE id = $1 AND owner_id = $2")
                    .bind(playlist_id)
                    .bind(owner_id)
                    .execute(self.pool()),
            )
            .await?
            .rows_affected();
        Ok(affected > 0)
    }

    // --- Favorites ---

    pub async fn add_favorite(&self, user_id: i64, track: &TrackInfo) -> RippleResult<bool> {
        self.ensure_user(user_id, "unknown", None, None).await?;
        let affected = self
            .timed(
                "add_favorite",
                sqlx::query(
                    r#"
                    INSERT INTO favorite_tracks
                        (user_id, track_identifier, encoded, title, author, length_ms, uri, artwork_url, source)
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                    ON CONFLICT (user_id, track_identifier, source) DO NOTHING
                    "#,
                )
                .bind(user_id)
                .bind(&track.identifier)
                .bind(&track.encoded)
                .bind(&track.title)
                .bind(&track.author)
                .bind(track.length_ms as i64)
                .bind(&track.uri)
                .bind(&track.artwork_url)
                .bind(track.source.display_name())
                .execute(self.pool()),
            )
            .await?
            .rows_affected();
        Ok(affected > 0)
    }

    pub async fn list_favorites(
        &self,
        user_id: i64,
        limit: i64,
        offset: i64,
    ) -> RippleResult<Vec<FavoriteTrackRow>> {
        self.timed(
            "list_favorites",
            sqlx::query_as::<_, FavoriteTrackRow>(
                "SELECT * FROM favorite_tracks WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3",
            )
            .bind(user_id)
            .bind(limit.clamp(1, 100))
            .bind(offset.max(0))
            .fetch_all(self.pool()),
        )
        .await
    }

    pub async fn remove_favorite(&self, user_id: i64, favorite_id: Uuid) -> RippleResult<bool> {
        let affected = self
            .timed(
                "remove_favorite",
                sqlx::query("DELETE FROM favorite_tracks WHERE id = $1 AND user_id = $2")
                    .bind(favorite_id)
                    .bind(user_id)
                    .execute(self.pool()),
            )
            .await?
            .rows_affected();
        Ok(affected > 0)
    }

    // --- History & Stats ---

    pub async fn record_history(
        &self,
        user_id: i64,
        guild_id: i64,
        track: &TrackInfo,
    ) -> RippleResult<()> {
        self.ensure_user(user_id, &track.requester_name, None, None)
            .await?;
        self.ensure_guild(guild_id, None, None, None).await?;
        self.timed(
            "record_history",
            sqlx::query(
                r#"
                INSERT INTO listening_history
                    (user_id, guild_id, track_identifier, title, author, length_ms, uri, artwork_url, source)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                "#,
            )
            .bind(user_id)
            .bind(guild_id)
            .bind(&track.identifier)
            .bind(&track.title)
            .bind(&track.author)
            .bind(track.length_ms as i64)
            .bind(&track.uri)
            .bind(&track.artwork_url)
            .bind(track.source.display_name())
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn list_history(
        &self,
        user_id: i64,
        limit: i64,
        offset: i64,
    ) -> RippleResult<Vec<ListeningHistoryRow>> {
        self.timed(
            "list_history",
            sqlx::query_as::<_, ListeningHistoryRow>(
                "SELECT * FROM listening_history WHERE user_id = $1 ORDER BY played_at DESC LIMIT $2 OFFSET $3",
            )
            .bind(user_id)
            .bind(limit.clamp(1, 100))
            .bind(offset.max(0))
            .fetch_all(self.pool()),
        )
        .await
    }

    pub async fn get_user_stats(&self, user_id: i64) -> RippleResult<UserStatsDto> {
        let (total_tracks_played, total_listen_time_ms): (i64, i64) = self
            .timed(
                "user_stats_totals",
                sqlx::query_as(
                    "SELECT COUNT(*)::bigint, COALESCE(SUM(length_ms), 0)::bigint FROM listening_history WHERE user_id = $1",
                )
                .bind(user_id)
                .fetch_one(self.pool()),
            )
            .await?;

        let favorite_count: i64 = self
            .timed(
                "user_stats_favorites",
                sqlx::query_scalar(
                    "SELECT COUNT(*)::bigint FROM favorite_tracks WHERE user_id = $1",
                )
                .bind(user_id)
                .fetch_one(self.pool()),
            )
            .await?;

        let playlist_count: i64 = self
            .timed(
                "user_stats_playlists",
                sqlx::query_scalar("SELECT COUNT(*)::bigint FROM playlists WHERE owner_id = $1")
                    .bind(user_id)
                    .fetch_one(self.pool()),
            )
            .await?;

        let top_rows: Vec<(String, i64)> = self
            .timed(
                "user_stats_top_artists",
                sqlx::query_as(
                    r#"
                    SELECT author, COUNT(*)::bigint AS play_count
                    FROM listening_history
                    WHERE user_id = $1
                    GROUP BY author
                    ORDER BY play_count DESC
                    LIMIT 5
                    "#,
                )
                .bind(user_id)
                .fetch_all(self.pool()),
            )
            .await?;

        Ok(UserStatsDto {
            total_tracks_played,
            total_listen_time_ms,
            favorite_count,
            playlist_count,
            top_artists: top_rows
                .into_iter()
                .map(|(artist, play_count)| ArtistStatDto { artist, play_count })
                .collect(),
        })
    }

    // --- Queue Persistence ---

    pub async fn save_player_snapshot(&self, snapshot: &PlayerSnapshot) -> RippleResult<()> {
        let guild_id: i64 = snapshot
            .guild_id
            .parse()
            .map_err(|_| RippleError::Validation("Invalid guild_id".to_owned()))?;
        self.ensure_guild(guild_id, None, None, None).await?;
        let vc_id = snapshot
            .voice_channel_id
            .as_deref()
            .and_then(|s| s.parse::<i64>().ok());
        let tc_id = snapshot
            .text_channel_id
            .as_deref()
            .and_then(|s| s.parse::<i64>().ok());
        let current_json = snapshot
            .current
            .as_ref()
            .and_then(|t| serde_json::to_value(t).ok());
        let queue_json =
            serde_json::to_value(&snapshot.queue).unwrap_or_else(|_| serde_json::json!([]));
        let filters_json =
            serde_json::to_value(&snapshot.filters).unwrap_or_else(|_| serde_json::json!({}));
        let loop_str = match snapshot.loop_mode {
            LoopMode::Off => "off",
            LoopMode::Track => "track",
            LoopMode::Queue => "queue",
        };

        self.timed(
            "save_player_snapshot",
            sqlx::query(
                r#"
                INSERT INTO queue_persistence
                    (guild_id, voice_channel_id, text_channel_id, current_track, queue_tracks,
                     position_ms, volume, loop_mode, autoplay, stay_247, paused, filters, revision)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
                ON CONFLICT (guild_id) DO UPDATE SET
                    voice_channel_id = $2,
                    text_channel_id = $3,
                    current_track = $4,
                    queue_tracks = $5,
                    position_ms = $6,
                    volume = $7,
                    loop_mode = $8,
                    autoplay = $9,
                    stay_247 = $10,
                    paused = $11,
                    filters = $12,
                    revision = $13,
                    updated_at = NOW()
                "#,
            )
            .bind(guild_id)
            .bind(vc_id)
            .bind(tc_id)
            .bind(current_json)
            .bind(queue_json)
            .bind(snapshot.position_ms as i64)
            .bind(snapshot.volume as i16)
            .bind(loop_str)
            .bind(snapshot.autoplay)
            .bind(snapshot.stay_247)
            .bind(snapshot.paused)
            .bind(filters_json)
            .bind(snapshot.revision as i64)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn load_queue_persistence(
        &self,
        guild_id: i64,
    ) -> RippleResult<Option<QueuePersistenceRow>> {
        self.timed(
            "load_queue_persistence",
            sqlx::query_as::<_, QueuePersistenceRow>(
                "SELECT * FROM queue_persistence WHERE guild_id = $1",
            )
            .bind(guild_id)
            .fetch_optional(self.pool()),
        )
        .await
    }

    // --- Audit Logs ---

    pub async fn insert_audit_log(
        &self,
        guild_id: Option<i64>,
        actor_id: i64,
        action: &str,
        source: &str,
        target: Option<&str>,
        metadata: serde_json::Value,
        request_id: Option<&str>,
    ) -> RippleResult<()> {
        if let Some(gid) = guild_id {
            self.ensure_guild(gid, None, None, None).await?;
        }
        self.timed(
            "insert_audit_log",
            sqlx::query(
                r#"
                INSERT INTO audit_logs (guild_id, actor_id, action, source, target, metadata, request_id)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                "#,
            )
            .bind(guild_id)
            .bind(actor_id)
            .bind(action)
            .bind(source)
            .bind(target)
            .bind(metadata)
            .bind(request_id)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn list_audit_logs(
        &self,
        guild_id: Option<i64>,
        limit: i64,
        offset: i64,
    ) -> RippleResult<Vec<AuditLogRow>> {
        match guild_id {
            Some(gid) => {
                self.timed(
                    "list_audit_logs_guild",
                    sqlx::query_as::<_, AuditLogRow>(
                        "SELECT * FROM audit_logs WHERE guild_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3",
                    )
                    .bind(gid)
                    .bind(limit.clamp(1, 100))
                    .bind(offset.max(0))
                    .fetch_all(self.pool()),
                )
                .await
            }
            None => {
                self.timed(
                    "list_audit_logs_all",
                    sqlx::query_as::<_, AuditLogRow>(
                        "SELECT * FROM audit_logs ORDER BY created_at DESC LIMIT $1 OFFSET $2",
                    )
                    .bind(limit.clamp(1, 100))
                    .bind(offset.max(0))
                    .fetch_all(self.pool()),
                )
                .await
            }
        }
    }

    // --- Blacklist ---

    pub async fn is_blacklisted(&self, target_type: &str, target_id: i64) -> RippleResult<bool> {
        let found = self
            .timed(
                "is_blacklisted",
                sqlx::query_scalar::<_, i32>(
                    r#"
                    SELECT 1 FROM blacklists
                    WHERE target_type = $1 AND target_id = $2
                      AND (expires_at IS NULL OR expires_at > NOW())
                    LIMIT 1
                    "#,
                )
                .bind(target_type)
                .bind(target_id)
                .fetch_optional(self.pool()),
            )
            .await?;
        Ok(found.is_some())
    }

    pub async fn add_blacklist(
        &self,
        target_type: &str,
        target_id: i64,
        reason: &str,
        created_by: i64,
        expires_at: Option<DateTime<Utc>>,
    ) -> RippleResult<()> {
        self.timed(
            "add_blacklist",
            sqlx::query(
                r#"
                INSERT INTO blacklists (target_type, target_id, reason, created_by, expires_at)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (target_type, target_id) DO UPDATE SET
                    reason = $3,
                    created_by = $4,
                    expires_at = $5,
                    created_at = NOW()
                "#,
            )
            .bind(target_type)
            .bind(target_id)
            .bind(reason)
            .bind(created_by)
            .bind(expires_at)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    pub async fn remove_blacklist(&self, target_type: &str, target_id: i64) -> RippleResult<bool> {
        let affected = self
            .timed(
                "remove_blacklist",
                sqlx::query("DELETE FROM blacklists WHERE target_type = $1 AND target_id = $2")
                    .bind(target_type)
                    .bind(target_id)
                    .execute(self.pool()),
            )
            .await?
            .rows_affected();
        Ok(affected > 0)
    }

    // --- Sessions ---

    pub async fn create_session(
        &self,
        user_id: i64,
        refresh_token_hash: &str,
        user_agent: Option<&str>,
        ip_address: Option<&str>,
        expires_at: DateTime<Utc>,
    ) -> RippleResult<UserSessionRow> {
        self.ensure_user(user_id, "unknown", None, None).await?;
        self.timed(
            "create_session",
            sqlx::query_as::<_, UserSessionRow>(
                r#"
                INSERT INTO user_sessions (user_id, refresh_token_hash, user_agent, ip_address, expires_at)
                VALUES ($1, $2, $3, $4, $5)
                RETURNING id, user_id, refresh_token_hash, user_agent, ip_address,
                          expires_at, revoked_at, created_at, last_used_at
                "#,
            )
            .bind(user_id)
            .bind(refresh_token_hash)
            .bind(user_agent)
            .bind(ip_address)
            .bind(expires_at)
            .fetch_one(self.pool()),
        )
        .await
    }

    pub async fn get_active_session_by_hash(
        &self,
        refresh_token_hash: &str,
    ) -> RippleResult<Option<UserSessionRow>> {
        self.timed(
            "get_active_session_by_hash",
            sqlx::query_as::<_, UserSessionRow>(
                r#"
                SELECT id, user_id, refresh_token_hash, user_agent, ip_address,
                       expires_at, revoked_at, created_at, last_used_at
                FROM user_sessions
                WHERE refresh_token_hash = $1 AND revoked_at IS NULL AND expires_at > NOW()
                "#,
            )
            .bind(refresh_token_hash)
            .fetch_optional(self.pool()),
        )
        .await
    }

    pub async fn revoke_session(&self, session_id: Uuid) -> RippleResult<()> {
        self.timed(
            "revoke_session",
            sqlx::query("UPDATE user_sessions SET revoked_at = NOW() WHERE id = $1")
                .bind(session_id)
                .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    // --- Guild Ownership (DB fallback fencing) ---

    pub async fn acquire_guild_ownership_db(
        &self,
        guild_id: i64,
        instance_id: &str,
        lease_secs: i64,
    ) -> RippleResult<Option<i64>> {
        self.ensure_guild(guild_id, None, None, None).await?;
        let token = self
            .timed(
                "acquire_guild_ownership_db",
                sqlx::query_scalar::<_, i64>(
                    r#"
                    INSERT INTO guild_ownership (guild_id, owner_instance_id, fencing_token, lease_expires_at)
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
                    RETURNING fencing_token
                    "#,
                )
                .bind(guild_id)
                .bind(instance_id)
                .bind(lease_secs)
                .fetch_optional(self.pool()),
            )
            .await?;
        Ok(token)
    }

    // --- System State (Maintenance mode) ---

    pub async fn get_maintenance_mode(&self) -> RippleResult<bool> {
        let val = self
            .timed(
                "get_maintenance_mode",
                sqlx::query_scalar::<_, serde_json::Value>(
                    "SELECT value FROM system_state WHERE key = 'maintenance_mode'",
                )
                .fetch_optional(self.pool()),
            )
            .await?;
        Ok(val
            .and_then(|v| v.get("enabled").and_then(|b| b.as_bool()))
            .unwrap_or(false))
    }

    pub async fn set_maintenance_mode(
        &self,
        enabled: bool,
        reason: Option<&str>,
        updated_by: i64,
    ) -> RippleResult<()> {
        let payload = serde_json::json!({
            "enabled": enabled,
            "reason": reason.unwrap_or("Scheduled maintenance"),
        });
        self.timed(
            "set_maintenance_mode",
            sqlx::query(
                r#"
                INSERT INTO system_state (key, value, updated_by, updated_at)
                VALUES ('maintenance_mode', $1, $2, NOW())
                ON CONFLICT (key) DO UPDATE SET value = $1, updated_by = $2, updated_at = NOW()
                "#,
            )
            .bind(payload)
            .bind(updated_by)
            .execute(self.pool()),
        )
        .await?;
        Ok(())
    }

    // --- Retention cleanup (executed by ripple-worker) ---

    pub async fn run_retention_cleanup(&self) -> RippleResult<(u64, u64, u64)> {
        let history_deleted = self
            .timed(
                "cleanup_history",
                sqlx::query(
                    "DELETE FROM listening_history WHERE played_at < NOW() - INTERVAL '180 days'",
                )
                .execute(self.pool()),
            )
            .await?
            .rows_affected();

        let audit_deleted = self
            .timed(
                "cleanup_audit_logs",
                sqlx::query("DELETE FROM audit_logs WHERE created_at < NOW() - INTERVAL '90 days'")
                    .execute(self.pool()),
            )
            .await?
            .rows_affected();

        let sessions_deleted = self
            .timed(
                "cleanup_sessions",
                sqlx::query(
                    "DELETE FROM user_sessions WHERE expires_at < NOW() OR revoked_at < NOW() - INTERVAL '7 days'",
                )
                .execute(self.pool()),
            )
            .await?
            .rows_affected();

        Ok((history_deleted, audit_deleted, sessions_deleted))
    }
}

fn generate_share_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut rng = rand::thread_rng();
    (0..8)
        .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
        .collect()
}
