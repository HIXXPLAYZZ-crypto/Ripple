//! Authoritative Discord Music Dashboard synchronization, atomic repositioning,
//! restart recovery, suggestion warming, and single-worker progress updater.

use ripple_audio::TrackLoadResult;
use ripple_components::{build_now_playing_embed_with_avatar, build_panel_components};
use ripple_core::{resolve_panel_channel, PanelRef, RippleCore};
use ripple_types::{PlayerSnapshot, PANEL_VERSION};
use serenity::builder::{CreateMessage, EditMessage};
use serenity::http::Http;
use serenity::model::id::{ChannelId, MessageId};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tracing::{debug, warn};

/// Loads the authoritative `PanelRef` (cache first, PostgreSQL fallback for restart recovery).
pub async fn load_panel_ref(core: &RippleCore, guild_id: u64) -> Option<PanelRef> {
    if let Some(pref) = core.cache.get_panel_ref(guild_id).await {
        return Some(pref);
    }
    match core.db.get_control_panel(guild_id as i64).await {
        Ok(Some(row)) => {
            let pref = PanelRef {
                channel_id: row.channel_id.max(0) as u64,
                message_id: row.message_id.max(0) as u64,
                revision: row.revision.max(1) as u64,
                enabled: row.enabled,
                auto_reposition: row.auto_reposition,
            };
            core.cache.set_panel_ref(guild_id, pref.clone()).await;
            Some(pref)
        }
        _ => None,
    }
}

/// Exact 8-step atomic dashboard repositioning:
/// 1. Serialize per guild with `panel_coord.guild_lock(guild_id)`
/// 2. Respect enabled & auto-reposition flags + burst coalescing
/// 3. Resolve target channel: configured music channel → active VC text chat → command channel
/// 4. Read latest authoritative player snapshot + cached deduplicated suggestions
/// 5. Send replacement dashboard as a new message
/// 6. Persist new `(guild_id, channel_id, message_id, revision)` in PostgreSQL + Redis/Moka
/// 7. Delete previous bot-owned dashboard ONLY after replacement succeeds & persists
/// 8. Retain existing dashboard if replacement fails (never deletes user messages)
pub async fn reposition_panel(
    core: &RippleCore,
    http: &Arc<Http>,
    guild_id: u64,
    active_vc_id: Option<u64>,
    command_channel_id: Option<u64>,
    force: bool,
) {
    let lock = core.panel_coord.guild_lock(guild_id);
    let _guard = lock.lock().await;

    let existing = load_panel_ref(core, guild_id).await;
    if let Some(ref p) = existing {
        if !p.enabled {
            return;
        }
        if !force && !p.auto_reposition {
            drop(_guard);
            edit_active_panel(core, http, guild_id).await;
            return;
        }
    }

    if !core.panel_coord.claim_reposition_slot(guild_id, force) {
        debug!(guild_id, "Coalesced rapid panel reposition");
        return;
    }

    let cfg = core.get_guild_config(guild_id).await;
    let configured_ch = cfg
        .music_channel_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok());
    let Some(target_ch_id) = resolve_panel_channel(configured_ch, active_vc_id, command_channel_id)
    else {
        return;
    };

    let snapshot = core
        .players
        .snapshot_for(guild_id)
        .await
        .unwrap_or_else(|| PlayerSnapshot::empty(guild_id.to_string()));
    let (_, _, bot_avatar_url) = core.shard_stats.bot_identity();

    let seed_key = snapshot
        .current
        .as_ref()
        .map(|t| format!("seed:{}", t.identifier))
        .unwrap_or_default();
    let suggestions = if seed_key.is_empty() {
        Vec::new()
    } else {
        core.panel_coord
            .get_filtered_suggestions(&seed_key, snapshot.current.as_ref(), &snapshot.queue)
            .await
    };

    let embed = build_now_playing_embed_with_avatar(&snapshot, bot_avatar_url.as_deref());
    let components = build_panel_components(&snapshot, &suggestions, false);
    let create = CreateMessage::new().embed(embed).components(components);

    // Send replacement first; retain old panel on any error.
    let new_msg = match ChannelId::new(target_ch_id)
        .send_message(http, create)
        .await
    {
        Ok(m) => m,
        Err(e) => {
            warn!(guild_id, channel_id = target_ch_id, error = %e, "Failed to post replacement music dashboard; keeping existing panel");
            return;
        }
    };

    let new_rev = core
        .db
        .upsert_control_panel_full(
            guild_id as i64,
            target_ch_id as i64,
            new_msg.id.get() as i64,
            PANEL_VERSION,
            Some(&core.instance_id),
        )
        .await
        .unwrap_or_else(|_| {
            existing
                .as_ref()
                .map(|p| p.revision.saturating_add(1))
                .unwrap_or(1) as i64
        }) as u64;

    let new_ref = PanelRef {
        channel_id: target_ch_id,
        message_id: new_msg.id.get(),
        revision: new_rev,
        enabled: existing.as_ref().map(|p| p.enabled).unwrap_or(true),
        auto_reposition: existing.as_ref().map(|p| p.auto_reposition).unwrap_or(true),
    };
    core.cache.set_panel_ref(guild_id, new_ref).await;

    // Only delete previous bot-owned dashboard AFTER replacement is persisted.
    if let Some(old) = existing {
        if old.channel_id != 0 && old.message_id != 0 && old.message_id != new_msg.id.get() {
            let old_ch = ChannelId::new(old.channel_id);
            let old_msg = MessageId::new(old.message_id);
            let _ = old_ch.delete_message(http, old_msg).await;
        }
    }

    // Ensure progress worker runs while actively playing (stops automatically on pause/idle).
    if snapshot.playing && !snapshot.paused && snapshot.current.is_some() {
        ensure_progress_worker(core.clone(), http.clone(), guild_id);
    } else {
        core.panel_coord.stop_progress_worker(guild_id);
    }

    // Warm suggestions asynchronously without delaying playback.
    if let Some(seed) = snapshot.current.as_ref() {
        warm_suggestions_async(core.clone(), seed.identifier.clone(), seed.author.clone());
    }
}

/// Edits the authoritative panel in place (used for pause/resume/skip/vol/seek/filter/progress).
/// If the message was deleted externally, automatically recreates it when enabled.
pub async fn edit_active_panel(core: &RippleCore, http: &Arc<Http>, guild_id: u64) {
    let Some(pref) = load_panel_ref(core, guild_id).await else {
        return;
    };
    if !pref.enabled || pref.channel_id == 0 || pref.message_id == 0 {
        return;
    }

    let snapshot = core
        .players
        .snapshot_for(guild_id)
        .await
        .unwrap_or_else(|| PlayerSnapshot::empty(guild_id.to_string()));
    let (_, _, bot_avatar_url) = core.shard_stats.bot_identity();

    let seed_key = snapshot
        .current
        .as_ref()
        .map(|t| format!("seed:{}", t.identifier))
        .unwrap_or_default();
    let suggestions = if seed_key.is_empty() {
        Vec::new()
    } else {
        core.panel_coord
            .get_filtered_suggestions(&seed_key, snapshot.current.as_ref(), &snapshot.queue)
            .await
    };

    let embed = build_now_playing_embed_with_avatar(&snapshot, bot_avatar_url.as_deref());
    let components = build_panel_components(&snapshot, &suggestions, false);
    let edit = EditMessage::new().embed(embed).components(components);

    match ChannelId::new(pref.channel_id)
        .edit_message(http, MessageId::new(pref.message_id), edit)
        .await
    {
        Ok(_) => {
            if snapshot.playing && !snapshot.paused && snapshot.current.is_some() {
                ensure_progress_worker(core.clone(), http.clone(), guild_id);
            } else {
                core.panel_coord.stop_progress_worker(guild_id);
            }
        }
        Err(serenity::Error::Http(ref http_err)) => {
            if matches!(
                http_err.status_code(),
                Some(serenity::http::StatusCode::NOT_FOUND)
            ) {
                debug!(guild_id, "Music dashboard message deleted; recreating");
                let vc = snapshot
                    .voice_channel_id
                    .as_deref()
                    .and_then(|s| s.parse::<u64>().ok());
                Box::pin(reposition_panel(
                    core,
                    http,
                    guild_id,
                    vc,
                    Some(pref.channel_id),
                    true,
                ))
                .await;
            }
        }
        Err(e) => {
            debug!(guild_id, error = %e, "Panel edit failed");
        }
    }
}

/// Starts at most one 6-second progress updater per active guild.
/// Stops automatically when playback pauses, ends, becomes idle, or disconnects.
pub fn ensure_progress_worker(core: RippleCore, http: Arc<Http>, guild_id: u64) {
    let Some(stop_flag) = core.panel_coord.start_progress_worker(guild_id) else {
        return;
    };
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(6));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await; // skip immediate tick

        loop {
            ticker.tick().await;
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            let Some(snap) = core.players.snapshot_for(guild_id).await else {
                break;
            };
            if !snap.playing || snap.paused || snap.current.is_none() || !snap.connected {
                break;
            }
            edit_active_panel(&core, &http, guild_id).await;
        }
        core.panel_coord.remove_progress_worker(guild_id);
    });
}

/// Resolves related recommendations in the background and caches them without delaying playback.
pub fn warm_suggestions_async(core: RippleCore, seed_track_id: String, seed_author: String) {
    let seed_key = format!("seed:{seed_track_id}");
    tokio::spawn(async move {
        if !core
            .panel_coord
            .get_filtered_suggestions(&seed_key, None, &[])
            .await
            .is_empty()
        {
            return;
        }
        if seed_author.trim().is_empty() {
            return;
        }
        if let Ok(TrackLoadResult::Search(tracks)) = core
            .nodes
            .load_tracks(&format!("ytmsearch:{seed_author} mix"), "0", "Suggested")
            .await
        {
            if !tracks.is_empty() {
                core.panel_coord.cache_suggestions(seed_key, tracks).await;
            }
        }
    });
}
