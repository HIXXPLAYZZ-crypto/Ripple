//! Signature Ripple Music Control Panel builder, submenus, modals, and debounced
//! panel lifecycle manager.

pub mod stats;

pub use stats::*;

use dashmap::DashMap;
use ripple_types::{
    available_features, colors, format_duration_ms, EntitlementTier, FilterPreset, GuildConfigDto,
    LoopMode, PanelButton, PlayerSnapshot, TrackInfo, FILTER_SELECT_ID, PREMIUM_EXPLORE_BTN_ID,
    PREMIUM_VIEW_FEATURES_BTN_ID, SETTINGS_SELECT_ID, SETTINGS_VOLUME_MODAL_ID,
    SUGGESTED_PLACEHOLDER, SUGGESTED_SELECT_ID, VOICE_EFFECTS_MODAL_ID, VOICE_EFFECTS_SELECT_ID,
};
use serenity::builder::{
    CreateActionRow, CreateButton, CreateEmbed, CreateEmbedFooter, CreateInputText, CreateModal,
    CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption,
};
use serenity::model::application::{ButtonStyle, InputTextStyle};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const PROGRESS_DEBOUNCE_SECS: u64 = 6;

/// Builds a sleek Ripple-themed Now Playing embed matching the native dashboard design.
pub fn build_now_playing_embed(snapshot: &PlayerSnapshot) -> CreateEmbed {
    build_now_playing_embed_with_avatar(snapshot, None)
}

/// Builds the authoritative `RIPPLE • MUSIC PLAYER` embed with track artwork
/// falling back to the bot's avatar URL, compact `NOW PLAYING` / `PLAYBACK` / `UP NEXT`
/// sections, clickable authorized source URLs, and clean empty/disconnected states.
pub fn build_now_playing_embed_with_avatar(
    snapshot: &PlayerSnapshot,
    bot_avatar_url: Option<&str>,
) -> CreateEmbed {
    if let Some(track) = &snapshot.current {
        let title_display = match track.uri.as_deref() {
            Some(u) if u.starts_with("https://") || u.starts_with("http://") => {
                format!("[{}]({u})", truncate(&track.title, 60))
            }
            _ => format!("**{}**", truncate(&track.title, 60)),
        };
        let duration_str = if track.is_stream {
            "LIVE".to_owned()
        } else {
            format_duration_ms(track.length_ms)
        };
        let pos_str = if track.is_stream {
            "LIVE".to_owned()
        } else {
            format!(
                "{} / {}",
                format_duration_ms(snapshot.position_ms.min(track.length_ms)),
                format_duration_ms(track.length_ms)
            )
        };
        let progress = render_progress_bar(snapshot.position_ms, track.length_ms, track.is_stream);
        let status = if snapshot.paused { "Paused" } else { "Playing" };

        let now_playing = [
            format!("**Track:** {title_display}"),
            format!("**Artist:** {}", truncate(&track.author, 56)),
            format!("**Source:** {}", track.source.display_name()),
            format!("**Duration:** `{duration_str}`"),
            format!("**Requested by:** {}", truncate(&track.requester_name, 32)),
        ]
        .join("\n");

        let playback = [
            format!("{progress}"),
            format!(
                "**Position:** `{pos_str}` • **Status:** `{status}` • **Volume:** `{}%`",
                snapshot.volume
            ),
            format!(
                "**Loop:** `{}` • **Autoplay:** `{}`",
                snapshot.loop_mode.label(),
                if snapshot.autoplay { "On" } else { "Off" }
            ),
        ]
        .join("\n");

        let remaining_ms: u64 = snapshot
            .queue
            .iter()
            .filter(|t| !t.is_stream)
            .map(|t| t.length_ms)
            .sum();
        let has_live = snapshot.queue.iter().any(|t| t.is_stream);
        let remaining_text = if snapshot.queue.is_empty() {
            "00:00".to_owned()
        } else if has_live && remaining_ms == 0 {
            "LIVE".to_owned()
        } else if has_live {
            format!("{} + LIVE", format_duration_ms(remaining_ms))
        } else {
            format_duration_ms(remaining_ms)
        };

        let next_tracks = if snapshot.queue.is_empty() {
            "—".to_owned()
        } else {
            snapshot
                .queue
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, t)| {
                    format!(
                        "`{}.` {} — *{}*",
                        i + 1,
                        truncate(&t.title, 40),
                        truncate(&t.author, 22)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let up_next = format!(
            "**Queue size:** `{}` • **Remaining:** `{remaining_text}`\n**Next tracks:**\n{next_tracks}",
            snapshot.queue.len()
        );

        let mut embed = CreateEmbed::new()
            .title("RIPPLE • MUSIC PLAYER")
            .color(if snapshot.paused {
                colors::WARNING
            } else {
                colors::ELECTRIC_BLUE
            })
            .field("NOW PLAYING", now_playing, false)
            .field("PLAYBACK", playback, false)
            .field("UP NEXT", up_next, false)
            .footer(CreateEmbedFooter::new(format!(
                "Ripple Music • Rev #{}",
                snapshot.revision
            )));

        if let Some(art) = track.artwork_url.as_deref().or(bot_avatar_url) {
            embed = embed.thumbnail(art);
        }
        embed
    } else {
        let status = if snapshot.connected {
            "Idle"
        } else {
            "Disconnected"
        };
        let mut embed = CreateEmbed::new()
            .title("RIPPLE • MUSIC PLAYER")
            .color(colors::DEEP_NAVY)
            .field(
                "NOW PLAYING",
                "**Track:** —\n**Artist:** —\n**Source:** —\n**Duration:** —\n**Requested by:** —",
                false,
            )
            .field(
                "PLAYBACK",
                format!(
                    "**Position:** —\n**Status:** `{status}` • **Volume:** `{}%`\n**Loop:** `{}` • **Autoplay:** `{}`",
                    snapshot.volume,
                    snapshot.loop_mode.label(),
                    if snapshot.autoplay { "On" } else { "Off" }
                ),
                false,
            )
            .field("UP NEXT", "**Queue size:** `0`\n**Next track:** —", false)
            .footer(CreateEmbedFooter::new(format!(
                "Ripple Music • {status} • Rev #{}",
                snapshot.revision
            )));

        if let Some(avatar) = bot_avatar_url {
            embed = embed.thumbnail(avatar);
        }
        embed
    }
}

/// Builds the full Signature Control Panel action rows:
/// - Row 0: Suggested songs string select menu (`"Select a suggested song"`)
/// - Rows 1..=3: Exact 3×5 button grid (15 stable, unique, versioned custom IDs)
pub fn build_panel_components(
    snapshot: &PlayerSnapshot,
    suggestions: &[TrackInfo],
    disable_all: bool,
) -> Vec<CreateActionRow> {
    let has_track = snapshot.current.is_some();
    let has_queue = !snapshot.queue.is_empty();
    let has_history = snapshot.history_size > 0;
    let can_seek = snapshot
        .current
        .as_ref()
        .map(|t| !t.is_stream && t.is_seekable)
        .unwrap_or(false);

    let mut rows = Vec::with_capacity(4);

    // Suggested songs select menu
    let options: Vec<CreateSelectMenuOption> = if suggestions.is_empty() {
        vec![
            CreateSelectMenuOption::new("No suggestions available yet", "none")
                .description("Play a track to unlock related recommendations"),
        ]
    } else {
        suggestions
            .iter()
            .take(10)
            .map(|t| {
                let label = truncate(&t.title, 90);
                let desc = format!(
                    "{} • {}",
                    truncate(&t.author, 50),
                    if t.is_stream {
                        "LIVE".to_owned()
                    } else {
                        format_duration_ms(t.length_ms)
                    }
                );
                CreateSelectMenuOption::new(label, &t.identifier).description(desc)
            })
            .collect()
    };

    let select = CreateSelectMenu::new(
        SUGGESTED_SELECT_ID,
        CreateSelectMenuKind::String { options },
    )
    .placeholder(SUGGESTED_PLACEHOLDER)
    .disabled(disable_all || suggestions.is_empty());
    rows.push(CreateActionRow::SelectMenu(select));

    // Exact 3×5 button grid
    for row_buttons in PanelButton::ROWS {
        let mut buttons = Vec::with_capacity(5);
        for btn in row_buttons {
            let disabled = disable_all
                || match btn {
                    PanelButton::PlayResume => !has_track && !has_queue,
                    PanelButton::Previous => !has_history,
                    PanelButton::Pause => !has_track || snapshot.paused,
                    PanelButton::Skip => !has_track && !has_queue,
                    PanelButton::Loop => false,
                    PanelButton::VolumeDown => snapshot.volume == 0,
                    PanelButton::SeekBack15 | PanelButton::SeekForward15 => !can_seek,
                    PanelButton::Favorite => !has_track,
                    PanelButton::VolumeUp => snapshot.volume >= 150,
                    PanelButton::VoiceEffects => !has_track,
                    PanelButton::Shuffle => snapshot.queue.len() < 2,
                    PanelButton::Stop => !has_track && !has_queue && !snapshot.connected,
                    PanelButton::Filters => !has_track,
                    PanelButton::Settings => false,
                };

            let style = match btn {
                PanelButton::PlayResume => ButtonStyle::Primary,
                PanelButton::Stop => ButtonStyle::Danger,
                PanelButton::Loop if snapshot.loop_mode != LoopMode::Off => ButtonStyle::Primary,
                PanelButton::Pause if snapshot.paused => ButtonStyle::Primary,
                _ => ButtonStyle::Secondary,
            };

            let label = match btn {
                PanelButton::Loop => match snapshot.loop_mode {
                    LoopMode::Off => "Loop",
                    LoopMode::Track => "Loop: 1",
                    LoopMode::Queue => "Loop: Q",
                },
                _ => btn.label(),
            };

            let b = CreateButton::new(btn.custom_id())
                .label(label)
                .emoji(serenity::model::channel::ReactionType::Unicode(
                    btn.emoji().to_owned(),
                ))
                .style(style)
                .disabled(disabled);
            buttons.push(b);
        }
        rows.push(CreateActionRow::Buttons(buttons));
    }

    rows
}

/// Ephemeral Filters submenu select menu (all 10 DSP presets including Reset).
pub fn build_filters_menu(snapshot: &PlayerSnapshot) -> CreateActionRow {
    let options: Vec<CreateSelectMenuOption> = FilterPreset::ALL
        .iter()
        .map(|preset| {
            let active = snapshot.filters.presets.contains(preset);
            CreateSelectMenuOption::new(
                if active {
                    format!("{} (Active)", preset.label())
                } else {
                    preset.label().to_owned()
                },
                preset.as_str(),
            )
            .default_selection(active)
        })
        .collect();

    CreateActionRow::SelectMenu(
        CreateSelectMenu::new(FILTER_SELECT_ID, CreateSelectMenuKind::String { options })
            .placeholder("Toggle an audio filter preset"),
    )
}

/// Ephemeral Voice Effects submenu (Pitch, Speed, Rate, Reset).
pub fn build_voice_effects_menu() -> CreateActionRow {
    let options = vec![
        CreateSelectMenuOption::new("Adjust Pitch / Speed / Rate", "custom")
            .description("Open modal to fine-tune voice DSP multipliers (0.5 – 2.0)"),
        CreateSelectMenuOption::new("Pitch Up (+15%)", "pitch_up"),
        CreateSelectMenuOption::new("Pitch Down (-15%)", "pitch_down"),
        CreateSelectMenuOption::new("Speed Up (+20%)", "speed_up"),
        CreateSelectMenuOption::new("Reset Voice Effects", "reset"),
    ];
    CreateActionRow::SelectMenu(
        CreateSelectMenu::new(
            VOICE_EFFECTS_SELECT_ID,
            CreateSelectMenuKind::String { options },
        )
        .placeholder("Choose a voice effect"),
    )
}

/// Modal for precise Pitch, Speed, and Rate adjustments.
pub fn build_voice_effects_modal(current: &ripple_types::VoiceEffects) -> CreateModal {
    let pitch = CreateInputText::new(InputTextStyle::Short, "Pitch (0.5 – 2.0)", "pitch")
        .value(format!("{:.2}", current.pitch))
        .max_length(5)
        .required(true);
    let speed = CreateInputText::new(InputTextStyle::Short, "Speed (0.5 – 2.0)", "speed")
        .value(format!("{:.2}", current.speed))
        .max_length(5)
        .required(true);
    let rate = CreateInputText::new(InputTextStyle::Short, "Rate (0.5 – 2.0)", "rate")
        .value(format!("{:.2}", current.rate))
        .max_length(5)
        .required(true);

    CreateModal::new(VOICE_EFFECTS_MODAL_ID, "Voice Effects (DSP)").components(vec![
        CreateActionRow::InputText(pitch),
        CreateActionRow::InputText(speed),
        CreateActionRow::InputText(rate),
    ])
}

/// Ephemeral Settings submenu covering all 8 music dashboard settings.
pub fn build_settings_menu(cfg: &GuildConfigDto) -> CreateActionRow {
    build_settings_menu_with_panel(cfg, LoopMode::Off, true)
}

pub fn build_settings_menu_with_panel(
    cfg: &GuildConfigDto,
    loop_mode: LoopMode,
    auto_reposition: bool,
) -> CreateActionRow {
    let options = vec![
        CreateSelectMenuOption::new(
            format!("Default Volume ({}%)", cfg.default_volume),
            "default_volume",
        )
        .description("Set default volume for new player sessions"),
        CreateSelectMenuOption::new(
            format!(
                "Autoplay: {}",
                if cfg.autoplay_enabled { "On" } else { "Off" }
            ),
            "toggle_autoplay",
        ),
        CreateSelectMenuOption::new(format!("Loop Mode: {}", loop_mode.label()), "cycle_loop")
            .description("Cycle Off → Track → Queue"),
        CreateSelectMenuOption::new(
            format!("DJ Mode: {}", if cfg.dj_mode { "On" } else { "Off" }),
            "toggle_dj_mode",
        ),
        CreateSelectMenuOption::new(
            format!(
                "Vote Skip: {}",
                if cfg.vote_skip_enabled { "On" } else { "Off" }
            ),
            "toggle_vote_skip",
        ),
        CreateSelectMenuOption::new(
            format!("24/7 Mode: {}", if cfg.stay_247 { "On" } else { "Off" }),
            "toggle_247",
        ),
        CreateSelectMenuOption::new("Dashboard Channel", "dashboard_channel")
            .description("Use /panel move <channel> to change the active panel channel"),
        CreateSelectMenuOption::new(
            format!(
                "Auto-Reposition: {}",
                if auto_reposition { "On" } else { "Off" }
            ),
            "toggle_auto_reposition",
        )
        .description("Move dashboard to bottom when tracks are added"),
    ];
    CreateActionRow::SelectMenu(
        CreateSelectMenu::new(SETTINGS_SELECT_ID, CreateSelectMenuKind::String { options })
            .placeholder("Configure server playback settings"),
    )
}

pub fn build_default_volume_modal(current: u8) -> CreateModal {
    let vol = CreateInputText::new(InputTextStyle::Short, "Default Volume (0 – 150)", "volume")
        .value(current.to_string())
        .max_length(3)
        .required(true);
    CreateModal::new(SETTINGS_VOLUME_MODAL_ID, "Default Server Volume")
        .components(vec![CreateActionRow::InputText(vol)])
}

/// Coalesces routine progress updates to ~6s per guild while letting critical state changes
/// update immediately.
#[derive(Clone, Default)]
pub struct PanelUpdateCoalescer {
    last_edit: Arc<DashMap<u64, Instant>>,
    last_revision: Arc<DashMap<u64, u64>>,
}

impl std::fmt::Debug for PanelUpdateCoalescer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PanelUpdateCoalescer")
            .field("tracked_guilds", &self.last_edit.len())
            .finish()
    }
}

impl PanelUpdateCoalescer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn should_edit(&self, guild_id: u64, revision: u64, force_significant: bool) -> bool {
        let now = Instant::now();
        if force_significant {
            self.last_edit.insert(guild_id, now);
            self.last_revision.insert(guild_id, revision);
            return true;
        }
        if let Some(prev_rev) = self.last_revision.get(&guild_id) {
            if revision > *prev_rev {
                drop(prev_rev);
                self.last_edit.insert(guild_id, now);
                self.last_revision.insert(guild_id, revision);
                return true;
            }
        }
        match self.last_edit.get(&guild_id) {
            Some(last) if last.elapsed() < Duration::from_secs(PROGRESS_DEBOUNCE_SECS) => false,
            _ => {
                self.last_edit.insert(guild_id, now);
                self.last_revision.insert(guild_id, revision);
                true
            }
        }
    }

    pub fn clear_guild(&self, guild_id: u64) {
        self.last_edit.remove(&guild_id);
        self.last_revision.remove(&guild_id);
    }
}

/// Builds the branded locked-feature embed returned when a non-owner attempts
/// to access a Premium-gated feature.
pub fn build_locked_feature_embed(
    feature_name: &str,
    required_plan: &str,
    current_plan: &str,
) -> CreateEmbed {
    CreateEmbed::new()
        .title("🔒 Premium Feature")
        .description("This feature is available with Premium.")
        .color(colors::ELECTRIC_BLUE)
        .field("Feature", feature_name, false)
        .field("Required Plan", required_plan, true)
        .field("Current Plan", current_plan, true)
        .footer(CreateEmbedFooter::new("Ripple • Entitlements"))
}

/// Builds the locked-feature action row with `Explore Premium` and `View Features`.
/// Uses link buttons only when URLs are explicitly configured.
pub fn build_locked_feature_buttons(
    upgrade_url: Option<&str>,
    support_url: Option<&str>,
) -> Vec<CreateActionRow> {
    let explore = match upgrade_url {
        Some(url) if url.starts_with("https://") || url.starts_with("http://") => {
            CreateButton::new_link(url).label("Explore Premium")
        }
        _ => CreateButton::new(PREMIUM_EXPLORE_BTN_ID)
            .label("Explore Premium")
            .style(ButtonStyle::Primary),
    };
    let view = match support_url {
        Some(url) if url.starts_with("https://") || url.starts_with("http://") => {
            CreateButton::new_link(url).label("View Features")
        }
        _ => CreateButton::new(PREMIUM_VIEW_FEATURES_BTN_ID)
            .label("View Features")
            .style(ButtonStyle::Secondary),
    };
    vec![CreateActionRow::Buttons(vec![explore, view])]
}

/// Embed listing only currently implemented (`Available`) Free and Premium features.
/// Planned features are intentionally omitted so they are never advertised as live.
pub fn build_available_features_embed() -> CreateEmbed {
    let avail = available_features();
    let free_list = avail
        .iter()
        .filter(|f| f.required_tier == EntitlementTier::Free)
        .map(|f| format!("• **{}** — {}", f.display_name, f.description))
        .collect::<Vec<_>>()
        .join("\n");
    let prem_list = avail
        .iter()
        .filter(|f| f.required_tier == EntitlementTier::Premium)
        .map(|f| format!("• **{}** — {}", f.display_name, f.description))
        .collect::<Vec<_>>()
        .join("\n");

    CreateEmbed::new()
        .title("Ripple Available Features")
        .description("Only features currently implemented on this instance are listed below.")
        .color(colors::CYAN_ACCENT)
        .field(
            "Free Plan",
            if free_list.is_empty() {
                "None".to_owned()
            } else {
                free_list
            },
            false,
        )
        .field(
            "Premium Plan",
            if prem_list.is_empty() {
                "None currently enabled".to_owned()
            } else {
                prem_list
            },
            false,
        )
}

fn render_progress_bar(pos_ms: u64, len_ms: u64, is_stream: bool) -> String {
    if is_stream || len_ms == 0 {
        return "🔴 `▬▬▬▬▬▬▬▬▬▬▬▬ LIVE`".to_owned();
    }
    let width = 14usize;
    let ratio = (pos_ms as f64 / len_ms as f64).clamp(0.0, 1.0);
    let idx = (ratio * (width - 1) as f64).round() as usize;
    let mut bar = String::with_capacity(width * 4);
    for i in 0..width {
        if i == idx {
            bar.push('🔘');
        } else {
            bar.push('▬');
        }
    }
    bar
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn exact_3x5_grid_and_15_unique_ids() {
        assert_eq!(PanelButton::ROWS.len(), 3);
        let mut seen = HashSet::new();
        for row in PanelButton::ROWS {
            assert_eq!(row.len(), 5);
            for btn in row {
                assert!(seen.insert(btn.custom_id()));
                assert_eq!(PanelButton::from_custom_id(btn.custom_id()), Some(btn));
            }
        }
        assert_eq!(seen.len(), 15);
    }

    #[test]
    fn panel_components_have_select_plus_3_button_rows() {
        let snap = PlayerSnapshot::empty("12345");
        let rows = build_panel_components(&snap, &[], false);
        assert_eq!(rows.len(), 4);
        assert!(matches!(rows[0], CreateActionRow::SelectMenu(_)));
        for row in &rows[1..] {
            match row {
                CreateActionRow::Buttons(btns) => assert_eq!(btns.len(), 5),
                _ => panic!("expected button row"),
            }
        }
    }

    #[test]
    fn locked_feature_response_format_and_buttons() {
        let embed_json = serde_json::to_value(build_locked_feature_embed(
            "Extended Log Retention (90 Days)",
            "Premium",
            "Free",
        ))
        .unwrap();
        assert_eq!(embed_json["title"], "🔒 Premium Feature");
        assert_eq!(
            embed_json["description"],
            "This feature is available with Premium."
        );

        let rows = build_locked_feature_buttons(None, None);
        assert_eq!(rows.len(), 1);
        match &rows[0] {
            CreateActionRow::Buttons(btns) => assert_eq!(btns.len(), 2),
            _ => panic!("expected buttons row"),
        }

        // Verify planned features are never advertised in build_available_features_embed()
        let avail_json = serde_json::to_string(&build_available_features_embed()).unwrap();
        assert!(!avail_json.contains("Custom Bot Avatar"));
        assert!(avail_json.contains("Extended Log Retention"));
    }

    #[test]
    fn music_dashboard_layout_empty_active_and_avatar_fallback() {
        let mut empty = PlayerSnapshot::empty("12345");
        empty.connected = false;
        let empty_json = serde_json::to_string(&build_now_playing_embed_with_avatar(
            &empty,
            Some("https://cdn.discordapp.com/avatars/bot/a.png"),
        ))
        .unwrap();
        assert!(empty_json.contains("RIPPLE • MUSIC PLAYER"));
        assert!(empty_json.contains("NOW PLAYING"));
        assert!(empty_json.contains("PLAYBACK"));
        assert!(empty_json.contains("UP NEXT"));
        assert!(empty_json.contains("Disconnected"));
        assert!(empty_json.contains("https://cdn.discordapp.com/avatars/bot/a.png"));

        // Active track with clickable URL, remaining queue duration, and 8-item settings menu
        let t = TrackInfo {
            entry_id: "e1".to_owned(),
            encoded: "enc1".to_owned(),
            identifier: "id1".to_owned(),
            title: "Electric Wave".to_owned(),
            author: "Synth Artist".to_owned(),
            length_ms: 210_000,
            is_stream: false,
            is_seekable: true,
            uri: Some("https://example.com/song".to_owned()),
            artwork_url: None,
            source: ripple_types::TrackSource::Youtube,
            requester_id: "99".to_owned(),
            requester_name: "Harsh".to_owned(),
            added_at: chrono::Utc::now(),
        };
        let mut active = PlayerSnapshot::empty("12345");
        active.connected = true;
        active.playing = true;
        active.current = Some(t.clone());
        active.queue = vec![t];
        let active_json = serde_json::to_string(&build_now_playing_embed_with_avatar(
            &active,
            Some("https://cdn.discordapp.com/avatars/bot/a.png"),
        ))
        .unwrap();
        assert!(active_json.contains("[Electric Wave](https://example.com/song)"));
        assert!(active_json.contains("03:30"));
        assert!(active_json.contains("Harsh"));

        let cfg = GuildConfigDto {
            guild_id: "12345".to_owned(),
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
            updated_at: chrono::Utc::now(),
        };
        let settings_json =
            serde_json::to_string(&build_settings_menu_with_panel(&cfg, LoopMode::Track, true))
                .unwrap();
        for key in [
            "default_volume",
            "toggle_autoplay",
            "cycle_loop",
            "toggle_dj_mode",
            "toggle_vote_skip",
            "toggle_247",
            "dashboard_channel",
            "toggle_auto_reposition",
        ] {
            assert!(settings_json.contains(key), "Missing setting {key}");
        }
    }
}
