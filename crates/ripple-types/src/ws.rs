use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::api::GuildConfigDto;
use crate::player::{ActiveFilters, NodeStatusSnapshot, PlayerSnapshot, TrackInfo};

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", content = "data")]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WsEventPayload {
    PlayerState(PlayerSnapshot),
    TrackStart {
        guild_id: String,
        track: TrackInfo,
        position_ms: u64,
    },
    TrackEnd {
        guild_id: String,
        track_identifier: String,
        reason: String,
    },
    TrackError {
        guild_id: String,
        track_identifier: String,
        error: String,
    },
    QueueUpdate {
        guild_id: String,
        queue: Vec<TrackInfo>,
        revision: u64,
    },
    VolumeUpdate {
        guild_id: String,
        volume: u8,
        revision: u64,
    },
    FilterUpdate {
        guild_id: String,
        filters: ActiveFilters,
        revision: u64,
    },
    GuildConfigUpdate(GuildConfigDto),
    PanelUpdate {
        guild_id: String,
        channel_id: String,
        message_id: String,
    },
    NodeStatus(NodeStatusSnapshot),
    ServiceStatus {
        status: String,
        redis_available: bool,
        database_available: bool,
        maintenance_mode: bool,
    },
    Heartbeat {
        timestamp: DateTime<Utc>,
    },
    Error {
        code: String,
        message: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct WsEnvelope {
    pub event_id: String,
    pub seq: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guild_id: Option<String>,
    pub timestamp: DateTime<Utc>,
    pub payload: WsEventPayload,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum WsClientMessage {
    SubscribeGuild {
        guild_id: String,
        last_seq: Option<u64>,
    },
    UnsubscribeGuild {
        guild_id: String,
    },
    Ping,
}
