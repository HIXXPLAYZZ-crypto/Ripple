use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommandCategory {
    Music,
    Configuration,
    Playlists,
    User,
    Administration,
}

impl CommandCategory {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Music => "Music",
            Self::Configuration => "Configuration",
            Self::Playlists => "Playlists",
            Self::User => "User",
            Self::Administration => "Administration",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResponseVisibility {
    Public,
    Ephemeral,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionLevel {
    Everyone,
    Dj,
    ManageGuild,
    Administrator,
    GuildOwner,
    Developer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CommandContextScope {
    GuildOnly,
    DmAllowed,
}

/// Complete declarative metadata for every Ripple command (shared between slash, prefix, and docs).
#[derive(Clone, Debug, Serialize)]
pub struct CommandSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub category: CommandCategory,
    pub aliases: &'static [&'static str],
    pub usage: &'static str,
    pub examples: &'static [&'static str],
    pub permission: PermissionLevel,
    pub cooldown_secs: u64,
    pub scope: CommandContextScope,
    pub visibility: ResponseVisibility,
    pub requires_voice: bool,
    pub requires_same_voice: bool,
    pub requires_queue: bool,
    pub requires_dj: bool,
    pub bypass_allowed_channels: bool,
    pub bypass_maintenance: bool,
    pub audit_logged: bool,
    pub subcommands: &'static [&'static str],
    /// Optional centralized feature gate checked after mandatory security permissions.
    pub required_feature: Option<crate::FeatureId>,
}
