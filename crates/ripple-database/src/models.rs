use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub global_name: Option<String>,
    pub avatar: Option<String>,
    pub no_prefix_authorized: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct UserPreferenceRow {
    pub user_id: i64,
    pub default_volume: i16,
    pub dm_notifications: bool,
    pub compact_embeds: bool,
    pub locale: String,
    pub theme: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct GuildRow {
    pub id: i64,
    pub name: String,
    pub icon: Option<String>,
    pub owner_id: Option<i64>,
    pub member_count: Option<i32>,
    pub bot_present: bool,
    pub joined_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct GuildConfigRow {
    pub guild_id: i64,
    pub prefix: Option<String>,
    pub no_prefix_enabled: bool,
    pub default_volume: i16,
    pub autoplay_enabled: bool,
    pub stay_247: bool,
    pub dj_mode: bool,
    pub vote_skip_enabled: bool,
    pub vote_skip_ratio: f32,
    pub music_channel_id: Option<i64>,
    pub allowed_channel_ids: Vec<i64>,
    pub max_queue_size: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct ControlPanelRow {
    pub guild_id: i64,
    pub channel_id: i64,
    pub message_id: i64,
    pub panel_version: String,
    pub revision: i64,
    pub player_session_id: Option<String>,
    pub enabled: bool,
    pub auto_reposition: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct DjRoleRow {
    pub guild_id: i64,
    pub role_id: i64,
    pub added_by: Option<i64>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct GuildPermissionRow {
    pub id: Uuid,
    pub guild_id: i64,
    pub target_type: String,
    pub target_id: i64,
    pub command_name: String,
    pub effect: String,
    pub created_by: Option<i64>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct PlaylistRow {
    pub id: Uuid,
    pub owner_id: i64,
    pub name: String,
    pub description: Option<String>,
    pub is_public: bool,
    pub share_code: Option<String>,
    pub track_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct PlaylistTrackRow {
    pub id: Uuid,
    pub playlist_id: Uuid,
    pub position: i32,
    pub track_identifier: String,
    pub encoded: String,
    pub title: String,
    pub author: String,
    pub length_ms: i64,
    pub uri: Option<String>,
    pub artwork_url: Option<String>,
    pub source: String,
    pub added_by: Option<i64>,
    pub added_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct FavoriteTrackRow {
    pub id: Uuid,
    pub user_id: i64,
    pub track_identifier: String,
    pub encoded: String,
    pub title: String,
    pub author: String,
    pub length_ms: i64,
    pub uri: Option<String>,
    pub artwork_url: Option<String>,
    pub source: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct ListeningHistoryRow {
    pub id: Uuid,
    pub user_id: i64,
    pub guild_id: i64,
    pub track_identifier: String,
    pub title: String,
    pub author: String,
    pub length_ms: i64,
    pub uri: Option<String>,
    pub artwork_url: Option<String>,
    pub source: String,
    pub played_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct QueuePersistenceRow {
    pub guild_id: i64,
    pub voice_channel_id: Option<i64>,
    pub text_channel_id: Option<i64>,
    pub current_track: Option<serde_json::Value>,
    pub queue_tracks: serde_json::Value,
    pub position_ms: i64,
    pub volume: i16,
    pub loop_mode: String,
    pub autoplay: bool,
    pub stay_247: bool,
    pub paused: bool,
    pub filters: serde_json::Value,
    pub revision: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct LavalinkNodeRow {
    pub name: String,
    pub host: String,
    pub port: i32,
    pub secure: bool,
    pub region: String,
    pub max_players: i32,
    pub healthy: bool,
    pub latency_ms: i32,
    pub active_players: i32,
    pub cpu_load: f64,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct AuditLogRow {
    pub id: Uuid,
    pub guild_id: Option<i64>,
    pub actor_id: i64,
    pub action: String,
    pub source: String,
    pub target: Option<String>,
    pub metadata: serde_json::Value,
    pub request_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct BlacklistRow {
    pub id: Uuid,
    pub target_type: String,
    pub target_id: i64,
    pub reason: String,
    pub created_by: i64,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct UserSessionRow {
    pub id: Uuid,
    pub user_id: i64,
    pub refresh_token_hash: String,
    pub user_agent: Option<String>,
    pub ip_address: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct GuildOwnershipRow {
    pub guild_id: i64,
    pub owner_instance_id: String,
    pub fencing_token: i64,
    pub lease_expires_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
