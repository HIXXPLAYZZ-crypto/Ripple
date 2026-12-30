use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::player::{FilterPreset, LoopMode, NodeStatusSnapshot, PlayerSnapshot, VoiceEffects};

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PaginatedResponse<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub page: u32,
    pub per_page: u32,
    pub total_pages: u32,
}

impl<T> PaginatedResponse<T> {
    pub fn new(items: Vec<T>, total: i64, page: u32, per_page: u32) -> Self {
        let per_page = per_page.max(1);
        let total_pages = ((total.max(0) as u64) + (per_page as u64) - 1) / (per_page as u64);
        Self {
            items,
            total,
            page: page.max(1),
            per_page,
            total_pages: total_pages as u32,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct UserDto {
    pub id: String,
    pub username: String,
    pub global_name: Option<String>,
    pub avatar: Option<String>,
    pub is_developer: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct GuildSummaryDto {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub is_owner: bool,
    pub permissions: String,
    pub can_manage: bool,
    pub bot_present: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct GuildConfigDto {
    pub guild_id: String,
    pub prefix: Option<String>,
    pub no_prefix_enabled: bool,
    pub default_volume: u8,
    pub autoplay_enabled: bool,
    pub stay_247: bool,
    pub dj_mode: bool,
    pub vote_skip_enabled: bool,
    pub vote_skip_ratio: f32,
    pub music_channel_id: Option<String>,
    pub allowed_channel_ids: Vec<String>,
    pub dj_role_ids: Vec<String>,
    pub max_queue_size: u32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct UpdateGuildConfigRequest {
    pub prefix: Option<String>,
    pub reset_prefix: Option<bool>,
    pub no_prefix_enabled: Option<bool>,
    pub default_volume: Option<u8>,
    pub autoplay_enabled: Option<bool>,
    pub stay_247: Option<bool>,
    pub dj_mode: Option<bool>,
    pub vote_skip_enabled: Option<bool>,
    pub vote_skip_ratio: Option<f32>,
    pub music_channel_id: Option<String>,
    pub allowed_channel_ids: Option<Vec<String>>,
    pub dj_role_ids: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlaybackActionRequest {
    Play { query: String },
    Pause,
    Resume,
    Skip,
    Previous,
    Stop,
    Replay,
    Shuffle,
    Clear,
    Volume { volume: u8 },
    Seek { position_ms: u64 },
    Forward { ms: u64 },
    Rewind { ms: u64 },
    Loop { mode: LoopMode },
    Autoplay { enabled: bool },
    Stay247 { enabled: bool },
    Jump { index: usize },
    Remove { index: usize },
    Move { from: usize, to: usize },
    Filter { preset: FilterPreset },
    VoiceEffects { effects: VoiceEffects },
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PlaylistDto {
    pub id: String,
    pub owner_id: String,
    pub name: String,
    pub description: Option<String>,
    pub is_public: bool,
    pub share_code: Option<String>,
    pub track_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PlaylistTrackDto {
    pub id: String,
    pub position: i32,
    pub title: String,
    pub author: String,
    pub length_ms: i64,
    pub uri: Option<String>,
    pub artwork_url: Option<String>,
    pub source: String,
    pub encoded: String,
    pub added_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct CreatePlaylistRequest {
    pub name: String,
    pub description: Option<String>,
    pub is_public: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct FavoriteTrackDto {
    pub id: String,
    pub track_identifier: String,
    pub title: String,
    pub author: String,
    pub length_ms: i64,
    pub uri: Option<String>,
    pub artwork_url: Option<String>,
    pub source: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ListeningHistoryDto {
    pub id: String,
    pub guild_id: String,
    pub track_identifier: String,
    pub title: String,
    pub author: String,
    pub length_ms: i64,
    pub source: String,
    pub played_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct UserStatsDto {
    pub total_tracks_played: i64,
    pub total_listen_time_ms: i64,
    pub favorite_count: i64,
    pub playlist_count: i64,
    pub top_artists: Vec<ArtistStatDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ArtistStatDto {
    pub artist: String,
    pub play_count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct AuditLogDto {
    pub id: String,
    pub guild_id: Option<String>,
    pub actor_id: String,
    pub action: String,
    pub source: String,
    pub target: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub uptime_secs: u64,
    pub timestamp: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ReadinessResponse {
    pub ready: bool,
    pub database: String,
    pub redis: String,
    pub audio_nodes_healthy: usize,
    pub audio_nodes_total: usize,
    pub degraded: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PublicStatusResponse {
    pub status: String,
    pub uptime_secs: u64,
    pub active_guilds: u64,
    pub active_players: u64,
    pub database_status: String,
    pub redis_status: String,
    pub maintenance_mode: bool,
    pub nodes: Vec<NodeStatusSnapshot>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct CommandDocDto {
    pub name: String,
    pub description: String,
    pub category: String,
    pub aliases: Vec<String>,
    pub usage: String,
    pub examples: Vec<String>,
    pub permission: String,
    pub cooldown_secs: u64,
    pub requires_voice: bool,
    pub requires_dj: bool,
    pub subcommands: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ActionAckResponse {
    pub ok: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<PlayerSnapshot>,
}
