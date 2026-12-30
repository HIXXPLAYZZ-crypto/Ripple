//! Serenity `EventHandler` implementing:
//! - Slash command immediate defer (target sub-250ms ack) + edit response
//! - Autocomplete (never deferred)
//! - Component/modal interactions for the Signature 3×5 Control Panel with permission revalidation
//! - Prefix, mention, and no-prefix message dispatch with fallback from reply to channel send
//! - Throttled diagnostic warning when guild message content is unexpectedly empty
//! - Interaction deduplication via Redis/Moka idempotency keys
//! - Voice state tracking and graceful guild join/leave bookkeeping

pub mod panel_sync;

pub use panel_sync::*;

use dashmap::DashMap;
use ripple_commands::{
    command_breakdown, execute_command, parse_message_command, resolve_command, CommandContext,
    ALL_COMMANDS,
};
use ripple_components::{
    build_available_features_embed, build_botstats_buttons, build_botstats_detailed_embed,
    build_botstats_overview_embed, build_botstats_shards_embed, build_default_volume_modal,
    build_filters_menu, build_locked_feature_buttons, build_locked_feature_embed,
    build_now_playing_embed_with_avatar, build_panel_components, build_settings_menu_with_panel,
    build_voice_effects_menu, build_voice_effects_modal, PanelUpdateCoalescer,
};
use ripple_core::{AuthCheckRequest, PanelCoordinator, RippleCore};
use ripple_telemetry::METRICS;
use ripple_types::{
    AccessDecision, ExecutionContext, FeatureId, FilterPreset, PanelButton, PlaybackActionRequest,
    ResponseVisibility, VoiceEffects, BOTSTATS_DETAILS_BTN_ID, BOTSTATS_LIVE_BTN_ID,
    BOTSTATS_REFRESH_BTN_ID, BOTSTATS_SHARDS_BTN_ID, BOTSTATS_STOP_BTN_ID, FILTER_SELECT_ID,
    PREMIUM_EXPLORE_BTN_ID, PREMIUM_VIEW_FEATURES_BTN_ID, SETTINGS_SELECT_ID,
    SETTINGS_VOLUME_MODAL_ID, SUGGESTED_SELECT_ID, VOICE_EFFECTS_MODAL_ID, VOICE_EFFECTS_SELECT_ID,
};
use serenity::async_trait;
use serenity::builder::{
    CreateAutocompleteResponse, CreateInteractionResponse, CreateInteractionResponseFollowup,
    CreateInteractionResponseMessage, CreateMessage, EditInteractionResponse,
};
use serenity::model::application::{CommandOptionType, ComponentInteractionDataKind, Interaction};
use serenity::model::channel::Message;
use serenity::model::gateway::Ready;
use serenity::model::guild::Guild;
use serenity::model::id::GuildId;
use serenity::model::voice::VoiceState;
use serenity::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

pub struct RippleEventHandler {
    core: RippleCore,
    bot_id: AtomicU64,
    empty_content_warned: DashMap<u64, Instant>,
    pub coalescer: PanelUpdateCoalescer,
}

impl std::fmt::Debug for RippleEventHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RippleEventHandler")
            .field("bot_id", &self.bot_id.load(Ordering::Relaxed))
            .finish()
    }
}

impl RippleEventHandler {
    pub fn new(core: RippleCore) -> Self {
        Self {
            core,
            bot_id: AtomicU64::new(0),
            empty_content_warned: DashMap::new(),
            coalescer: PanelUpdateCoalescer::new(),
        }
    }

    pub fn set_bot_id(&self, id: u64) {
        self.bot_id.store(id, Ordering::Relaxed);
    }

    fn warn_empty_content_throttled(&self, guild_id: u64) {
        let now = Instant::now();
        if let Some(last) = self.empty_content_warned.get(&guild_id) {
            if last.elapsed() < Duration::from_secs(300) {
                return;
            }
        }
        self.empty_content_warned.insert(guild_id, now);
        warn!(
            guild_id,
            "Received guild message with unexpectedly empty content. Ensure the privileged Message Content Intent is enabled in the Discord Developer Portal."
        );
    }

    fn build_interaction_ctx(
        &self,
        source: &'static str,
        ctx: &Context,
        guild_id: Option<GuildId>,
        channel_id: u64,
        user: &serenity::model::user::User,
        member: Option<&serenity::model::guild::Member>,
    ) -> CommandContext {
        let mut is_admin = false;
        let mut can_manage_guild = false;
        let mut is_guild_owner = false;
        let mut user_role_ids = Vec::new();
        let mut user_voice_channel_id = None;
        let mut bot_voice_channel_id = None;

        if let Some(m) = member {
            if let Some(perms) = m.permissions {
                is_admin = perms.administrator();
                can_manage_guild = is_admin || perms.manage_guild();
            }
            user_role_ids = m.roles.iter().map(|r| r.get()).collect();
        }

        if let Some(gid) = guild_id {
            let bot_uid = serenity::model::id::UserId::new(self.bot_id.load(Ordering::Relaxed));
            if let Some(guild) = ctx.cache.guild(gid) {
                is_guild_owner = guild.owner_id == user.id;
                user_voice_channel_id = guild
                    .voice_states
                    .get(&user.id)
                    .and_then(|vs| vs.channel_id.map(|c| c.get()));
                bot_voice_channel_id = guild
                    .voice_states
                    .get(&bot_uid)
                    .and_then(|vs| vs.channel_id.map(|c| c.get()));
            }
        }

        CommandContext {
            source,
            guild_id: guild_id.map(|g| g.get()),
            channel_id,
            user_id: user.id.get(),
            username: user.name.clone(),
            user_voice_channel_id,
            bot_voice_channel_id,
            is_guild_owner,
            is_admin,
            can_manage_guild,
            user_role_ids,
            is_developer: self.core.config.is_developer(user.id.get()),
        }
    }

    async fn handle_slash(
        &self,
        ctx: &Context,
        cmd: &serenity::model::application::CommandInteraction,
    ) {
        let ack_start = Instant::now();
        let spec = resolve_command(&cmd.data.name);
        let ephemeral = spec
            .map(|s| s.visibility == ResponseVisibility::Ephemeral)
            .unwrap_or(true);

        // Immediately defer before any DB, Redis, network, or Lavalink work.
        let defer_msg = CreateInteractionResponseMessage::new().ephemeral(ephemeral);
        if let Err(e) = cmd
            .create_response(&ctx.http, CreateInteractionResponse::Defer(defer_msg))
            .await
        {
            warn!(error = %e, command = %cmd.data.name, "Failed to defer slash command");
            return;
        }
        let ack_elapsed = ack_start.elapsed();
        self.core
            .telemetry
            .record_response_time_ms(ack_elapsed.as_millis() as u64);
        METRICS
            .interaction_ack_latency_seconds
            .observe(ack_elapsed.as_secs_f64());

        // Extract subcommand/options as normalized argument strings
        let mut args: Vec<String> = Vec::new();
        for opt in &cmd.data.options {
            match &opt.value {
                serenity::model::application::CommandDataOptionValue::SubCommand(sub_opts) => {
                    args.push(opt.name.clone());
                    for sopt in sub_opts {
                        args.push(format_option_value(&sopt.value));
                    }
                }
                other => args.push(format_option_value(other)),
            }
        }

        let cmd_ctx = self.build_interaction_ctx(
            "slash",
            ctx,
            cmd.guild_id,
            cmd.channel_id.get(),
            &cmd.user,
            cmd.member.as_deref(),
        );

        let reply = execute_command(&self.core, &cmd_ctx, &cmd.data.name, &args).await;
        let mut edit = EditInteractionResponse::new().embed(reply.embed);
        if !reply.components.is_empty() {
            edit = edit.components(reply.components);
        }
        if let Err(e) = cmd.edit_response(&ctx.http, edit).await {
            warn!(error = %e, "Failed to edit deferred slash response");
        }

        // Automatically reposition/create dashboard after queue-adding or panel commands.
        let lower_cmd = cmd.data.name.to_ascii_lowercase();
        let should_reposition = lower_cmd == "play"
            || lower_cmd == "p"
            || (lower_cmd == "playlist"
                && args
                    .first()
                    .map(|s| s.eq_ignore_ascii_case("play"))
                    .unwrap_or(false))
            || (lower_cmd == "panel"
                && matches!(
                    args.first().map(|s| s.to_ascii_lowercase()).as_deref(),
                    Some("refresh" | "move")
                ));
        if should_reposition {
            if let Some(gid) = cmd.guild_id {
                let force = lower_cmd == "panel";
                reposition_panel(
                    &self.core,
                    &ctx.http,
                    gid.get(),
                    cmd_ctx
                        .bot_voice_channel_id
                        .or(cmd_ctx.user_voice_channel_id),
                    Some(cmd.channel_id.get()),
                    force,
                )
                .await;
            }
        }
    }

    async fn handle_autocomplete(
        &self,
        ctx: &Context,
        cmd: &serenity::model::application::CommandInteraction,
    ) {
        // Never defer autocomplete! Respond directly within the platform deadline.
        let mut resp = CreateAutocompleteResponse::new();
        let focused = cmd
            .data
            .options
            .iter()
            .find(|o| matches!(o.kind(), CommandOptionType::String))
            .and_then(|o| o.value.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        match cmd.data.name.as_str() {
            "help" => {
                for spec in ALL_COMMANDS
                    .iter()
                    .filter(|c| c.name.contains(&focused))
                    .take(25)
                {
                    resp = resp.add_string_choice(
                        format!("{} — {}", spec.name, spec.category.label()),
                        spec.name,
                    );
                }
            }
            "filter" => {
                for preset in ripple_types::FilterPreset::ALL
                    .iter()
                    .filter(|p| p.as_str().contains(&focused))
                {
                    resp = resp.add_string_choice(preset.label(), preset.as_str());
                }
            }
            "loop" => {
                for (label, val) in [("Off", "off"), ("Track", "track"), ("Queue", "queue")] {
                    resp = resp.add_string_choice(label, val);
                }
            }
            _ => {}
        }

        let _ = cmd
            .create_response(&ctx.http, CreateInteractionResponse::Autocomplete(resp))
            .await;
    }

    async fn handle_botstats_button(
        &self,
        ctx: &Context,
        comp: &serenity::model::application::ComponentInteraction,
        custom_id: &str,
    ) {
        let msg_id = comp.message.id;
        let channel_id = comp.channel_id;
        let guild_id = comp.guild_id.map(|g| g.get());
        let user_id = comp.user.id.get();

        match custom_id {
            BOTSTATS_STOP_BTN_ID => {
                let stopped = self.core.live_monitors.stop(msg_id.get());
                let report = self.core.build_bot_stats_report(command_breakdown()).await;
                let msg = CreateInteractionResponseMessage::new()
                    .embed(build_botstats_overview_embed(&report))
                    .components(build_botstats_buttons(false));
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(msg))
                    .await;
                if stopped {
                    debug!(message_id = msg_id.get(), "Stopped live stats monitor");
                }
            }
            BOTSTATS_REFRESH_BTN_ID => {
                let rest_start = Instant::now();
                if ctx.http.get_current_user().await.is_ok() {
                    self.core
                        .telemetry
                        .record_rest_latency_ms(rest_start.elapsed().as_millis() as u64);
                }
                let report = self.core.build_bot_stats_report(command_breakdown()).await;
                let live = self.core.live_monitors.is_active(msg_id.get());
                let msg = CreateInteractionResponseMessage::new()
                    .embed(build_botstats_overview_embed(&report))
                    .components(build_botstats_buttons(live));
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(msg))
                    .await;
            }
            BOTSTATS_SHARDS_BTN_ID => {
                let report = self.core.build_bot_stats_report(command_breakdown()).await;
                let live = self.core.live_monitors.is_active(msg_id.get());
                let msg = CreateInteractionResponseMessage::new()
                    .embed(build_botstats_shards_embed(&report))
                    .components(build_botstats_buttons(live));
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(msg))
                    .await;
            }
            BOTSTATS_DETAILS_BTN_ID => {
                let dec = self
                    .core
                    .entitlements
                    .authorize_with_context(AuthCheckRequest {
                        user_id,
                        guild_id,
                        feature: FeatureId::DetailedPerformanceStats,
                        exec_ctx: ExecutionContext::Component,
                        mandatory_security_ok: true,
                        current_usage: None,
                    })
                    .await;
                if let AccessDecision::Denied {
                    feature_name,
                    required_plan,
                    current_plan,
                    ..
                } = dec
                {
                    let msg = CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .embed(build_locked_feature_embed(
                            &feature_name,
                            required_plan.label(),
                            current_plan.label(),
                        ))
                        .components(build_locked_feature_buttons(
                            self.core.entitlements.upgrade_url(),
                            self.core.entitlements.support_url(),
                        ));
                    let _ = comp
                        .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                        .await;
                    return;
                }
                let report = self.core.build_bot_stats_report(command_breakdown()).await;
                let live = self.core.live_monitors.is_active(msg_id.get());
                let msg = CreateInteractionResponseMessage::new()
                    .embed(build_botstats_detailed_embed(&report))
                    .components(build_botstats_buttons(live));
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(msg))
                    .await;
            }
            BOTSTATS_LIVE_BTN_ID => {
                let dec = self
                    .core
                    .entitlements
                    .authorize_with_context(AuthCheckRequest {
                        user_id,
                        guild_id,
                        feature: FeatureId::AdvancedLivePingMonitoring,
                        exec_ctx: ExecutionContext::Component,
                        mandatory_security_ok: true,
                        current_usage: None,
                    })
                    .await;
                if let AccessDecision::Denied {
                    feature_name,
                    required_plan,
                    current_plan,
                    ..
                } = dec
                {
                    let msg = CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .embed(build_locked_feature_embed(
                            &feature_name,
                            required_plan.label(),
                            current_plan.label(),
                        ))
                        .components(build_locked_feature_buttons(
                            self.core.entitlements.upgrade_url(),
                            self.core.entitlements.support_url(),
                        ));
                    let _ = comp
                        .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                        .await;
                    return;
                }

                // Prevent duplicate live monitor sessions for the same message.
                let Some(stop_flag) = self.core.live_monitors.try_start(msg_id.get()) else {
                    let msg = CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .content("A live monitor session is already active on this panel.");
                    let _ = comp
                        .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                        .await;
                    return;
                };

                let report = self.core.build_bot_stats_report(command_breakdown()).await;
                let msg = CreateInteractionResponseMessage::new()
                    .embed(build_botstats_overview_embed(&report))
                    .components(build_botstats_buttons(true));
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::UpdateMessage(msg))
                    .await;

                // Spawn bounded, rate-limit-aware update task (6s interval, max 5 min) that
                // reads the shared telemetry sampler and cleans up automatically if deleted/stopped.
                let core = self.core.clone();
                let http = ctx.http.clone();
                tokio::spawn(async move {
                    let mut ticker = tokio::time::interval(Duration::from_secs(6));
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    ticker.tick().await; // skip immediate first tick

                    let max_iterations = 50u32; // 5 minutes max per session
                    for _ in 0..max_iterations {
                        ticker.tick().await;
                        if stop_flag.load(Ordering::Relaxed) {
                            break;
                        }
                        let rep = core.build_bot_stats_report(command_breakdown()).await;
                        let edit = serenity::builder::EditMessage::new()
                            .embed(build_botstats_overview_embed(&rep))
                            .components(build_botstats_buttons(true));
                        if let Err(e) = channel_id.edit_message(&http, msg_id, edit).await {
                            debug!(error = %e, "Terminating abandoned live stats monitor");
                            break;
                        }
                    }

                    core.live_monitors.remove(msg_id.get());
                    if !stop_flag.load(Ordering::Relaxed) {
                        let rep = core.build_bot_stats_report(command_breakdown()).await;
                        let edit = serenity::builder::EditMessage::new()
                            .embed(build_botstats_overview_embed(&rep))
                            .components(build_botstats_buttons(false));
                        let _ = channel_id.edit_message(&http, msg_id, edit).await;
                    }
                });
            }
            _ => {}
        }
    }

    async fn handle_component(
        &self,
        ctx: &Context,
        comp: &serenity::model::application::ComponentInteraction,
    ) {
        let custom_id = comp.data.custom_id.as_str();

        // DM-capable informational & bot statistics buttons
        if custom_id == PREMIUM_VIEW_FEATURES_BTN_ID {
            let msg = CreateInteractionResponseMessage::new()
                .ephemeral(true)
                .embed(build_available_features_embed());
            let _ = comp
                .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                .await;
            return;
        }
        if custom_id == PREMIUM_EXPLORE_BTN_ID {
            let text = match self.core.entitlements.upgrade_url() {
                Some(url) => format!("Learn more about Premium plans here: {url}"),
                None => "Premium upgrades are not yet open on this instance. Click **View Features** to see currently implemented capabilities.".to_owned(),
            };
            let msg = CreateInteractionResponseMessage::new()
                .ephemeral(true)
                .content(text);
            let _ = comp
                .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                .await;
            return;
        }
        if matches!(
            custom_id,
            BOTSTATS_REFRESH_BTN_ID
                | BOTSTATS_DETAILS_BTN_ID
                | BOTSTATS_SHARDS_BTN_ID
                | BOTSTATS_LIVE_BTN_ID
                | BOTSTATS_STOP_BTN_ID
        ) {
            self.handle_botstats_button(ctx, comp, custom_id).await;
            return;
        }

        let Some(gid) = comp.guild_id else {
            return;
        };
        let gid_u64 = gid.get();
        info!(
            custom_id,
            guild_id = gid_u64,
            user_id = comp.user.id.get(),
            "[Component] Handling control panel interaction"
        );

        let cmd_ctx = self.build_interaction_ctx(
            "component",
            ctx,
            Some(gid),
            comp.channel_id.get(),
            &comp.user,
            comp.member.as_ref(),
        );
        let cfg = self.core.get_guild_config(gid_u64).await;
        let actor_id = comp.user.id.get().to_string();

        // Check button actions (validate active authoritative dashboard revision first!)
        if let Some(btn) = PanelButton::from_custom_id(custom_id) {
            let active_ref = load_panel_ref(&self.core, gid_u64).await;
            if !PanelCoordinator::is_authoritative_message(
                active_ref.as_ref(),
                comp.message.id.get(),
            ) {
                let msg = CreateInteractionResponseMessage::new()
                    .ephemeral(true)
                    .content("This music dashboard is outdated. Please use the latest panel.");
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                    .await;
                return;
            }
            // Voice Effects & Settings open ephemeral submenus; Favorite saves to user's DB library.
            match btn {
                PanelButton::Filters => {
                    let snap = self
                        .core
                        .players
                        .snapshot_for(gid_u64)
                        .await
                        .unwrap_or_else(|| {
                            ripple_types::PlayerSnapshot::empty(gid_u64.to_string())
                        });
                    let msg = CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .content("Select a Lavalink DSP filter preset to toggle:")
                        .components(vec![build_filters_menu(&snap)]);
                    let _ = comp
                        .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                        .await;
                    return;
                }
                PanelButton::VoiceEffects => {
                    let msg = CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .content("Adjust real-time voice effects:")
                        .components(vec![build_voice_effects_menu()]);
                    let _ = comp
                        .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                        .await;
                    return;
                }
                PanelButton::Settings => {
                    if !(cmd_ctx.is_developer
                        || cmd_ctx.is_guild_owner
                        || cmd_ctx.is_admin
                        || cmd_ctx.can_manage_guild)
                    {
                        let msg = CreateInteractionResponseMessage::new()
                            .ephemeral(true)
                            .content(
                                "Manage Server permission is required to modify playback settings.",
                            );
                        let _ = comp
                            .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                            .await;
                        return;
                    }
                    let snap = self
                        .core
                        .players
                        .snapshot_for(gid_u64)
                        .await
                        .unwrap_or_else(|| {
                            ripple_types::PlayerSnapshot::empty(gid_u64.to_string())
                        });
                    let pref = load_panel_ref(&self.core, gid_u64).await;
                    let auto_repo = pref.as_ref().map(|p| p.auto_reposition).unwrap_or(true);
                    let msg = CreateInteractionResponseMessage::new()
                        .ephemeral(true)
                        .content("Configure Ripple playback settings for this server:")
                        .components(vec![build_settings_menu_with_panel(
                            &cfg,
                            snap.loop_mode,
                            auto_repo,
                        )]);
                    let _ = comp
                        .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                        .await;
                    return;
                }
                PanelButton::Favorite => {
                    let _ = comp.defer_ephemeral(&ctx.http).await;
                    let text = if let Some(track) = self
                        .core
                        .players
                        .snapshot_for(gid_u64)
                        .await
                        .and_then(|s| s.current)
                    {
                        match self
                            .core
                            .db
                            .add_favorite(comp.user.id.get() as i64, &track)
                            .await
                        {
                            Ok(true) => format!("Saved **{}** to your favorites.", track.title),
                            Ok(false) => {
                                format!("**{}** is already in your favorites.", track.title)
                            }
                            Err(_) => "Could not save favorite right now.".to_owned(),
                        }
                    } else {
                        "Nothing is currently playing.".to_owned()
                    };
                    let _ = comp
                        .create_followup(
                            &ctx.http,
                            CreateInteractionResponseFollowup::new()
                                .ephemeral(true)
                                .content(text),
                        )
                        .await;
                    return;
                }
                _ => {}
            }

            // Revalidate voice channel & DJ access for playback mutation buttons
            if cmd_ctx.user_voice_channel_id.is_none() {
                let msg = CreateInteractionResponseMessage::new()
                    .ephemeral(true)
                    .content("Join a voice channel to use playback controls.");
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                    .await;
                return;
            }
            if !cmd_ctx.has_dj_access(&cfg) {
                let msg = CreateInteractionResponseMessage::new()
                    .ephemeral(true)
                    .content("You need a DJ role or Manage Server permission.");
                let _ = comp
                    .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                    .await;
                return;
            }

            let cur_snap = self
                .core
                .players
                .snapshot_for(gid_u64)
                .await
                .unwrap_or_else(|| ripple_types::PlayerSnapshot::empty(gid_u64.to_string()));

            let action = match btn {
                PanelButton::PlayResume => PlaybackActionRequest::Resume,
                PanelButton::Pause => PlaybackActionRequest::Pause,
                PanelButton::Previous => PlaybackActionRequest::Previous,
                PanelButton::Skip => PlaybackActionRequest::Skip,
                PanelButton::Loop => PlaybackActionRequest::Loop {
                    mode: cur_snap.loop_mode.cycle(),
                },
                PanelButton::VolumeDown => PlaybackActionRequest::Volume {
                    volume: cur_snap.volume.saturating_sub(10),
                },
                PanelButton::VolumeUp => PlaybackActionRequest::Volume {
                    volume: cur_snap.volume.saturating_add(10).min(150),
                },
                PanelButton::SeekBack15 => PlaybackActionRequest::Rewind { ms: 15_000 },
                PanelButton::SeekForward15 => PlaybackActionRequest::Forward { ms: 15_000 },
                PanelButton::Shuffle => PlaybackActionRequest::Shuffle,
                PanelButton::Stop => PlaybackActionRequest::Stop,
                _ => return,
            };

            let _ = comp.defer(&ctx.http).await;
            if let Ok(updated) = self
                .core
                .execute_playback_action(gid_u64, &actor_id, &cmd_ctx.username, action)
                .await
            {
                let (_, _, bot_avatar) = self.core.shard_stats.bot_identity();
                let seed_key = updated
                    .current
                    .as_ref()
                    .map(|t| format!("seed:{}", t.identifier))
                    .unwrap_or_default();
                let suggestions = if seed_key.is_empty() {
                    Vec::new()
                } else {
                    self.core
                        .panel_coord
                        .get_filtered_suggestions(
                            &seed_key,
                            updated.current.as_ref(),
                            &updated.queue,
                        )
                        .await
                };
                let embed = build_now_playing_embed_with_avatar(&updated, bot_avatar.as_deref());
                let components = build_panel_components(&updated, &suggestions, false);
                let _ = comp
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .embed(embed)
                            .components(components),
                    )
                    .await;
                if updated.playing && !updated.paused && updated.current.is_some() {
                    ensure_progress_worker(self.core.clone(), ctx.http.clone(), gid_u64);
                } else {
                    self.core.panel_coord.stop_progress_worker(gid_u64);
                }
            }
            return;
        }

        // Select menus
        if let ComponentInteractionDataKind::StringSelect { values } = &comp.data.kind {
            let Some(val) = values.first() else {
                return;
            };
            match custom_id {
                SUGGESTED_SELECT_ID if val != "none" => {
                    let active_ref = load_panel_ref(&self.core, gid_u64).await;
                    if !PanelCoordinator::is_authoritative_message(
                        active_ref.as_ref(),
                        comp.message.id.get(),
                    ) {
                        let msg = CreateInteractionResponseMessage::new()
                            .ephemeral(true)
                            .content(
                                "This music dashboard is outdated. Please use the latest panel.",
                            );
                        let _ = comp
                            .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                            .await;
                        return;
                    }
                    let _ = comp.defer_ephemeral(&ctx.http).await;
                    let res = self
                        .core
                        .execute_playback_action(
                            gid_u64,
                            &actor_id,
                            &cmd_ctx.username,
                            PlaybackActionRequest::Play { query: val.clone() },
                        )
                        .await;
                    let ok = res.is_ok();
                    let msg = match res {
                        Ok(_) => "Added suggested track to the queue.".to_owned(),
                        Err(e) => e.public_message(),
                    };
                    let _ = comp
                        .create_followup(
                            &ctx.http,
                            CreateInteractionResponseFollowup::new()
                                .ephemeral(true)
                                .content(msg),
                        )
                        .await;
                    if ok {
                        reposition_panel(
                            &self.core,
                            &ctx.http,
                            gid_u64,
                            cmd_ctx
                                .bot_voice_channel_id
                                .or(cmd_ctx.user_voice_channel_id),
                            Some(comp.channel_id.get()),
                            false,
                        )
                        .await;
                    }
                }
                FILTER_SELECT_ID => {
                    let Some(preset) = FilterPreset::parse(val) else {
                        return;
                    };
                    let _ = comp.defer_ephemeral(&ctx.http).await;
                    let res = self
                        .core
                        .execute_playback_action(
                            gid_u64,
                            &actor_id,
                            &cmd_ctx.username,
                            PlaybackActionRequest::Filter { preset },
                        )
                        .await;
                    let msg = match res {
                        Ok(_) => format!("Updated filter: **{}**.", preset.label()),
                        Err(e) => e.public_message(),
                    };
                    let _ = comp
                        .create_followup(
                            &ctx.http,
                            CreateInteractionResponseFollowup::new()
                                .ephemeral(true)
                                .content(msg),
                        )
                        .await;
                }
                VOICE_EFFECTS_SELECT_ID => match val.as_str() {
                    "custom" => {
                        let current = self
                            .core
                            .players
                            .snapshot_for(gid_u64)
                            .await
                            .map(|s| s.filters.voice_effects)
                            .unwrap_or_default();
                        let modal = build_voice_effects_modal(&current);
                        let _ = comp
                            .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                            .await;
                    }
                    "pitch_up" | "pitch_down" | "speed_up" | "reset" => {
                        let _ = comp.defer_ephemeral(&ctx.http).await;
                        let effects = match val.as_str() {
                            "pitch_up" => VoiceEffects {
                                pitch: 1.15,
                                speed: 1.0,
                                rate: 1.0,
                            },
                            "pitch_down" => VoiceEffects {
                                pitch: 0.85,
                                speed: 1.0,
                                rate: 1.0,
                            },
                            "speed_up" => VoiceEffects {
                                pitch: 1.0,
                                speed: 1.2,
                                rate: 1.0,
                            },
                            _ => VoiceEffects::default(),
                        };
                        let _ = self
                            .core
                            .execute_playback_action(
                                gid_u64,
                                &actor_id,
                                &cmd_ctx.username,
                                PlaybackActionRequest::VoiceEffects { effects },
                            )
                            .await;
                        let _ = comp
                            .create_followup(
                                &ctx.http,
                                CreateInteractionResponseFollowup::new()
                                    .ephemeral(true)
                                    .content("Voice effects updated."),
                            )
                            .await;
                    }
                    _ => {}
                },
                SETTINGS_SELECT_ID => {
                    if val == "default_volume" {
                        let modal = build_default_volume_modal(cfg.default_volume);
                        let _ = comp
                            .create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                            .await;
                        return;
                    }
                    let mut req = ripple_types::UpdateGuildConfigRequest {
                        prefix: None,
                        reset_prefix: None,
                        no_prefix_enabled: None,
                        default_volume: None,
                        autoplay_enabled: None,
                        stay_247: None,
                        dj_mode: None,
                        vote_skip_enabled: None,
                        vote_skip_ratio: None,
                        music_channel_id: None,
                        allowed_channel_ids: None,
                        dj_role_ids: None,
                    };
                    match val.as_str() {
                        "toggle_autoplay" => req.autoplay_enabled = Some(!cfg.autoplay_enabled),
                        "toggle_dj_mode" => req.dj_mode = Some(!cfg.dj_mode),
                        "toggle_vote_skip" => req.vote_skip_enabled = Some(!cfg.vote_skip_enabled),
                        "toggle_247" => req.stay_247 = Some(!cfg.stay_247),
                        "cycle_loop" => {
                            let _ = comp.defer_ephemeral(&ctx.http).await;
                            let next = self
                                .core
                                .players
                                .snapshot_for(gid_u64)
                                .await
                                .map(|s| s.loop_mode.cycle())
                                .unwrap_or(ripple_types::LoopMode::Track);
                            let _ = self
                                .core
                                .execute_playback_action(
                                    gid_u64,
                                    &actor_id,
                                    &cmd_ctx.username,
                                    PlaybackActionRequest::Loop { mode: next },
                                )
                                .await;
                            edit_active_panel(&self.core, &ctx.http, gid_u64).await;
                            let _ = comp
                                .create_followup(
                                    &ctx.http,
                                    CreateInteractionResponseFollowup::new()
                                        .ephemeral(true)
                                        .content(format!("Loop mode set to **{}**.", next.label())),
                                )
                                .await;
                            return;
                        }
                        "toggle_auto_reposition" => {
                            let _ = comp.defer_ephemeral(&ctx.http).await;
                            let current = load_panel_ref(&self.core, gid_u64)
                                .await
                                .map(|p| p.auto_reposition)
                                .unwrap_or(true);
                            let next = !current;
                            let _ = self
                                .core
                                .db
                                .set_control_panel_auto_reposition(gid_u64 as i64, next)
                                .await;
                            if let Some(mut pref) = self.core.cache.get_panel_ref(gid_u64).await {
                                pref.auto_reposition = next;
                                self.core.cache.set_panel_ref(gid_u64, pref).await;
                            }
                            let _ = comp
                                .create_followup(
                                    &ctx.http,
                                    CreateInteractionResponseFollowup::new()
                                        .ephemeral(true)
                                        .content(format!(
                                            "Automatic dashboard repositioning is now **{}**.",
                                            if next { "On" } else { "Off" }
                                        )),
                                )
                                .await;
                            return;
                        }
                        "dashboard_channel" => {
                            let ch_info = cfg
                                .music_channel_id
                                .as_deref()
                                .map(|c| format!("Configured channel: <#{c}>\nUse `/panel move <#channel>` to change it."))
                                .unwrap_or_else(|| "Currently using active VC text chat (fallback: command channel).\nUse `/panel move <#channel>` to pin a channel.".to_owned());
                            let msg = CreateInteractionResponseMessage::new()
                                .ephemeral(true)
                                .content(ch_info);
                            let _ = comp
                                .create_response(&ctx.http, CreateInteractionResponse::Message(msg))
                                .await;
                            return;
                        }
                        _ => return,
                    }
                    let _ = comp.defer_ephemeral(&ctx.http).await;
                    if let Ok(updated) = self
                        .core
                        .db
                        .update_guild_settings(gid_u64 as i64, &req)
                        .await
                    {
                        self.core.cache.invalidate_guild_config(gid_u64).await;
                        self.core.cache.set_guild_config(gid_u64, &updated).await;
                    }
                    let _ = comp
                        .create_followup(
                            &ctx.http,
                            CreateInteractionResponseFollowup::new()
                                .ephemeral(true)
                                .content("Server setting saved."),
                        )
                        .await;
                }
                _ => {}
            }
        }
    }

    async fn handle_modal(
        &self,
        ctx: &Context,
        modal: &serenity::model::application::ModalInteraction,
    ) {
        let Some(gid) = modal.guild_id else {
            return;
        };
        let gid_u64 = gid.get();
        let _ = modal.defer_ephemeral(&ctx.http).await;

        let mut fields = std::collections::HashMap::new();
        for row in &modal.data.components {
            for comp in &row.components {
                if let serenity::model::application::ActionRowComponent::InputText(input) = comp {
                    if let Some(val) = &input.value {
                        fields.insert(input.custom_id.clone(), val.clone());
                    }
                }
            }
        }

        match modal.data.custom_id.as_str() {
            VOICE_EFFECTS_MODAL_ID => {
                let mut eff = VoiceEffects {
                    pitch: fields
                        .get("pitch")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1.0),
                    speed: fields
                        .get("speed")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1.0),
                    rate: fields
                        .get("rate")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(1.0),
                };
                eff.clamp_safe();
                let _ = self
                    .core
                    .execute_playback_action(
                        gid_u64,
                        &modal.user.id.get().to_string(),
                        &modal.user.name,
                        PlaybackActionRequest::VoiceEffects { effects: eff },
                    )
                    .await;
                let _ = modal
                    .create_followup(
                        &ctx.http,
                        CreateInteractionResponseFollowup::new()
                            .ephemeral(true)
                            .content("Voice effects applied."),
                    )
                    .await;
            }
            SETTINGS_VOLUME_MODAL_ID => {
                if let Some(vol) = fields
                    .get("volume")
                    .and_then(|s| s.parse::<u16>().ok())
                    .filter(|v| *v <= 150)
                {
                    let req = ripple_types::UpdateGuildConfigRequest {
                        prefix: None,
                        reset_prefix: None,
                        no_prefix_enabled: None,
                        default_volume: Some(vol as u8),
                        autoplay_enabled: None,
                        stay_247: None,
                        dj_mode: None,
                        vote_skip_enabled: None,
                        vote_skip_ratio: None,
                        music_channel_id: None,
                        allowed_channel_ids: None,
                        dj_role_ids: None,
                    };
                    if let Ok(updated) = self
                        .core
                        .db
                        .update_guild_settings(gid_u64 as i64, &req)
                        .await
                    {
                        self.core.cache.invalidate_guild_config(gid_u64).await;
                        self.core.cache.set_guild_config(gid_u64, &updated).await;
                    }
                    let _ = modal
                        .create_followup(
                            &ctx.http,
                            CreateInteractionResponseFollowup::new()
                                .ephemeral(true)
                                .content(format!("Default volume set to **{vol}%**.")),
                        )
                        .await;
                }
            }
            _ => {}
        }
    }
}

#[async_trait]
impl EventHandler for RippleEventHandler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        self.set_bot_id(ready.user.id.get());
        self.core.shard_stats.set_bot_identity(
            ready.user.id.get(),
            ready.user.name.clone(),
            ready.user.avatar_url(),
        );
        let shard_id = ready.shard.map(|s| s.id.0).unwrap_or(0);
        let total_shards = ready.shard.map(|s| s.total).unwrap_or(1);
        self.core
            .shard_stats
            .record_shard_health(shard_id, total_shards, true, None);
        METRICS.active_guilds.set(ready.guilds.len() as f64);
        info!(
            bot_user = %ready.user.name,
            bot_id = ready.user.id.get(),
            guilds = ready.guilds.len(),
            shard = format!("{}/{}", shard_id + 1, total_shards),
            "Ripple Discord gateway connected and ready"
        );
        ctx.set_activity(Some(serenity::gateway::ActivityData::listening(
            "/play • Ripple Music",
        )));
        // Measure real initial Discord REST RTT without fetching member lists
        let http = ctx.http.clone();
        let telemetry = self.core.telemetry.clone();
        tokio::spawn(async move {
            let start = Instant::now();
            if http.get_current_user().await.is_ok() {
                telemetry.record_rest_latency_ms(start.elapsed().as_millis() as u64);
            }
        });
    }

    async fn guild_create(&self, ctx: Context, guild: Guild, _is_new: Option<bool>) {
        self.core.shard_stats.upsert_guild(
            guild.id.get(),
            ctx.shard_id.0,
            guild.member_count,
            guild.channels.len() as u64,
        );
        let _ = self
            .core
            .db
            .ensure_guild(
                guild.id.get() as i64,
                Some(&guild.name),
                guild.icon.as_ref().map(|i| i.to_string()).as_deref(),
                Some(guild.owner_id.get() as i64),
            )
            .await;
    }

    async fn guild_delete(
        &self,
        _ctx: Context,
        incomplete: serenity::model::guild::UnavailableGuild,
        _full: Option<Guild>,
    ) {
        if !incomplete.unavailable {
            self.core.shard_stats.remove_guild(incomplete.id.get());
        }
    }

    async fn message(&self, ctx: Context, msg: Message) {
        if msg.author.bot {
            return;
        }
        let Some(guild_id) = msg.guild_id else {
            return;
        };
        let gid = guild_id.get();

        // Detect unexpectedly empty guild message content (likely missing Message Content Intent)
        if msg.content.is_empty() && msg.attachments.is_empty() && msg.embeds.is_empty() {
            self.warn_empty_content_throttled(gid);
            return;
        }

        let cfg = self.core.get_guild_config(gid).await;
        let user_no_prefix = self
            .core
            .db
            .is_user_no_prefix_authorized(msg.author.id.get() as i64)
            .await
            .unwrap_or(false);

        let bot_id = self.bot_id.load(Ordering::Relaxed);
        let Some(parsed) = parse_message_command(
            &msg.content,
            bot_id,
            cfg.prefix.as_deref(),
            &self.core.config.discord.default_prefix,
            cfg.no_prefix_enabled,
            user_no_prefix,
        ) else {
            return;
        };

        let mut is_admin = false;
        let mut can_manage_guild = false;
        let mut is_guild_owner = false;
        let mut user_role_ids = Vec::new();
        let mut user_voice_channel_id = None;
        let mut bot_voice_channel_id = None;

        if let Some(guild) = ctx.cache.guild(guild_id) {
            is_guild_owner = guild.owner_id == msg.author.id;
            user_voice_channel_id = guild
                .voice_states
                .get(&msg.author.id)
                .and_then(|vs| vs.channel_id.map(|c| c.get()));
            bot_voice_channel_id = guild
                .voice_states
                .get(&serenity::model::id::UserId::new(bot_id))
                .and_then(|vs| vs.channel_id.map(|c| c.get()));
            if let Some(member) = guild.members.get(&msg.author.id) {
                user_role_ids = member.roles.iter().map(|r| r.get()).collect();
                let perms = guild.user_permissions_in(
                    &guild
                        .channels
                        .get(&msg.channel_id)
                        .cloned()
                        .unwrap_or_default(),
                    member,
                );
                is_admin = perms.administrator();
                can_manage_guild = is_admin || perms.manage_guild();
            }
        }

        let cmd_ctx = CommandContext {
            source: "prefix",
            guild_id: Some(gid),
            channel_id: msg.channel_id.get(),
            user_id: msg.author.id.get(),
            username: msg.author.name.clone(),
            user_voice_channel_id,
            bot_voice_channel_id,
            is_guild_owner,
            is_admin,
            can_manage_guild,
            user_role_ids,
            is_developer: self.core.config.is_developer(msg.author.id.get()),
        };

        let owned_args: Vec<String> = parsed.args.into_iter().map(str::to_owned).collect();
        let reply = execute_command(&self.core, &cmd_ctx, parsed.spec.name, &owned_args).await;

        // Fall back from replying to sending directly when original message or reply perms are unavailable.
        if msg.reply_mention(&ctx.http, "").await.is_err() {
            debug!("Reply fallback triggered for prefix command");
        }
        let mut create = CreateMessage::new().embed(reply.embed);
        if !reply.components.is_empty() {
            create = create.components(reply.components);
        }
        if let Err(e) = msg.channel_id.send_message(&ctx.http, create).await {
            warn!(error = %e, guild_id = gid, "Failed to send prefix command response");
        }

        // Prefix-triggered dashboard repositioning after queue additions or `/panel refresh|move`.
        let should_reposition = parsed.spec.name == "play"
            || (parsed.spec.name == "playlist"
                && owned_args
                    .first()
                    .map(|s| s.eq_ignore_ascii_case("play"))
                    .unwrap_or(false))
            || (parsed.spec.name == "panel"
                && matches!(
                    owned_args
                        .first()
                        .map(|s| s.to_ascii_lowercase())
                        .as_deref(),
                    Some("refresh" | "move")
                ));
        if should_reposition {
            let force = parsed.spec.name == "panel";
            reposition_panel(
                &self.core,
                &ctx.http,
                gid,
                cmd_ctx
                    .bot_voice_channel_id
                    .or(cmd_ctx.user_voice_channel_id),
                Some(msg.channel_id.get()),
                force,
            )
            .await;
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        // Deduplicate interactions to protect against Discord retries / duplicate gateway deliveries.
        let interaction_id = interaction.id().get();
        if !self
            .core
            .cache
            .claim_idempotency_key(&format!("ix:{interaction_id}"), 120)
            .await
        {
            debug!(interaction_id, "Ignored duplicate interaction delivery");
            return;
        }

        match interaction {
            Interaction::Command(cmd) => self.handle_slash(&ctx, &cmd).await,
            Interaction::Autocomplete(cmd) => self.handle_autocomplete(&ctx, &cmd).await,
            Interaction::Component(comp) => self.handle_component(&ctx, &comp).await,
            Interaction::Modal(modal) => self.handle_modal(&ctx, &modal).await,
            _ => {}
        }
    }

    async fn voice_state_update(&self, _ctx: Context, _old: Option<VoiceState>, new: VoiceState) {
        if let (Some(gid), Some(user_id)) = (new.guild_id, Some(new.user_id)) {
            if user_id.get() == self.bot_id.load(Ordering::Relaxed) {
                if let Some(handle) = self.core.players.get(gid.get()) {
                    let vc = new.channel_id.map(|c| c.get().to_string());
                    handle
                        .try_notify(ripple_audio::PlayerActorCommand::SetChannels {
                            voice_channel_id: vc,
                            text_channel_id: None,
                            reply: tokio::sync::oneshot::channel().0,
                        })
                        .await;
                }
            }
        }
    }
}

fn format_option_value(val: &serenity::model::application::CommandDataOptionValue) -> String {
    use serenity::model::application::CommandDataOptionValue::*;
    match val {
        String(s) => s.clone(),
        Integer(i) => i.to_string(),
        Number(n) => n.to_string(),
        Boolean(b) => b.to_string(),
        User(u) => u.get().to_string(),
        Channel(c) => c.get().to_string(),
        Role(r) => r.get().to_string(),
        Mentionable(m) => m.get().to_string(),
        _ => std::string::String::new(),
    }
}
