//! Shared application context wiring Ripple's database, cache, IPC, audio engine,
//! Spotify metadata client, authorized lyrics provider, and distributed coordination.

pub mod entitlements;
pub mod panel;
pub mod stats;

pub use entitlements::*;
pub use panel::*;
pub use stats::*;

use chrono::Utc;
use ripple_audio::{
    extract_spotify_track_id, AuthorizedLyricsClient, LavalinkNodePool, PlayerActorCommand,
    PlayerManager, SpotifyMetadataClient, TrackLoadResult,
};
use ripple_cache::RippleCache;
use ripple_config::AppConfig;
use ripple_database::Database;
use ripple_ipc::IpcBus;
use ripple_security::validate_prefix;
use ripple_telemetry::{cache_hit_rate_percent, TelemetrySampler, METRICS};
use ripple_types::{
    BotStatsReport, CommandBreakdown, GuildConfigDto, PlaybackActionRequest, PlayerSnapshot,
    RippleError, RippleResult, TeamPublicInfo, TrackInfo, WsEventPayload,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tracing::{info, warn};

#[derive(Clone)]
pub struct RippleCore {
    pub instance_id: String,
    pub started_at: Instant,
    pub config: Arc<AppConfig>,
    pub db: Database,
    pub cache: RippleCache,
    pub ipc: IpcBus,
    pub players: PlayerManager,
    pub nodes: LavalinkNodePool,
    pub spotify: Option<SpotifyMetadataClient>,
    pub lyrics: Option<AuthorizedLyricsClient>,
    pub entitlements: EntitlementService,
    pub telemetry: TelemetrySampler,
    pub shard_stats: ShardStatsRegistry,
    pub live_monitors: LiveMonitorRegistry,
    pub panel_coord: PanelCoordinator,
    maintenance: Arc<AtomicBool>,
}

impl std::fmt::Debug for RippleCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RippleCore")
            .field("instance_id", &self.instance_id)
            .field("uptime_secs", &self.uptime_secs())
            .finish()
    }
}

impl RippleCore {
    pub async fn new(config: AppConfig, instance_prefix: &str) -> RippleResult<Self> {
        let instance_id = format!(
            "{instance_prefix}-{}",
            &uuid::Uuid::now_v7().to_string()[..8]
        );
        let db = Database::connect(&config.database).await?;
        let cache = RippleCache::new(&config.redis, &instance_id).await;
        let ipc = IpcBus::new(&config.redis).await;
        let nodes = LavalinkNodePool::new(config.lavalink_nodes.clone());

        let ipc_for_listener = ipc.clone();
        let cache_for_listener = cache.clone();
        let listener = Arc::new(move |snap: PlayerSnapshot| {
            let ipc = ipc_for_listener.clone();
            let cache = cache_for_listener.clone();
            let gid_str = snap.guild_id.clone();
            let gid_u64 = gid_str.parse::<u64>().ok();
            tokio::spawn(async move {
                if let Some(gid) = gid_u64 {
                    cache.set_player_snapshot(gid, &snap).await;
                }
                ipc.publish_event(Some(gid_str), WsEventPayload::PlayerState(snap))
                    .await;
            });
        });

        let players = PlayerManager::new(nodes.clone()).with_state_listener(listener);
        let spotify = config.spotify.clone().map(SpotifyMetadataClient::new);
        let lyrics = config.lyrics.clone().map(AuthorizedLyricsClient::new);
        let initial_maint = db.get_maintenance_mode().await.unwrap_or(false);

        let config_arc = Arc::new(config);
        let entitlements = EntitlementService::new(config_arc.clone(), db.clone(), cache.clone());
        let telemetry = TelemetrySampler::new();
        telemetry.spawn_background_loop(std::time::Duration::from_secs(5));
        let shard_stats = ShardStatsRegistry::new();
        let live_monitors = LiveMonitorRegistry::new();
        let panel_coord = PanelCoordinator::new();

        Ok(Self {
            instance_id,
            started_at: Instant::now(),
            config: config_arc,
            db,
            cache,
            ipc,
            players,
            nodes,
            spotify,
            lyrics,
            entitlements,
            telemetry,
            shard_stats,
            live_monitors,
            panel_coord,
            maintenance: Arc::new(AtomicBool::new(initial_maint)),
        })
    }

    pub fn uptime_secs(&self) -> u64 {
        self.telemetry.uptime_secs()
    }

    /// Assembles a live `BotStatsReport` purely from real sampled telemetry,
    /// deduplicated Discord shard state, and authoritative command counts.
    pub async fn build_bot_stats_report(&self, commands: CommandBreakdown) -> BotStatsReport {
        let (bot_id, bot_name, bot_avatar_url) = self.shard_stats.bot_identity();
        let (
            total_guilds,
            memberships,
            total_channels,
            active_shards,
            total_shards,
            gateway_ping_ms,
            shards,
        ) = self.shard_stats.aggregate();
        let current_shard_id = shards.first().map(|s| s.shard_id + 1).unwrap_or(1);

        let db_ok = self.db.health_check().await;
        let redis_ok = self.cache.is_redis_healthy();
        let node_snaps = self.nodes.snapshots();
        let lavalink_healthy = node_snaps.iter().filter(|n| n.healthy).count();
        let system = self.telemetry.snapshot();
        let (history_cpu_samples, history_rss_mb_samples) = self.telemetry.history();

        let team = TeamPublicInfo {
            root_owner_id: self.config.public_team.root_owner_id,
            public_owner_ids: self.config.public_team.public_owner_ids.clone(),
            developer_ids: self.config.public_team.developer_ids.clone(),
        };

        BotStatsReport {
            bot_id,
            bot_name,
            bot_avatar_url,
            version: format!("v{}", env!("CARGO_PKG_VERSION")),
            cluster_topology: self.shard_stats.topology(),
            current_shard_id,
            active_shards,
            total_shards,
            total_guilds,
            memberships,
            total_channels,
            active_players: self.players.active_player_count(),
            active_workloads: self.players.active_player_count()
                + self.live_monitors.active_count(),
            commands,
            gateway_ping_ms,
            rest_latency_ms: self.telemetry.last_rest_latency_ms(),
            response_time_ms: self.telemetry.last_response_time_ms(),
            database_status: if db_ok { "Operational" } else { "Degraded" }.to_owned(),
            cache_status: if redis_ok {
                "Operational"
            } else {
                "Local Fallback"
            }
            .to_owned(),
            cache_hit_rate_percent: cache_hit_rate_percent(),
            lavalink_healthy,
            lavalink_total: node_snaps.len(),
            system,
            history_cpu_samples,
            history_rss_mb_samples,
            shards,
            team,
            sampled_at: Utc::now(),
        }
    }

    pub fn is_maintenance(&self) -> bool {
        self.maintenance.load(Ordering::Relaxed)
    }

    pub async fn set_maintenance(
        &self,
        enabled: bool,
        reason: Option<&str>,
        actor_id: u64,
    ) -> RippleResult<()> {
        self.db
            .set_maintenance_mode(enabled, reason, actor_id as i64)
            .await?;
        self.maintenance.store(enabled, Ordering::Relaxed);
        self.ipc
            .publish_event(
                None,
                WsEventPayload::ServiceStatus {
                    status: if enabled {
                        "maintenance"
                    } else {
                        "operational"
                    }
                    .to_owned(),
                    redis_available: self.cache.is_redis_healthy(),
                    database_available: self.db.health_check().await,
                    maintenance_mode: enabled,
                },
            )
            .await;
        Ok(())
    }

    /// Reads guild config through Moka -> Redis -> PostgreSQL with graceful fallback.
    pub async fn get_guild_config(&self, guild_id: u64) -> GuildConfigDto {
        if let Some(cfg) = self.cache.get_guild_config(guild_id).await {
            return cfg;
        }
        match self.db.get_guild_config_dto(guild_id as i64).await {
            Ok(cfg) => {
                self.cache.set_guild_config(guild_id, &cfg).await;
                cfg
            }
            Err(e) => {
                warn!(guild_id, error = %e, "DB unavailable fetching guild config; using safe defaults");
                GuildConfigDto {
                    guild_id: guild_id.to_string(),
                    prefix: None,
                    no_prefix_enabled: false,
                    default_volume: 80,
                    autoplay_enabled: false,
                    stay_247: false,
                    dj_mode: false,
                    vote_skip_enabled: true,
                    vote_skip_ratio: 0.5,
                    music_channel_id: None,
                    allowed_channel_ids: vec![],
                    dj_role_ids: vec![],
                    max_queue_size: 500,
                    updated_at: Utc::now(),
                }
            }
        }
    }

    /// Persists a guild prefix change, immediately updates local cache, invalidates distributed
    /// cache, and emits a config update event.
    pub async fn update_guild_prefix(
        &self,
        guild_id: u64,
        new_prefix: Option<&str>,
    ) -> RippleResult<GuildConfigDto> {
        let validated = match new_prefix {
            Some(p) => Some(validate_prefix(p)?),
            None => None,
        };
        let dto = self
            .db
            .set_guild_prefix(guild_id as i64, validated.as_deref())
            .await?;
        self.cache.invalidate_guild_config(guild_id).await;
        self.cache.set_guild_config(guild_id, &dto).await;
        self.ipc
            .publish_event(
                Some(guild_id.to_string()),
                WsEventPayload::GuildConfigUpdate(dto.clone()),
            )
            .await;
        Ok(dto)
    }

    /// Resolves a query including optional Spotify metadata-only track matching.
    pub async fn resolve_tracks(
        &self,
        query: &str,
        requester_id: &str,
        requester_name: &str,
    ) -> RippleResult<TrackLoadResult> {
        if let Some(track_id) = extract_spotify_track_id(query) {
            let Some(sp) = &self.spotify else {
                return Err(RippleError::ServiceUnavailable(
                    "Spotify metadata matching is not configured on this instance. Please search by song title or use a supported audio URL.".to_owned(),
                ));
            };
            let matched_query = sp.resolve_track_metadata_query(&track_id).await?;
            return self
                .nodes
                .load_tracks(&matched_query, requester_id, requester_name)
                .await;
        }
        self.nodes
            .load_tracks(query, requester_id, requester_name)
            .await
    }

    /// Acquires guild ownership lease (Redis primary, PostgreSQL fallback) to prevent split-brain.
    pub async fn acquire_guild_ownership(&self, guild_id: u64) -> RippleResult<u64> {
        if let Some(token) = self.cache.try_acquire_guild_lease(guild_id, 45).await {
            return Ok(token);
        }
        if !self.cache.is_redis_healthy() {
            if let Ok(Some(token)) = self
                .db
                .acquire_guild_ownership_db(guild_id as i64, &self.instance_id, 45)
                .await
            {
                return Ok(token as u64);
            }
        }
        Err(RippleError::Conflict(
            "Another Ripple instance currently owns playback for this server.".to_owned(),
        ))
    }

    /// Executes a playback action against the authoritative guild `PlayerActor`.
    pub async fn execute_playback_action(
        &self,
        guild_id: u64,
        actor_id: &str,
        actor_name: &str,
        action: PlaybackActionRequest,
    ) -> RippleResult<PlayerSnapshot> {
        let token = self.acquire_guild_ownership(guild_id).await?;
        let cfg = self.get_guild_config(guild_id).await;
        let handle = self
            .players
            .get_or_spawn(guild_id, token, cfg.default_volume);

        match action {
            PlaybackActionRequest::Play { query } => {
                let res = self.resolve_tracks(&query, actor_id, actor_name).await?;
                let tracks: Vec<TrackInfo> = match res {
                    TrackLoadResult::Track(t) => vec![t],
                    TrackLoadResult::Playlist { tracks, .. } => tracks,
                    TrackLoadResult::Search(mut list) => {
                        if list.is_empty() {
                            vec![]
                        } else {
                            vec![list.remove(0)]
                        }
                    }
                    TrackLoadResult::Empty => vec![],
                };
                if tracks.is_empty() {
                    return Err(RippleError::NotFound(
                        "No playable tracks matched that query.".to_owned(),
                    ));
                }
                let (_, snap) = handle
                    .send(|reply| PlayerActorCommand::Enqueue {
                        tracks,
                        dedup: false,
                        reply,
                    })
                    .await??;
                Ok(snap)
            }
            PlaybackActionRequest::Pause => {
                handle
                    .send(|reply| PlayerActorCommand::Pause { reply })
                    .await?
            }
            PlaybackActionRequest::Resume => {
                handle
                    .send(|reply| PlayerActorCommand::Resume { reply })
                    .await?
            }
            PlaybackActionRequest::Skip => {
                handle
                    .send(|reply| PlayerActorCommand::Skip { reply })
                    .await?
            }
            PlaybackActionRequest::Previous => {
                handle
                    .send(|reply| PlayerActorCommand::Previous { reply })
                    .await?
            }
            PlaybackActionRequest::Stop => {
                handle
                    .send(|reply| PlayerActorCommand::Stop {
                        disconnect: true,
                        reply,
                    })
                    .await?
            }
            PlaybackActionRequest::Replay => {
                handle
                    .send(|reply| PlayerActorCommand::Replay { reply })
                    .await?
            }
            PlaybackActionRequest::Shuffle => {
                handle
                    .send(|reply| PlayerActorCommand::Shuffle { reply })
                    .await?
            }
            PlaybackActionRequest::Clear => {
                handle
                    .send(|reply| PlayerActorCommand::Clear { reply })
                    .await?
            }
            PlaybackActionRequest::Volume { volume } => {
                handle
                    .send(|reply| PlayerActorCommand::SetVolume { volume, reply })
                    .await?
            }
            PlaybackActionRequest::Seek { position_ms } => {
                handle
                    .send(|reply| PlayerActorCommand::Seek { position_ms, reply })
                    .await?
            }
            PlaybackActionRequest::Forward { ms } => {
                handle
                    .send(|reply| PlayerActorCommand::SeekRelative {
                        delta_ms: ms as i64,
                        reply,
                    })
                    .await?
            }
            PlaybackActionRequest::Rewind { ms } => {
                handle
                    .send(|reply| PlayerActorCommand::SeekRelative {
                        delta_ms: -(ms as i64),
                        reply,
                    })
                    .await?
            }
            PlaybackActionRequest::Loop { mode } => {
                handle
                    .send(|reply| PlayerActorCommand::SetLoop { mode, reply })
                    .await?
            }
            PlaybackActionRequest::Autoplay { enabled } => {
                handle
                    .send(|reply| PlayerActorCommand::SetAutoplay { enabled, reply })
                    .await?
            }
            PlaybackActionRequest::Stay247 { enabled } => {
                handle
                    .send(|reply| PlayerActorCommand::SetStay247 { enabled, reply })
                    .await?
            }
            PlaybackActionRequest::Jump { index } => {
                handle
                    .send(|reply| PlayerActorCommand::Jump { index, reply })
                    .await?
            }
            PlaybackActionRequest::Remove { index } => {
                let (_, snap) = handle
                    .send(|reply| PlayerActorCommand::Remove { index, reply })
                    .await??;
                Ok(snap)
            }
            PlaybackActionRequest::Move { from, to } => {
                handle
                    .send(|reply| PlayerActorCommand::Move { from, to, reply })
                    .await?
            }
            PlaybackActionRequest::Filter { preset } => {
                handle
                    .send(|reply| PlayerActorCommand::ToggleFilter { preset, reply })
                    .await?
            }
            PlaybackActionRequest::VoiceEffects { effects } => {
                handle
                    .send(|reply| PlayerActorCommand::SetVoiceEffects { effects, reply })
                    .await?
            }
        }
    }

    /// Best-effort non-blocking audit log writer.
    pub fn record_audit_async(
        &self,
        guild_id: Option<u64>,
        actor_id: u64,
        action: impl Into<String>,
        source: &'static str,
        target: Option<String>,
        metadata: serde_json::Value,
    ) {
        let db = self.db.clone();
        let action = action.into();
        tokio::spawn(async move {
            if let Err(e) = db
                .insert_audit_log(
                    guild_id.map(|g| g as i64),
                    actor_id as i64,
                    &action,
                    source,
                    target.as_deref(),
                    metadata,
                    None,
                )
                .await
            {
                warn!(error = %e, "Failed to persist audit log entry");
            }
        });
    }

    /// Periodic background tasks for node health probing and Redis recovery.
    pub fn spawn_background_monitors(&self) {
        let nodes = self.nodes.clone();
        let cache = self.cache.clone();
        let ipc = self.ipc.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(20));
            loop {
                ticker.tick().await;
                nodes.probe_all_nodes().await;
                cache.probe_recovery().await;
                for snap in nodes.snapshots() {
                    ipc.publish_event(None, WsEventPayload::NodeStatus(snap))
                        .await;
                }
                METRICS
                    .redis_available
                    .set(if cache.is_redis_healthy() { 1.0 } else { 0.0 });
            }
        });
        info!(instance = %self.instance_id, "RippleCore background monitors started");
    }
}
