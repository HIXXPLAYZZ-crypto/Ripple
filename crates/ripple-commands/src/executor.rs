//! Shared domain executor backing all 48 top-level commands for both Slash & Prefix.

use crate::middleware::{run_middleware, CommandContext};
use crate::registry::{command_breakdown, resolve_command, ALL_COMMANDS};
use ripple_components::{
    build_botstats_buttons, build_botstats_detailed_embed, build_botstats_overview_embed,
    build_botstats_shards_embed, build_botstats_system_embed, build_locked_feature_buttons,
    build_locked_feature_embed, build_now_playing_embed,
};
use ripple_core::{AuthCheckRequest, EntitlementService, RippleCore};
use ripple_telemetry::METRICS;
use ripple_types::{
    colors, format_duration_ms, parse_duration_ms, CommandCategory, ExecutionContext, FeatureId,
    FilterPreset, LoopMode, PlaybackActionRequest, ResponseVisibility, RippleError, RippleResult,
};
use serenity::builder::{CreateActionRow, CreateEmbed, CreateEmbedFooter};
use std::time::Instant;
use tracing::info;

#[derive(Clone, Debug)]
pub struct CommandReply {
    pub embed: CreateEmbed,
    pub components: Vec<CreateActionRow>,
    pub ephemeral: bool,
}

impl CommandReply {
    pub fn info(title: impl Into<String>, desc: impl Into<String>, ephemeral: bool) -> Self {
        Self {
            embed: CreateEmbed::new()
                .title(title)
                .description(desc)
                .color(colors::ELECTRIC_BLUE),
            components: Vec::new(),
            ephemeral,
        }
    }

    pub fn success(title: impl Into<String>, desc: impl Into<String>, ephemeral: bool) -> Self {
        Self {
            embed: CreateEmbed::new()
                .title(title)
                .description(desc)
                .color(colors::SUCCESS),
            components: Vec::new(),
            ephemeral,
        }
    }

    pub fn error(err: &RippleError, ephemeral: bool) -> Self {
        Self {
            embed: CreateEmbed::new()
                .title("Ripple Notice")
                .description(err.public_message())
                .color(colors::ERROR),
            components: Vec::new(),
            ephemeral,
        }
    }

    pub fn from_error(core: &RippleCore, err: &RippleError, ephemeral: bool) -> Self {
        match err {
            RippleError::PremiumRequired {
                feature_name,
                required_plan,
                current_plan,
                ..
            } => Self {
                embed: build_locked_feature_embed(feature_name, required_plan, current_plan),
                components: build_locked_feature_buttons(
                    core.entitlements.upgrade_url(),
                    core.entitlements.support_url(),
                ),
                ephemeral: true,
            },
            other => Self::error(other, ephemeral),
        }
    }
}

/// Executes any of the 48 registered commands through the 10-step middleware pipeline.
/// Never logs sensitive argument values.
pub async fn execute_command(
    core: &RippleCore,
    ctx: &CommandContext,
    command_name: &str,
    args: &[String],
) -> CommandReply {
    let start = Instant::now();
    let Some(spec) = resolve_command(command_name) else {
        return CommandReply::error(
            &RippleError::NotFound(format!("Unknown command: `{command_name}`")),
            true,
        );
    };

    let ephemeral = spec.visibility == ResponseVisibility::Ephemeral;
    info!(
        dispatch = ctx.source,
        command = spec.name,
        guild_id = ?ctx.guild_id,
        user_id = ctx.user_id,
        "[{}] Dispatching command",
        match ctx.source {
            "slash" => "Slash",
            "prefix" => "Prefix",
            _ => "Component",
        }
    );

    let cfg = match run_middleware(core, ctx, spec).await {
        Ok(c) => c,
        Err(e) => {
            METRICS
                .command_errors_total
                .with_label_values(&[ctx.source, e.code()])
                .inc();
            return CommandReply::from_error(core, &e, true);
        }
    };

    // 9. Execute domain logic
    let result = dispatch_body(core, ctx, spec.name, args, cfg.as_ref()).await;

    METRICS
        .command_executions_total
        .with_label_values(&[ctx.source, spec.category.label()])
        .inc();
    METRICS
        .command_exec_latency_seconds
        .with_label_values(&[spec.category.label()])
        .observe(start.elapsed().as_secs_f64());

    match result {
        Ok(reply) => {
            // 10. Audit logging (non-blocking)
            if spec.audit_logged {
                core.record_audit_async(
                    ctx.guild_id,
                    ctx.user_id,
                    spec.name,
                    ctx.source,
                    None,
                    serde_json::json!({ "ok": true }),
                );
            }
            reply
        }
        Err(e) => {
            METRICS
                .command_errors_total
                .with_label_values(&[ctx.source, e.code()])
                .inc();
            CommandReply::from_error(
                core,
                &e,
                ephemeral
                    || matches!(
                        e,
                        RippleError::Forbidden(_) | RippleError::PremiumRequired { .. }
                    ),
            )
        }
    }
}

async fn dispatch_body(
    core: &RippleCore,
    ctx: &CommandContext,
    name: &str,
    args: &[String],
    guild_cfg: Option<&ripple_types::GuildConfigDto>,
) -> RippleResult<CommandReply> {
    let gid = ctx.guild_id.unwrap_or(0);
    let actor_id = ctx.user_id.to_string();

    match name {
        // ==================== MUSIC ====================
        "play" => {
            let query = args.join(" ");
            if query.trim().is_empty() {
                return Err(RippleError::Validation(
                    "Provide a song title, artist, or supported URL.".to_owned(),
                ));
            }
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Play { query },
                )
                .await?;
            let title = snap
                .current
                .as_ref()
                .map(|t| t.title.clone())
                .unwrap_or_else(|| "Track".to_owned());
            Ok(CommandReply::success(
                "Added to Queue",
                format!(
                    "Now queued/playing: **{title}**\nQueue size: `{}` track(s)",
                    snap.queue.len()
                ),
                false,
            ))
        }
        "pause" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Pause,
            )
            .await?;
            Ok(CommandReply::info(
                "Paused",
                "Playback has been paused.",
                false,
            ))
        }
        "resume" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Resume,
            )
            .await?;
            Ok(CommandReply::info(
                "Resumed",
                "Playback has resumed.",
                false,
            ))
        }
        "skip" => {
            let snap = core
                .execute_playback_action(gid, &actor_id, &ctx.username, PlaybackActionRequest::Skip)
                .await?;
            let next = snap
                .current
                .as_ref()
                .map(|t| format!("Now playing: **{}**", t.title))
                .unwrap_or_else(|| "Queue is now empty.".to_owned());
            Ok(CommandReply::info("Skipped", next, false))
        }
        "previous" => {
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Previous,
                )
                .await?;
            let cur = snap
                .current
                .as_ref()
                .map(|t| t.title.as_str())
                .unwrap_or("Unknown");
            Ok(CommandReply::info(
                "Previous Track",
                format!("Reverted to: **{cur}**"),
                false,
            ))
        }
        "stop" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Stop,
            )
            .await?;
            Ok(CommandReply::info(
                "Stopped",
                "Playback stopped and queue cleared.",
                false,
            ))
        }
        "queue" => {
            let page: usize = args
                .first()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1)
                .max(1);
            let per_page = 10usize;
            let snap = core
                .players
                .snapshot_for(gid)
                .await
                .unwrap_or_else(|| ripple_types::PlayerSnapshot::empty(gid.to_string()));
            let total_pages = snap.queue.len().div_ceil(per_page).max(1);
            let page = page.min(total_pages);
            let start = (page - 1) * per_page;

            let mut desc = if let Some(cur) = &snap.current {
                format!(
                    "**Now Playing:** {} — *{}* (`{}`)\n\n",
                    cur.title,
                    cur.author,
                    format_duration_ms(cur.length_ms)
                )
            } else {
                "Nothing is currently playing.\n\n".to_owned()
            };

            if snap.queue.is_empty() {
                desc.push_str("*Upcoming queue is empty.*");
            } else {
                for (offset, t) in snap.queue.iter().skip(start).take(per_page).enumerate() {
                    desc.push_str(&format!(
                        "`{}.` **{}** — *{}* (`{}`)\n",
                        start + offset + 1,
                        t.title,
                        t.author,
                        if t.is_stream {
                            "LIVE".to_owned()
                        } else {
                            format_duration_ms(t.length_ms)
                        }
                    ));
                }
            }
            Ok(CommandReply {
                embed: CreateEmbed::new()
                    .title("Playback Queue")
                    .description(desc)
                    .color(colors::ELECTRIC_BLUE)
                    .footer(CreateEmbedFooter::new(format!(
                        "Page {page}/{total_pages} • {} track(s) queued",
                        snap.queue.len()
                    ))),
                components: Vec::new(),
                ephemeral: false,
            })
        }
        "nowplaying" => {
            let snap = core
                .players
                .snapshot_for(gid)
                .await
                .ok_or_else(|| RippleError::Validation("Nothing is playing.".to_owned()))?;
            Ok(CommandReply {
                embed: build_now_playing_embed(&snap),
                components: Vec::new(),
                ephemeral: false,
            })
        }
        "volume" => {
            let Some(raw) = args.first() else {
                let vol = core
                    .players
                    .snapshot_for(gid)
                    .await
                    .map(|s| s.volume)
                    .or_else(|| guild_cfg.map(|c| c.default_volume))
                    .unwrap_or(80);
                return Ok(CommandReply::info(
                    "Volume",
                    format!("Current volume: **{vol}%**"),
                    false,
                ));
            };
            let volume: u8 = raw
                .parse::<u16>()
                .ok()
                .filter(|v| *v <= 150)
                .map(|v| v as u8)
                .ok_or_else(|| {
                    RippleError::Validation("Volume must be a number between 0 and 150.".to_owned())
                })?;
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Volume { volume },
            )
            .await?;
            Ok(CommandReply::success(
                "Volume Updated",
                format!("Playback volume set to **{volume}%**."),
                false,
            ))
        }
        "seek" => {
            let raw = args.first().ok_or_else(|| {
                RippleError::Validation("Usage: `seek <time>` (e.g. `1:30` or `90s`).".to_owned())
            })?;
            let pos = parse_duration_ms(raw).ok_or_else(|| {
                RippleError::Validation(
                    "Invalid duration format. Try `1:30`, `90s`, or `2m15s`.".to_owned(),
                )
            })?;
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Seek { position_ms: pos },
            )
            .await?;
            Ok(CommandReply::success(
                "Seeked",
                format!("Jumped to **{}**.", format_duration_ms(pos)),
                false,
            ))
        }
        "forward" => {
            let ms = args
                .first()
                .and_then(|s| parse_duration_ms(s))
                .unwrap_or(15_000);
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Forward { ms },
                )
                .await?;
            Ok(CommandReply::info(
                "Forwarded",
                format!("Position: **{}**", format_duration_ms(snap.position_ms)),
                false,
            ))
        }
        "rewind" => {
            let ms = args
                .first()
                .and_then(|s| parse_duration_ms(s))
                .unwrap_or(15_000);
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Rewind { ms },
                )
                .await?;
            Ok(CommandReply::info(
                "Rewound",
                format!("Position: **{}**", format_duration_ms(snap.position_ms)),
                false,
            ))
        }
        "shuffle" => {
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Shuffle,
                )
                .await?;
            Ok(CommandReply::success(
                "Queue Shuffled",
                format!("Shuffled **{}** upcoming track(s).", snap.queue.len()),
                false,
            ))
        }
        "loop" => {
            let mode = match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("track" | "song" | "single" | "1") => LoopMode::Track,
                Some("queue" | "all" | "q") => LoopMode::Queue,
                Some("off" | "none" | "disable") => LoopMode::Off,
                Some(other) => {
                    return Err(RippleError::Validation(format!(
                        "Invalid loop mode `{other}`. Choose `off`, `track`, or `queue`."
                    )))
                }
                None => core
                    .players
                    .snapshot_for(gid)
                    .await
                    .map(|s| s.loop_mode.cycle())
                    .unwrap_or(LoopMode::Track),
            };
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Loop { mode },
            )
            .await?;
            Ok(CommandReply::success(
                "Loop Mode Updated",
                format!("Loop mode is now **{}**.", mode.label()),
                false,
            ))
        }
        "autoplay" => {
            let cur = core
                .players
                .snapshot_for(gid)
                .await
                .map(|s| s.autoplay)
                .unwrap_or(false);
            let enabled = match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("on" | "true" | "enable") => true,
                Some("off" | "false" | "disable") => false,
                _ => !cur,
            };
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Autoplay { enabled },
            )
            .await?;
            Ok(CommandReply::success(
                "Autoplay",
                format!(
                    "Autoplay is now **{}**.",
                    if enabled { "On" } else { "Off" }
                ),
                false,
            ))
        }
        "lyrics" => {
            let Some(client) = &core.lyrics else {
                return Ok(CommandReply::info(
                    "Lyrics Unavailable",
                    "No authorized lyrics provider is configured on this Ripple instance.",
                    false,
                ));
            };
            let (title, artist) = if !args.is_empty() {
                (args.join(" "), String::new())
            } else if let Some(cur) = core.players.snapshot_for(gid).await.and_then(|s| s.current) {
                (cur.title, cur.author)
            } else {
                return Err(RippleError::Validation(
                    "Play a track or provide a song title for lyrics.".to_owned(),
                ));
            };
            match client.fetch_lyrics(&title, &artist).await? {
                Some(text) => {
                    let snippet: String = text.chars().take(3800).collect();
                    Ok(CommandReply::info(
                        format!("Lyrics — {title}"),
                        snippet,
                        false,
                    ))
                }
                None => Ok(CommandReply::info(
                    "Lyrics Not Found",
                    format!("No licensed lyrics found for **{title}**."),
                    false,
                )),
            }
        }
        "filter" => {
            let raw = args.first().ok_or_else(|| {
                RippleError::Validation(
                    "Specify a filter: `bassboost`, `nightcore`, `vaporwave`, `8d`, `karaoke`, `tremolo`, `vibrato`, `lowpass`, `equalizer`, or `reset`.".to_owned(),
                )
            })?;
            let preset = FilterPreset::parse(raw).ok_or_else(|| {
                RippleError::Validation(format!("Unknown filter preset `{raw}`."))
            })?;
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Filter { preset },
                )
                .await?;
            let active = if snap.filters.presets.is_empty() {
                "None".to_owned()
            } else {
                snap.filters
                    .presets
                    .iter()
                    .map(|p| p.label())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            Ok(CommandReply::success(
                "Filters Updated",
                format!("Active filters: **{active}**"),
                false,
            ))
        }
        "bassboost" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Filter {
                    preset: FilterPreset::Bassboost,
                },
            )
            .await?;
            Ok(CommandReply::success(
                "Bassboost",
                "Toggled **Bassboost** filter.",
                false,
            ))
        }
        "nightcore" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Filter {
                    preset: FilterPreset::Nightcore,
                },
            )
            .await?;
            Ok(CommandReply::success(
                "Nightcore",
                "Toggled **Nightcore** filter.",
                false,
            ))
        }
        "remove" => {
            let idx = args
                .first()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|i| *i >= 1)
                .ok_or_else(|| {
                    RippleError::Validation("Provide a 1-based queue position.".to_owned())
                })?;
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Remove { index: idx - 1 },
            )
            .await?;
            Ok(CommandReply::success(
                "Removed",
                format!("Removed track #{idx} from the queue."),
                false,
            ))
        }
        "move" => {
            let from = args
                .first()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|i| *i >= 1)
                .ok_or_else(|| RippleError::Validation("Usage: `move <from> <to>`.".to_owned()))?;
            let to = args
                .get(1)
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|i| *i >= 1)
                .ok_or_else(|| RippleError::Validation("Usage: `move <from> <to>`.".to_owned()))?;
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Move {
                    from: from - 1,
                    to: to - 1,
                },
            )
            .await?;
            Ok(CommandReply::success(
                "Queue Reordered",
                format!("Moved track #{from} to position #{to}."),
                false,
            ))
        }
        "clear" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Clear,
            )
            .await?;
            Ok(CommandReply::success(
                "Queue Cleared",
                "All upcoming tracks were removed.",
                false,
            ))
        }
        "replay" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Replay,
            )
            .await?;
            Ok(CommandReply::info(
                "Replaying",
                "Restarted the current track from `00:00`.",
                false,
            ))
        }
        "247" => {
            let cur = guild_cfg.map(|c| c.stay_247).unwrap_or(false);
            let enabled = match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("on" | "true" | "enable") => true,
                Some("off" | "false" | "disable") => false,
                _ => !cur,
            };
            let req = ripple_types::UpdateGuildConfigRequest {
                prefix: None,
                reset_prefix: None,
                no_prefix_enabled: None,
                default_volume: None,
                autoplay_enabled: None,
                stay_247: Some(enabled),
                dj_mode: None,
                vote_skip_enabled: None,
                vote_skip_ratio: None,
                music_channel_id: None,
                allowed_channel_ids: None,
                dj_role_ids: None,
            };
            let updated = core.db.update_guild_settings(gid as i64, &req).await?;
            core.cache.invalidate_guild_config(gid).await;
            core.cache.set_guild_config(gid, &updated).await;
            let _ = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Stay247 { enabled },
                )
                .await;
            Ok(CommandReply::success(
                "24/7 Mode",
                format!(
                    "24/7 persistence is now **{}**.",
                    if enabled { "On" } else { "Off" }
                ),
                false,
            ))
        }
        "jump" => {
            let idx = args
                .first()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|i| *i >= 1)
                .ok_or_else(|| {
                    RippleError::Validation("Provide a 1-based queue position.".to_owned())
                })?;
            let snap = core
                .execute_playback_action(
                    gid,
                    &actor_id,
                    &ctx.username,
                    PlaybackActionRequest::Jump { index: idx - 1 },
                )
                .await?;
            let cur = snap
                .current
                .as_ref()
                .map(|t| t.title.as_str())
                .unwrap_or("Track");
            Ok(CommandReply::success(
                "Jumped",
                format!("Now playing: **{cur}**"),
                false,
            ))
        }
        "join" => Ok(CommandReply::success(
            "Connected",
            "Ripple is ready in your voice channel.",
            false,
        )),
        "leave" => {
            core.execute_playback_action(
                gid,
                &actor_id,
                &ctx.username,
                PlaybackActionRequest::Stop,
            )
            .await?;
            Ok(CommandReply::info(
                "Disconnected",
                "Left the voice channel.",
                false,
            ))
        }
        "grab" => {
            let track = core
                .players
                .snapshot_for(gid)
                .await
                .and_then(|s| s.current)
                .ok_or_else(|| RippleError::Validation("Nothing is playing.".to_owned()))?;
            let added = core.db.add_favorite(ctx.user_id as i64, &track).await?;
            let msg = if added {
                format!(
                    "Saved **{}** by *{}* to your favorites.",
                    track.title, track.author
                )
            } else {
                format!("**{}** is already in your favorites.", track.title)
            };
            Ok(CommandReply::success("Track Saved", msg, true))
        }

        // ==================== CONFIGURATION ====================
        "prefix" => {
            let sub = args.first().map(|s| s.to_ascii_lowercase());
            match sub.as_deref() {
                None | Some("view") => {
                    let configured = guild_cfg.and_then(|c| c.prefix.as_deref());
                    let display = match configured {
                        None => format!("`{}` *(default)*", core.config.discord.default_prefix),
                        Some("") => "`(none — no-prefix mode)`".to_owned(),
                        Some(p) => format!("`{p}`"),
                    };
                    Ok(CommandReply::info(
                        "Server Prefix",
                        format!("Current prefix: {display}\nYou can also mention me anytime."),
                        false,
                    ))
                }
                Some("reset") => {
                    ensure_prefix_admin(ctx)?;
                    core.update_guild_prefix(gid, None).await.map_err(|_| {
                        RippleError::Database(
                            "Prefix update was NOT saved. Please retry.".to_owned(),
                        )
                    })?;
                    Ok(CommandReply::success(
                        "Prefix Reset",
                        format!(
                            "Reset prefix back to default: `{}`",
                            core.config.discord.default_prefix
                        ),
                        false,
                    ))
                }
                Some("set") => {
                    ensure_prefix_admin(ctx)?;
                    let new_p = args.get(1).ok_or_else(|| {
                        RippleError::Validation(
                            "Provide a new prefix (max 5 chars or `none`).".to_owned(),
                        )
                    })?;
                    let updated = core.update_guild_prefix(gid, Some(new_p)).await?;
                    let shown = match updated.prefix.as_deref() {
                        Some("") | None => "`(none — no-prefix mode)`".to_owned(),
                        Some(p) => format!("`{p}`"),
                    };
                    Ok(CommandReply::success(
                        "Prefix Updated",
                        format!(
                            "Server prefix changed to {shown}. Previous prefix is now disabled."
                        ),
                        false,
                    ))
                }
                Some(direct) => {
                    // Text shorthand: `prefix <new>`
                    ensure_prefix_admin(ctx)?;
                    let updated = core.update_guild_prefix(gid, Some(direct)).await?;
                    let shown = match updated.prefix.as_deref() {
                        Some("") | None => "`(none — no-prefix mode)`".to_owned(),
                        Some(p) => format!("`{p}`"),
                    };
                    Ok(CommandReply::success(
                        "Prefix Updated",
                        format!(
                            "Server prefix changed to {shown}. Previous prefix is now disabled."
                        ),
                        false,
                    ))
                }
            }
        }
        "setprefix" => {
            ensure_prefix_admin(ctx)?;
            let new_p = args.first().ok_or_else(|| {
                RippleError::Validation(
                    "Usage: `setprefix <new_prefix>` (max 5 chars or `none`).".to_owned(),
                )
            })?;
            let updated = core.update_guild_prefix(gid, Some(new_p)).await?;
            let shown = match updated.prefix.as_deref() {
                Some("") | None => "`(none — no-prefix mode)`".to_owned(),
                Some(p) => format!("`{p}`"),
            };
            Ok(CommandReply::success(
                "Prefix Updated",
                format!("Server prefix changed to {shown}. Previous prefix is now disabled."),
                false,
            ))
        }
        "noprefix" => {
            let sub = args.first().map(|s| s.to_ascii_lowercase());
            if sub.as_deref() == Some("user") {
                if !ctx.is_developer {
                    return Err(RippleError::Forbidden(
                        "Only authorized developers can manage per-user no-prefix grants."
                            .to_owned(),
                    ));
                }
                let target_id: u64 = args
                    .get(1)
                    .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                    .ok_or_else(|| {
                        RippleError::Validation("Provide a valid user ID.".to_owned())
                    })?;
                let enabled = !matches!(
                    args.get(2).map(|s| s.to_ascii_lowercase()).as_deref(),
                    Some("off" | "false" | "revoke")
                );
                core.db
                    .set_user_no_prefix(target_id as i64, enabled)
                    .await?;
                return Ok(CommandReply::success(
                    "User No-Prefix Updated",
                    format!(
                        "No-prefix mode for <@{target_id}> is now **{}**.",
                        if enabled { "enabled" } else { "disabled" }
                    ),
                    false,
                ));
            }
            let cur = guild_cfg.map(|c| c.no_prefix_enabled).unwrap_or(false);
            let enabled = match sub.as_deref() {
                Some("on" | "true" | "enable") => true,
                Some("off" | "false" | "disable") => false,
                _ => !cur,
            };
            let req = ripple_types::UpdateGuildConfigRequest {
                prefix: None,
                reset_prefix: None,
                no_prefix_enabled: Some(enabled),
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
            let updated = core.db.update_guild_settings(gid as i64, &req).await?;
            core.cache.invalidate_guild_config(gid).await;
            core.cache.set_guild_config(gid, &updated).await;
            Ok(CommandReply::success(
                "No-Prefix Mode",
                format!(
                    "Guild-wide no-prefix mode is now **{}**.",
                    if enabled { "Enabled" } else { "Disabled" }
                ),
                false,
            ))
        }
        "help" => {
            if let Some(target) = args.first() {
                let spec = resolve_command(target).ok_or_else(|| {
                    RippleError::NotFound(format!("Command `{target}` not found."))
                })?;
                let aliases = if spec.aliases.is_empty() {
                    "None".to_owned()
                } else {
                    spec.aliases.join(", ")
                };
                return Ok(CommandReply {
                    embed: CreateEmbed::new()
                        .title(format!("Help — {}", spec.name))
                        .description(spec.description)
                        .color(colors::CYAN_ACCENT)
                        .field("Usage", format!("`{}`", spec.usage), true)
                        .field("Category", spec.category.label(), true)
                        .field("Aliases", aliases, true)
                        .field("Cooldown", format!("{}s", spec.cooldown_secs), true)
                        .field("Permission", format!("{:?}", spec.permission), true),
                    components: Vec::new(),
                    ephemeral: true,
                });
            }
            let mut embed = CreateEmbed::new()
                .title("Ripple Command Suite (48 Commands)")
                .description("Use `/help <command>` for detailed usage and examples.")
                .color(colors::ELECTRIC_BLUE);
            for cat in [
                CommandCategory::Music,
                CommandCategory::Configuration,
                CommandCategory::Playlists,
                CommandCategory::User,
                CommandCategory::Administration,
            ] {
                let list = ALL_COMMANDS
                    .iter()
                    .filter(|c| c.category == cat)
                    .map(|c| format!("`{}`", c.name))
                    .collect::<Vec<_>>()
                    .join(" ");
                embed = embed.field(cat.label(), list, false);
            }
            Ok(CommandReply {
                embed,
                ephemeral: true,
                components: Vec::new(),
            })
        }
        "settings" => {
            let cfg = core.get_guild_config(gid).await;
            let prefix_disp = match cfg.prefix.as_deref() {
                None => format!("`{}` (default)", core.config.discord.default_prefix),
                Some("") => "`(empty / no-prefix)`".to_owned(),
                Some(p) => format!("`{p}`"),
            };
            Ok(CommandReply {
                embed: CreateEmbed::new()
                    .title("Server Settings")
                    .color(colors::ELECTRIC_BLUE)
                    .field("Prefix", prefix_disp, true)
                    .field("Default Volume", format!("{}%", cfg.default_volume), true)
                    .field(
                        "Autoplay",
                        if cfg.autoplay_enabled { "On" } else { "Off" },
                        true,
                    )
                    .field("24/7 Mode", if cfg.stay_247 { "On" } else { "Off" }, true)
                    .field("DJ Mode", if cfg.dj_mode { "On" } else { "Off" }, true)
                    .field(
                        "Vote Skip",
                        if cfg.vote_skip_enabled { "On" } else { "Off" },
                        true,
                    )
                    .field("DJ Roles", cfg.dj_role_ids.len().to_string(), true)
                    .field(
                        "Allowed Channels",
                        cfg.allowed_channel_ids.len().to_string(),
                        true,
                    ),
                ephemeral: true,
                components: Vec::new(),
            })
        }
        "djrole" => {
            let action = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "list".to_owned());
            match action.as_str() {
                "add" => {
                    let role_id: u64 = args
                        .get(1)
                        .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                        .ok_or_else(|| {
                            RippleError::Validation(
                                "Provide a valid role mention or ID.".to_owned(),
                            )
                        })?;
                    core.db
                        .add_dj_role(gid as i64, role_id as i64, ctx.user_id as i64)
                        .await?;
                    core.cache.invalidate_guild_config(gid).await;
                    Ok(CommandReply::success(
                        "DJ Role Added",
                        format!("Added <@&{role_id}> as a DJ role."),
                        false,
                    ))
                }
                "remove" => {
                    let role_id: u64 = args
                        .get(1)
                        .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                        .ok_or_else(|| {
                            RippleError::Validation(
                                "Provide a valid role mention or ID.".to_owned(),
                            )
                        })?;
                    core.db.remove_dj_role(gid as i64, role_id as i64).await?;
                    core.cache.invalidate_guild_config(gid).await;
                    Ok(CommandReply::success(
                        "DJ Role Removed",
                        format!("Removed <@&{role_id}> from DJ roles."),
                        false,
                    ))
                }
                _ => {
                    let roles = core.db.get_dj_roles(gid as i64).await?;
                    let body = if roles.is_empty() {
                        "No DJ roles configured.".to_owned()
                    } else {
                        roles
                            .iter()
                            .map(|r| format!("<@&{r}>"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    Ok(CommandReply::info("DJ Roles", body, false))
                }
            }
        }
        "allowedchannels" => {
            let mut cfg = core.get_guild_config(gid).await;
            let action = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "list".to_owned());
            match action.as_str() {
                "add" => {
                    let ch_id: u64 = args
                        .get(1)
                        .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                        .unwrap_or(ctx.channel_id);
                    let ch_str = ch_id.to_string();
                    if !cfg.allowed_channel_ids.contains(&ch_str) {
                        cfg.allowed_channel_ids.push(ch_str.clone());
                    }
                    let req = ripple_types::UpdateGuildConfigRequest {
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
                        allowed_channel_ids: Some(cfg.allowed_channel_ids),
                        dj_role_ids: None,
                    };
                    let updated = core.db.update_guild_settings(gid as i64, &req).await?;
                    core.cache.invalidate_guild_config(gid).await;
                    core.cache.set_guild_config(gid, &updated).await;
                    Ok(CommandReply::success(
                        "Allowed Channel Added",
                        format!("Added <#{ch_id}>."),
                        false,
                    ))
                }
                "remove" => {
                    let ch_id: u64 = args
                        .get(1)
                        .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                        .unwrap_or(ctx.channel_id);
                    let ch_str = ch_id.to_string();
                    cfg.allowed_channel_ids.retain(|c| c != &ch_str);
                    let req = ripple_types::UpdateGuildConfigRequest {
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
                        allowed_channel_ids: Some(cfg.allowed_channel_ids),
                        dj_role_ids: None,
                    };
                    let updated = core.db.update_guild_settings(gid as i64, &req).await?;
                    core.cache.invalidate_guild_config(gid).await;
                    core.cache.set_guild_config(gid, &updated).await;
                    Ok(CommandReply::success(
                        "Allowed Channel Removed",
                        format!("Removed <#{ch_id}>."),
                        false,
                    ))
                }
                "clear" => {
                    let req = ripple_types::UpdateGuildConfigRequest {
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
                        allowed_channel_ids: Some(vec![]),
                        dj_role_ids: None,
                    };
                    let updated = core.db.update_guild_settings(gid as i64, &req).await?;
                    core.cache.invalidate_guild_config(gid).await;
                    core.cache.set_guild_config(gid, &updated).await;
                    Ok(CommandReply::success(
                        "Allowed Channels Cleared",
                        "Commands are now allowed in all channels.",
                        false,
                    ))
                }
                _ => {
                    let body = if cfg.allowed_channel_ids.is_empty() {
                        "All channels are currently allowed.".to_owned()
                    } else {
                        cfg.allowed_channel_ids
                            .iter()
                            .map(|c| format!("<#{c}>"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    Ok(CommandReply::info("Allowed Channels", body, false))
                }
            }
        }
        "defaultvolume" => {
            let vol: u8 = args
                .first()
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|v| *v <= 150)
                .map(|v| v as u8)
                .ok_or_else(|| {
                    RippleError::Validation(
                        "Provide a default volume between 0 and 150.".to_owned(),
                    )
                })?;
            let req = ripple_types::UpdateGuildConfigRequest {
                prefix: None,
                reset_prefix: None,
                no_prefix_enabled: None,
                default_volume: Some(vol),
                autoplay_enabled: None,
                stay_247: None,
                dj_mode: None,
                vote_skip_enabled: None,
                vote_skip_ratio: None,
                music_channel_id: None,
                allowed_channel_ids: None,
                dj_role_ids: None,
            };
            let updated = core.db.update_guild_settings(gid as i64, &req).await?;
            core.cache.invalidate_guild_config(gid).await;
            core.cache.set_guild_config(gid, &updated).await;
            Ok(CommandReply::success(
                "Default Volume Updated",
                format!("Default volume set to **{vol}%**."),
                false,
            ))
        }
        "permissions" => {
            let action = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "list".to_owned());
            match action.as_str() {
                "allow" | "deny" => {
                    let cmd_name = args.get(1).ok_or_else(|| {
                        RippleError::Validation("Specify a command name.".to_owned())
                    })?;
                    let target_id: i64 = args
                        .get(2)
                        .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                        .ok_or_else(|| {
                            RippleError::Validation(
                                "Specify a valid role/user/channel ID.".to_owned(),
                            )
                        })?;
                    core.db
                        .upsert_guild_permission(
                            gid as i64,
                            "role",
                            target_id,
                            cmd_name,
                            &action,
                            ctx.user_id as i64,
                        )
                        .await?;
                    Ok(CommandReply::success(
                        "Permission Saved",
                        format!("Set **{action}** for `{cmd_name}` on target `{target_id}`."),
                        true,
                    ))
                }
                _ => {
                    let perms = core.db.list_guild_permissions(gid as i64).await?;
                    let body = if perms.is_empty() {
                        "No custom permission overrides configured.".to_owned()
                    } else {
                        perms
                            .iter()
                            .take(20)
                            .map(|p| {
                                format!(
                                    "`{}` • {} `{}` → **{}**",
                                    p.command_name, p.target_type, p.target_id, p.effect
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    Ok(CommandReply::info("Guild Permission Overrides", body, true))
                }
            }
        }
        "panel" => {
            let sub = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "settings".to_owned());
            match sub.as_str() {
                "enable" => {
                    core.db.set_control_panel_enabled(gid as i64, true).await?;
                    if let Some(mut pref) = core.cache.get_panel_ref(gid).await {
                        pref.enabled = true;
                        core.cache.set_panel_ref(gid, pref).await;
                    }
                    Ok(CommandReply::success(
                        "Dashboard Enabled",
                        "The persistent interactive music dashboard is now **enabled**.",
                        true,
                    ))
                }
                "disable" => {
                    core.db.set_control_panel_enabled(gid as i64, false).await?;
                    core.panel_coord.stop_progress_worker(gid);
                    if let Some(mut pref) = core.cache.get_panel_ref(gid).await {
                        pref.enabled = false;
                        core.cache.set_panel_ref(gid, pref).await;
                    }
                    Ok(CommandReply::success(
                        "Dashboard Disabled",
                        "The persistent interactive music dashboard is now **disabled**.",
                        true,
                    ))
                }
                "move" => {
                    let ch_id: u64 = args
                        .get(1)
                        .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                        .ok_or_else(|| {
                            RippleError::Validation(
                                "Usage: `panel move <#channel or channel_id>`.".to_owned(),
                            )
                        })?;
                    let req = ripple_types::UpdateGuildConfigRequest {
                        prefix: None,
                        reset_prefix: None,
                        no_prefix_enabled: None,
                        default_volume: None,
                        autoplay_enabled: None,
                        stay_247: None,
                        dj_mode: None,
                        vote_skip_enabled: None,
                        vote_skip_ratio: None,
                        music_channel_id: Some(ch_id.to_string()),
                        allowed_channel_ids: None,
                        dj_role_ids: None,
                    };
                    let updated = core.db.update_guild_settings(gid as i64, &req).await?;
                    core.cache.invalidate_guild_config(gid).await;
                    core.cache.set_guild_config(gid, &updated).await;
                    Ok(CommandReply::success(
                        "Dashboard Channel Updated",
                        format!("Music dashboard channel set to <#{ch_id}>."),
                        true,
                    ))
                }
                "reset" => {
                    core.panel_coord.stop_progress_worker(gid);
                    core.db.delete_control_panel(gid as i64).await?;
                    core.cache.invalidate_panel_ref(gid).await;
                    Ok(CommandReply::success(
                        "Dashboard Reset",
                        "Cleared the saved dashboard message. A fresh panel will be posted on the next queue addition or `/panel refresh`.",
                        true,
                    ))
                }
                "refresh" => Ok(CommandReply::success(
                    "Dashboard Refresh",
                    "Music dashboard refresh requested.",
                    true,
                )),
                _ => {
                    let cfg = core.get_guild_config(gid).await;
                    let pref = core.cache.get_panel_ref(gid).await;
                    let enabled = pref.as_ref().map(|p| p.enabled).unwrap_or(true);
                    let auto_repo = pref.as_ref().map(|p| p.auto_reposition).unwrap_or(true);
                    let ch_text = cfg
                        .music_channel_id
                        .as_deref()
                        .map(|c| format!("<#{c}>"))
                        .unwrap_or_else(|| {
                            "Active VC text chat (fallback: command channel)".to_owned()
                        });
                    Ok(CommandReply {
                        embed: CreateEmbed::new()
                            .title("Music Dashboard Settings")
                            .color(colors::ELECTRIC_BLUE)
                            .field("Enabled", if enabled { "Yes" } else { "No" }, true)
                            .field(
                                "Auto-Reposition",
                                if auto_repo { "On" } else { "Off" },
                                true,
                            )
                            .field("Target Channel", ch_text, false)
                            .field(
                                "Actions",
                                "`/panel refresh` • `/panel move <ch>` • `/panel reset` • `/panel enable` • `/panel disable`",
                                false,
                            ),
                        components: Vec::new(),
                        ephemeral: true,
                    })
                }
            }
        }

        // ==================== PLAYLISTS (7 subcommands) ====================
        "playlist" => {
            let sub = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "view".to_owned());
            let rest = if args.len() > 1 {
                args[1..].join(" ")
            } else {
                String::new()
            };
            match sub.as_str() {
                "create" => {
                    if rest.trim().is_empty() {
                        return Err(RippleError::Validation(
                            "Provide a playlist name.".to_owned(),
                        ));
                    }
                    let pl = core
                        .db
                        .create_playlist(ctx.user_id as i64, rest.trim(), None, false)
                        .await?;
                    Ok(CommandReply::success(
                        "Playlist Created",
                        format!("Created playlist **{}**.", pl.name),
                        false,
                    ))
                }
                "delete" => {
                    let pl = core
                        .db
                        .get_playlist_by_name(ctx.user_id as i64, rest.trim())
                        .await?
                        .ok_or_else(|| RippleError::NotFound("Playlist not found.".to_owned()))?;
                    core.db.delete_playlist(ctx.user_id as i64, pl.id).await?;
                    Ok(CommandReply::success(
                        "Playlist Deleted",
                        format!("Deleted playlist **{}**.", pl.name),
                        false,
                    ))
                }
                "add" => {
                    let pl_name = args.get(1).ok_or_else(|| {
                        RippleError::Validation("Usage: `playlist add <name>`".to_owned())
                    })?;
                    let pl = core
                        .db
                        .get_playlist_by_name(ctx.user_id as i64, pl_name)
                        .await?
                        .ok_or_else(|| RippleError::NotFound("Playlist not found.".to_owned()))?;
                    let track = core
                        .players
                        .snapshot_for(gid)
                        .await
                        .and_then(|s| s.current)
                        .ok_or_else(|| {
                            RippleError::Validation(
                                "Play a track first or add via the web dashboard.".to_owned(),
                            )
                        })?;
                    core.db
                        .add_track_to_playlist(pl.id, &track, ctx.user_id as i64)
                        .await?;
                    Ok(CommandReply::success(
                        "Track Added",
                        format!("Added **{}** to **{}**.", track.title, pl.name),
                        false,
                    ))
                }
                "remove" => {
                    let pl_name = args.get(1).ok_or_else(|| {
                        RippleError::Validation(
                            "Usage: `playlist remove <name> <position>`".to_owned(),
                        )
                    })?;
                    let pos: i32 = args
                        .get(2)
                        .and_then(|s| s.parse::<i32>().ok())
                        .filter(|p| *p >= 1)
                        .ok_or_else(|| {
                            RippleError::Validation("Provide a 1-based track position.".to_owned())
                        })?;
                    let pl = core
                        .db
                        .get_playlist_by_name(ctx.user_id as i64, pl_name)
                        .await?
                        .ok_or_else(|| RippleError::NotFound("Playlist not found.".to_owned()))?;
                    core.db.remove_playlist_track_by_pos(pl.id, pos - 1).await?;
                    Ok(CommandReply::success(
                        "Track Removed",
                        format!("Removed track #{pos} from **{}**.", pl.name),
                        false,
                    ))
                }
                "play" => {
                    if rest.trim().is_empty() {
                        return Err(RippleError::Validation(
                            "Provide a playlist name.".to_owned(),
                        ));
                    }
                    if ctx.user_voice_channel_id.is_none() {
                        return Err(RippleError::Validation(
                            "Join a voice channel first.".to_owned(),
                        ));
                    }
                    let pl = core
                        .db
                        .get_playlist_by_name(ctx.user_id as i64, rest.trim())
                        .await?
                        .ok_or_else(|| RippleError::NotFound("Playlist not found.".to_owned()))?;
                    let tracks = core.db.get_playlist_tracks(pl.id).await?;
                    if tracks.is_empty() {
                        return Err(RippleError::Validation(
                            "That playlist is empty.".to_owned(),
                        ));
                    }
                    let token = core.acquire_guild_ownership(gid).await?;
                    let cfg = core.get_guild_config(gid).await;
                    let handle = core.players.get_or_spawn(gid, token, cfg.default_volume);
                    let mapped: Vec<ripple_types::TrackInfo> = tracks
                        .into_iter()
                        .map(|r| ripple_types::TrackInfo {
                            entry_id: uuid::Uuid::now_v7().to_string(),
                            encoded: r.encoded,
                            identifier: r.track_identifier,
                            title: r.title,
                            author: r.author,
                            length_ms: r.length_ms.max(0) as u64,
                            is_stream: false,
                            is_seekable: true,
                            uri: r.uri,
                            artwork_url: r.artwork_url,
                            source: ripple_types::TrackSource::from_source_name(&r.source),
                            requester_id: actor_id.clone(),
                            requester_name: ctx.username.clone(),
                            added_at: chrono::Utc::now(),
                        })
                        .collect();
                    let (added, _) = handle
                        .send(|reply| ripple_audio::PlayerActorCommand::Enqueue {
                            tracks: mapped,
                            dedup: false,
                            reply,
                        })
                        .await??;
                    Ok(CommandReply::success(
                        "Playlist Queued",
                        format!("Queued **{added}** track(s) from **{}**.", pl.name),
                        false,
                    ))
                }
                "share" => {
                    let pl = core
                        .db
                        .get_playlist_by_name(ctx.user_id as i64, rest.trim())
                        .await?
                        .ok_or_else(|| RippleError::NotFound("Playlist not found.".to_owned()))?;
                    let code = core.db.share_playlist(ctx.user_id as i64, pl.id).await?;
                    Ok(CommandReply::success(
                        "Playlist Shared",
                        format!("**{}** is now public!\nShare code: `{code}`", pl.name),
                        false,
                    ))
                }
                _ => {
                    if rest.trim().is_empty() {
                        let list = core.db.list_user_playlists(ctx.user_id as i64).await?;
                        let body = if list.is_empty() {
                            "You don't have any playlists yet. Use `/playlist create <name>`."
                                .to_owned()
                        } else {
                            list.iter()
                                .map(|p| format!("• **{}** ({} tracks)", p.name, p.track_count))
                                .collect::<Vec<_>>()
                                .join("\n")
                        };
                        return Ok(CommandReply::info("Your Playlists", body, false));
                    }
                    let pl = core
                        .db
                        .get_playlist_by_name(ctx.user_id as i64, rest.trim())
                        .await?
                        .ok_or_else(|| RippleError::NotFound("Playlist not found.".to_owned()))?;
                    let tracks = core.db.get_playlist_tracks(pl.id).await?;
                    let body = if tracks.is_empty() {
                        "This playlist is empty.".to_owned()
                    } else {
                        tracks
                            .iter()
                            .take(15)
                            .enumerate()
                            .map(|(i, t)| format!("`{}.` **{}** — *{}*", i + 1, t.title, t.author))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    Ok(CommandReply::info(
                        format!("Playlist — {}", pl.name),
                        body,
                        false,
                    ))
                }
            }
        }

        // ==================== USER ====================
        "favorites" => {
            let page = args
                .first()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(1)
                .max(1);
            let rows = core
                .db
                .list_favorites(ctx.user_id as i64, 10, (page - 1) * 10)
                .await?;
            let body = if rows.is_empty() {
                "You have no favorite tracks yet. Click the 💙 button on the player panel to save one!".to_owned()
            } else {
                rows.iter()
                    .enumerate()
                    .map(|(i, r)| {
                        format!(
                            "`{}.` **{}** — *{}*",
                            (page - 1) * 10 + i as i64 + 1,
                            r.title,
                            r.author
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(CommandReply::info("Your Favorites", body, true))
        }
        "history" => {
            let page = args
                .first()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(1)
                .max(1);
            let rows = core
                .db
                .list_history(ctx.user_id as i64, 10, (page - 1) * 10)
                .await?;
            let body = if rows.is_empty() {
                "No listening history recorded yet.".to_owned()
            } else {
                rows.iter()
                    .enumerate()
                    .map(|(i, r)| {
                        format!(
                            "`{}.` **{}** — *{}*",
                            (page - 1) * 10 + i as i64 + 1,
                            r.title,
                            r.author
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(CommandReply::info("Listening History", body, true))
        }
        "profile" => {
            let stats = core.db.get_user_stats(ctx.user_id as i64).await?;
            Ok(CommandReply {
                embed: CreateEmbed::new()
                    .title(format!("Profile — {}", ctx.username))
                    .color(colors::ELECTRIC_BLUE)
                    .field("Tracks Played", stats.total_tracks_played.to_string(), true)
                    .field("Favorites", stats.favorite_count.to_string(), true)
                    .field("Playlists", stats.playlist_count.to_string(), true),
                ephemeral: true,
                components: Vec::new(),
            })
        }
        "stats" => {
            let stats = core.db.get_user_stats(ctx.user_id as i64).await?;
            let artists = if stats.top_artists.is_empty() {
                "No data yet".to_owned()
            } else {
                stats
                    .top_artists
                    .iter()
                    .map(|a| format!("• **{}** ({} plays)", a.artist, a.play_count))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(CommandReply {
                embed: CreateEmbed::new()
                    .title("Listening Statistics")
                    .color(colors::CYAN_ACCENT)
                    .field("Total Plays", stats.total_tracks_played.to_string(), true)
                    .field(
                        "Total Listening Time",
                        format_duration_ms(stats.total_listen_time_ms.max(0) as u64),
                        true,
                    )
                    .field("Top Artists", artists, false),
                ephemeral: true,
                components: Vec::new(),
            })
        }

        // ==================== ADMINISTRATION ====================
        "ping" => {
            let db_ok = core.db.health_check().await;
            let redis_ok = core.cache.is_redis_healthy();
            let nodes_ok = core.nodes.snapshots().iter().filter(|n| n.healthy).count();
            Ok(CommandReply {
                embed: CreateEmbed::new()
                    .title("Ripple Latency & Health")
                    .color(colors::SUCCESS)
                    .field("Database", if db_ok { "Healthy" } else { "Degraded" }, true)
                    .field(
                        "Redis",
                        if redis_ok {
                            "Healthy"
                        } else {
                            "Degraded (local mode)"
                        },
                        true,
                    )
                    .field(
                        "Audio Nodes",
                        format!("{nodes_ok}/{}", core.nodes.node_count()),
                        true,
                    )
                    .field("Uptime", format!("{}s", core.uptime_secs()), true),
                ephemeral: true,
                components: Vec::new(),
            })
        }
        "invite" => {
            let url = format!(
                "https://discord.com/api/oauth2/authorize?client_id={}&permissions=36768832&scope=bot%20applications.commands",
                core.config.discord.client_id
            );
            Ok(CommandReply::info(
                "Invite Ripple",
                format!(
                    "[Add Ripple to your server]({url})\nDashboard: {}",
                    core.config.auth.dashboard_url
                ),
                true,
            ))
        }
        "maintenance" => {
            let enabled = match args.first().map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("on" | "true" | "enable") => true,
                Some("off" | "false" | "disable") => false,
                _ => !core.is_maintenance(),
            };
            let reason = if args.len() > 1 {
                Some(args[1..].join(" "))
            } else {
                None
            };
            core.set_maintenance(enabled, reason.as_deref(), ctx.user_id)
                .await?;
            Ok(CommandReply::success(
                "Maintenance Mode",
                format!(
                    "Global maintenance mode is now **{}**.",
                    if enabled { "ACTIVE" } else { "OFF" }
                ),
                true,
            ))
        }
        "blacklist" => {
            let action = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let target_type = args
                .get(1)
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let target_id: i64 = args
                .get(2)
                .and_then(|s| s.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok())
                .ok_or_else(|| {
                    RippleError::Validation(
                        "Usage: `blacklist <add|remove> <user|guild> <id> [reason]`".to_owned(),
                    )
                })?;
            if !matches!(target_type.as_str(), "user" | "guild") {
                return Err(RippleError::Validation(
                    "Target type must be `user` or `guild`.".to_owned(),
                ));
            }
            if action == "add" {
                let reason = if args.len() > 3 {
                    args[3..].join(" ")
                } else {
                    "Policy violation".to_owned()
                };
                core.db
                    .add_blacklist(&target_type, target_id, &reason, ctx.user_id as i64, None)
                    .await?;
                Ok(CommandReply::success(
                    "Blacklisted",
                    format!("Added {target_type} `{target_id}` to blacklist."),
                    true,
                ))
            } else if action == "remove" {
                core.db.remove_blacklist(&target_type, target_id).await?;
                Ok(CommandReply::success(
                    "Unblacklisted",
                    format!("Removed {target_type} `{target_id}` from blacklist."),
                    true,
                ))
            } else {
                Err(RippleError::Validation(
                    "Action must be `add` or `remove`.".to_owned(),
                ))
            }
        }
        "serverinfo" => {
            let cfg = core.get_guild_config(gid).await;
            Ok(CommandReply {
                embed: CreateEmbed::new()
                    .title("Server Overview")
                    .color(colors::ELECTRIC_BLUE)
                    .field("Server ID", gid.to_string(), true)
                    .field("Default Volume", format!("{}%", cfg.default_volume), true)
                    .field("DJ Mode", if cfg.dj_mode { "On" } else { "Off" }, true)
                    .field("24/7 Mode", if cfg.stay_247 { "On" } else { "Off" }, true),
                ephemeral: true,
                components: Vec::new(),
            })
        }
        "botstats" | "botinfo" => {
            let sub = args
                .first()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let exec_ctx = match ctx.source {
                "slash" => ExecutionContext::Slash,
                "prefix" => ExecutionContext::Prefix,
                _ => ExecutionContext::Component,
            };
            let is_bot_owner = core.entitlements.is_authorized_bot_owner(ctx.user_id).await;

            // Gate extended diagnostics (`detailed`, `live`) through centralized registry.
            match sub.as_str() {
                "detailed" => {
                    let dec = core
                        .entitlements
                        .authorize_with_context(AuthCheckRequest {
                            user_id: ctx.user_id,
                            guild_id: ctx.guild_id,
                            feature: FeatureId::DetailedPerformanceStats,
                            exec_ctx,
                            mandatory_security_ok: true,
                            current_usage: None,
                        })
                        .await;
                    EntitlementService::decision_to_error(dec)?;
                    let report = core.build_bot_stats_report(command_breakdown()).await;
                    Ok(CommandReply {
                        embed: build_botstats_detailed_embed(&report),
                        components: build_botstats_buttons(false),
                        ephemeral: false,
                    })
                }
                "live" => {
                    let dec = core
                        .entitlements
                        .authorize_with_context(AuthCheckRequest {
                            user_id: ctx.user_id,
                            guild_id: ctx.guild_id,
                            feature: FeatureId::AdvancedLivePingMonitoring,
                            exec_ctx,
                            mandatory_security_ok: true,
                            current_usage: None,
                        })
                        .await;
                    EntitlementService::decision_to_error(dec)?;
                    let report = core.build_bot_stats_report(command_breakdown()).await;
                    Ok(CommandReply {
                        embed: build_botstats_overview_embed(&report),
                        components: build_botstats_buttons(false),
                        ephemeral: false,
                    })
                }
                "shards" => {
                    let report = core.build_bot_stats_report(command_breakdown()).await;
                    Ok(CommandReply {
                        embed: build_botstats_shards_embed(&report),
                        components: build_botstats_buttons(false),
                        ephemeral: false,
                    })
                }
                "system" => {
                    let report = core.build_bot_stats_report(command_breakdown()).await;
                    Ok(CommandReply {
                        embed: build_botstats_system_embed(&report, is_bot_owner),
                        components: build_botstats_buttons(false),
                        ephemeral: false,
                    })
                }
                _ => {
                    let report = core.build_bot_stats_report(command_breakdown()).await;
                    Ok(CommandReply {
                        embed: build_botstats_overview_embed(&report),
                        components: build_botstats_buttons(false),
                        ephemeral: false,
                    })
                }
            }
        }
        _ => Err(RippleError::NotFound(format!(
            "Command `{name}` not implemented."
        ))),
    }
}

fn ensure_prefix_admin(ctx: &CommandContext) -> RippleResult<()> {
    if ctx.is_developer || ctx.is_guild_owner || ctx.is_admin || ctx.can_manage_guild {
        Ok(())
    } else {
        Err(RippleError::Forbidden(
            "Changing the server prefix requires **Server Owner**, **Administrator**, **Manage Server**, or developer authorization.".to_owned(),
        ))
    }
}
