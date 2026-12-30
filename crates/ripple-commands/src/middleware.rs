//! Shared 10-step command middleware pipeline:
//! 1. Guild/context validation
//! 2. Blacklist and maintenance checks
//! 3. Allowed-channel validation
//! 4. Voice-channel validation
//! 5. Queue requirements
//! 6. DJ permissions
//! 7. User permissions
//! 8. Cooldown enforcement
//! 9. Command execution (delegated to executor)
//! 10. Audit logging (delegated to executor)

use ripple_core::{AuthCheckRequest, RippleCore};
use ripple_types::{
    CommandContextScope, CommandSpec, ExecutionContext, GuildConfigDto, PermissionLevel,
    RippleError, RippleResult,
};

#[derive(Clone, Debug)]
pub struct CommandContext {
    pub source: &'static str, // "slash" | "prefix" | "component"
    pub guild_id: Option<u64>,
    pub channel_id: u64,
    pub user_id: u64,
    pub username: String,
    pub user_voice_channel_id: Option<u64>,
    pub bot_voice_channel_id: Option<u64>,
    pub is_guild_owner: bool,
    pub is_admin: bool,
    pub can_manage_guild: bool,
    pub user_role_ids: Vec<u64>,
    pub is_developer: bool,
}

impl CommandContext {
    pub fn has_dj_access(&self, cfg: &GuildConfigDto) -> bool {
        if self.is_developer || self.is_guild_owner || self.is_admin || self.can_manage_guild {
            return true;
        }
        if !cfg.dj_mode || cfg.dj_role_ids.is_empty() {
            return true;
        }
        self.user_role_ids
            .iter()
            .any(|rid| cfg.dj_role_ids.iter().any(|d| d == &rid.to_string()))
    }
}

/// Runs middleware steps 1–8 according to `spec` metadata.
pub async fn run_middleware(
    core: &RippleCore,
    ctx: &CommandContext,
    spec: &CommandSpec,
) -> RippleResult<Option<GuildConfigDto>> {
    // 1. Guild / context validation
    if spec.scope == CommandContextScope::GuildOnly && ctx.guild_id.is_none() {
        return Err(RippleError::Validation(
            "This command can only be used inside a Discord server.".to_owned(),
        ));
    }

    // 2. Blacklist and maintenance checks
    if !ctx.is_developer && !spec.bypass_maintenance && core.is_maintenance() {
        return Err(RippleError::Maintenance);
    }
    if !ctx.is_developer {
        if core
            .db
            .is_blacklisted("user", ctx.user_id as i64)
            .await
            .unwrap_or(false)
        {
            return Err(RippleError::Forbidden(
                "You are blacklisted from using Ripple.".to_owned(),
            ));
        }
        if let Some(gid) = ctx.guild_id {
            if core
                .db
                .is_blacklisted("guild", gid as i64)
                .await
                .unwrap_or(false)
            {
                return Err(RippleError::Forbidden(
                    "This server is blacklisted from using Ripple.".to_owned(),
                ));
            }
        }
    }

    let guild_cfg = match ctx.guild_id {
        Some(gid) => Some(core.get_guild_config(gid).await),
        None => None,
    };

    // 3. Allowed-channel validation
    if let Some(cfg) = &guild_cfg {
        if !spec.bypass_allowed_channels
            && !cfg.allowed_channel_ids.is_empty()
            && !ctx.is_admin
            && !ctx.is_guild_owner
            && !ctx.is_developer
            && !cfg
                .allowed_channel_ids
                .iter()
                .any(|c| c == &ctx.channel_id.to_string())
        {
            return Err(RippleError::Forbidden(
                "Music commands are restricted to configured allowed channels in this server."
                    .to_owned(),
            ));
        }
    }

    // 4. Voice-channel validation
    if spec.requires_voice {
        let user_vc = ctx.user_voice_channel_id.ok_or_else(|| {
            RippleError::Validation("Join a voice channel first to use this command.".to_owned())
        })?;
        if spec.requires_same_voice {
            if let Some(bot_vc) = ctx.bot_voice_channel_id {
                if bot_vc != user_vc {
                    return Err(RippleError::Validation(
                        "You must be in the same voice channel as Ripple.".to_owned(),
                    ));
                }
            }
        }
    }

    // 5. Queue requirements
    if spec.requires_queue {
        let has_current = if let Some(gid) = ctx.guild_id {
            core.players
                .snapshot_for(gid)
                .await
                .and_then(|s| s.current)
                .is_some()
        } else {
            false
        };
        if !has_current {
            return Err(RippleError::Validation(
                "Nothing is currently playing in this server.".to_owned(),
            ));
        }
    }

    // 6. DJ permissions
    if spec.requires_dj {
        if let Some(cfg) = &guild_cfg {
            if !ctx.has_dj_access(cfg) {
                return Err(RippleError::Forbidden(
                    "This command requires a DJ role or Manage Server permission.".to_owned(),
                ));
            }
        }
    }

    // 7. User permissions
    match spec.permission {
        PermissionLevel::Everyone | PermissionLevel::Dj => {}
        PermissionLevel::ManageGuild => {
            if !(ctx.is_developer || ctx.is_guild_owner || ctx.is_admin || ctx.can_manage_guild) {
                return Err(RippleError::Forbidden(
                    "You need **Manage Server** permission to run this command.".to_owned(),
                ));
            }
        }
        PermissionLevel::Administrator => {
            if !(ctx.is_developer || ctx.is_guild_owner || ctx.is_admin) {
                return Err(RippleError::Forbidden(
                    "You need **Administrator** permission to run this command.".to_owned(),
                ));
            }
        }
        PermissionLevel::GuildOwner => {
            if !(ctx.is_developer || ctx.is_guild_owner) {
                return Err(RippleError::Forbidden(
                    "Only the **Server Owner** can run this command.".to_owned(),
                ));
            }
        }
        PermissionLevel::Developer => {
            if !ctx.is_developer {
                return Err(RippleError::Forbidden(
                    "This command is restricted to authorized Ripple developers.".to_owned(),
                ));
            }
        }
    }

    // 7b. Centralized feature gating (runs AFTER mandatory security/permission checks).
    // Authorized bot owners bypass monetization restrictions and commercial quotas only.
    if let Some(feature) = spec.required_feature {
        let exec_ctx = match ctx.source {
            "slash" => ExecutionContext::Slash,
            "prefix" => ExecutionContext::Prefix,
            _ => ExecutionContext::Component,
        };
        let decision = core
            .entitlements
            .authorize_with_context(AuthCheckRequest {
                user_id: ctx.user_id,
                guild_id: ctx.guild_id,
                feature,
                exec_ctx,
                mandatory_security_ok: true,
                current_usage: None,
            })
            .await;
        ripple_core::EntitlementService::decision_to_error(decision)?;
    }

    // 8. Cooldown enforcement
    if !ctx.is_developer && spec.cooldown_secs > 0 {
        let cd_key = format!(
            "{}:{}:{}",
            ctx.guild_id.unwrap_or(0),
            ctx.user_id,
            spec.name
        );
        if let Some(retry_after_secs) = core
            .cache
            .check_and_set_cooldown(&cd_key, spec.cooldown_secs)
            .await
        {
            return Err(RippleError::RateLimited { retry_after_secs });
        }
    }

    Ok(guild_cfg)
}
