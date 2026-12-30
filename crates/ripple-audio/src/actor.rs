//! Bounded Tokio actor/mailbox player architecture.
//! Each active guild receives exactly ONE serialized `PlayerActor` task preventing
//! queue corruption, split-brain updates, and lock contention across network calls.

use chrono::Utc;
use dashmap::DashMap;
use rand::seq::SliceRandom;
use ripple_telemetry::METRICS;
use ripple_types::{
    ActiveFilters, FilterPreset, LoopMode, PlayerSnapshot, RippleError, RippleResult, TrackInfo,
    VoiceEffects,
};
use serde_json::json;
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, warn};

use crate::filters::{build_lavalink_filters_payload, toggle_filter_preset};
use crate::nodes::LavalinkNodePool;

pub const ACTOR_MAILBOX_CAPACITY: usize = 64;
pub const MAX_QUEUE_LIMIT: usize = 500;
pub const MAX_HISTORY_LIMIT: usize = 50;
pub const IDLE_TIMEOUT_SECS: u64 = 900; // 15 min idle cleanup when not 24/7

#[derive(Debug)]
pub enum PlayerActorCommand {
    Enqueue {
        tracks: Vec<TrackInfo>,
        dedup: bool,
        reply: oneshot::Sender<RippleResult<(usize, PlayerSnapshot)>>,
    },
    Pause {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Resume {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Skip {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Previous {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Stop {
        disconnect: bool,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Replay {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Shuffle {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Clear {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetVolume {
        volume: u8,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Seek {
        position_ms: u64,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SeekRelative {
        delta_ms: i64,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetLoop {
        mode: LoopMode,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    CycleLoop {
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetAutoplay {
        enabled: bool,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetStay247 {
        enabled: bool,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Remove {
        index: usize,
        reply: oneshot::Sender<RippleResult<(TrackInfo, PlayerSnapshot)>>,
    },
    Move {
        from: usize,
        to: usize,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    Jump {
        index: usize,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    ToggleFilter {
        preset: FilterPreset,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetVoiceEffects {
        effects: VoiceEffects,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetChannels {
        voice_channel_id: Option<String>,
        text_channel_id: Option<String>,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    SetFencingToken {
        token: u64,
        reply: oneshot::Sender<RippleResult<()>>,
    },
    RestoreSnapshot {
        snapshot: Box<PlayerSnapshot>,
        reply: oneshot::Sender<RippleResult<PlayerSnapshot>>,
    },
    GetSnapshot {
        reply: oneshot::Sender<PlayerSnapshot>,
    },
    /// Internal / Lavalink event notifications
    TrackEnded {
        track_identifier: String,
        reason: String,
        position_ms: u64,
    },
    TrackStuck {
        track_identifier: String,
    },
    UpdatePosition {
        position_ms: u64,
    },
}

struct PlayerState {
    guild_id: String,
    revision: u64,
    fencing_token: u64,
    node_name: String,
    connected: bool,
    voice_channel_id: Option<String>,
    text_channel_id: Option<String>,
    playing: bool,
    paused: bool,
    position_ms: u64,
    volume: u8,
    loop_mode: LoopMode,
    autoplay: bool,
    stay_247: bool,
    current: Option<TrackInfo>,
    queue: VecDeque<TrackInfo>,
    history: VecDeque<TrackInfo>,
    filters: ActiveFilters,
    last_activity: Instant,
    processed_event_ids: HashSet<String>,
}

impl PlayerState {
    fn new(guild_id: String, fencing_token: u64, default_volume: u8) -> Self {
        Self {
            guild_id,
            revision: 1,
            fencing_token,
            node_name: String::new(),
            connected: false,
            voice_channel_id: None,
            text_channel_id: None,
            playing: false,
            paused: false,
            position_ms: 0,
            volume: default_volume.clamp(0, 150),
            loop_mode: LoopMode::Off,
            autoplay: false,
            stay_247: false,
            current: None,
            queue: VecDeque::new(),
            history: VecDeque::new(),
            filters: ActiveFilters::default(),
            last_activity: Instant::now(),
            processed_event_ids: HashSet::new(),
        }
    }

    fn bump(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.last_activity = Instant::now();
    }

    fn snapshot(&self) -> PlayerSnapshot {
        PlayerSnapshot {
            guild_id: self.guild_id.clone(),
            revision: self.revision,
            fencing_token: self.fencing_token,
            node_name: self.node_name.clone(),
            connected: self.connected,
            voice_channel_id: self.voice_channel_id.clone(),
            text_channel_id: self.text_channel_id.clone(),
            playing: self.playing,
            paused: self.paused,
            position_ms: self.position_ms,
            volume: self.volume,
            loop_mode: self.loop_mode,
            autoplay: self.autoplay,
            stay_247: self.stay_247,
            current: self.current.clone(),
            queue: self.queue.iter().cloned().collect(),
            history_size: self.history.len(),
            filters: self.filters.clone(),
            updated_at: Utc::now(),
        }
    }

    fn push_history(&mut self, track: TrackInfo) {
        if self.history.len() >= MAX_HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.history.push_back(track);
    }

    async fn sync_track_to_lavalink(&mut self, nodes: &LavalinkNodePool) {
        if let Some(track) = &self.current {
            let body = json!({
                "track": { "encoded": track.encoded },
                "position": self.position_ms,
                "volume": self.volume,
                "paused": self.paused,
                "filters": build_lavalink_filters_payload(&self.filters),
            });
            let preferred = (!self.node_name.is_empty()).then_some(self.node_name.as_str());
            if let Ok(used_node) = nodes.update_player(preferred, &self.guild_id, body).await {
                self.node_name = used_node;
            }
        } else {
            let body = json!({ "track": { "encoded": serde_json::Value::Null } });
            let preferred = (!self.node_name.is_empty()).then_some(self.node_name.as_str());
            let _ = nodes.update_player(preferred, &self.guild_id, body).await;
        }
    }

    async fn advance_track(&mut self, nodes: &LavalinkNodePool, manual_skip: bool) {
        if let Some(prev) = self.current.take() {
            if !manual_skip && self.loop_mode == LoopMode::Track {
                self.current = Some(prev);
                self.position_ms = 0;
                self.playing = true;
                self.paused = false;
                self.bump();
                self.sync_track_to_lavalink(nodes).await;
                return;
            }
            if !manual_skip && self.loop_mode == LoopMode::Queue {
                self.queue.push_back(prev.clone());
            }
            self.push_history(prev);
        }

        if let Some(next) = self.queue.pop_front() {
            self.current = Some(next);
            self.position_ms = 0;
            self.playing = true;
            self.paused = false;
        } else {
            self.playing = false;
            self.paused = false;
            self.position_ms = 0;
        }
        self.bump();
        self.sync_track_to_lavalink(nodes).await;
    }
}

#[derive(Clone, Debug)]
pub struct PlayerHandle {
    tx: mpsc::Sender<PlayerActorCommand>,
}

impl PlayerHandle {
    pub async fn send<R>(
        &self,
        make: impl FnOnce(oneshot::Sender<R>) -> PlayerActorCommand,
    ) -> RippleResult<R> {
        let (reply_tx, reply_rx) = oneshot::channel();
        tokio::time::timeout(Duration::from_secs(3), self.tx.send(make(reply_tx)))
            .await
            .map_err(|_| RippleError::Timeout("Player actor mailbox is busy".to_owned()))?
            .map_err(|_| RippleError::ServiceUnavailable("Player actor has stopped".to_owned()))?;
        tokio::time::timeout(Duration::from_secs(10), reply_rx)
            .await
            .map_err(|_| RippleError::Timeout("Player operation timed out".to_owned()))?
            .map_err(|_| RippleError::ServiceUnavailable("Player actor dropped reply".to_owned()))
    }

    pub async fn try_notify(&self, cmd: PlayerActorCommand) {
        if let Err(e) = self.tx.try_send(cmd) {
            debug!(error = %e, "Dropped non-critical player notification (backpressure)");
        }
    }

    pub async fn snapshot(&self) -> RippleResult<PlayerSnapshot> {
        self.send(|reply| PlayerActorCommand::GetSnapshot { reply })
            .await
    }
}

/// Manages active per-guild `PlayerActor` instances with bounded channels and idle cleanup.
#[derive(Clone)]
pub struct PlayerManager {
    nodes: LavalinkNodePool,
    actors: Arc<DashMap<u64, PlayerHandle>>,
    on_state_change: Option<Arc<dyn Fn(PlayerSnapshot) + Send + Sync>>,
}

impl std::fmt::Debug for PlayerManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerManager")
            .field("active_actors", &self.actors.len())
            .finish()
    }
}

impl PlayerManager {
    pub fn new(nodes: LavalinkNodePool) -> Self {
        Self {
            nodes,
            actors: Arc::new(DashMap::new()),
            on_state_change: None,
        }
    }

    pub fn with_state_listener(
        mut self,
        listener: Arc<dyn Fn(PlayerSnapshot) + Send + Sync>,
    ) -> Self {
        self.on_state_change = Some(listener);
        self
    }

    pub fn nodes(&self) -> &LavalinkNodePool {
        &self.nodes
    }

    pub fn active_player_count(&self) -> usize {
        self.actors.len()
    }

    pub fn get(&self, guild_id: u64) -> Option<PlayerHandle> {
        self.actors.get(&guild_id).map(|h| h.clone())
    }

    pub fn get_or_spawn(
        &self,
        guild_id: u64,
        fencing_token: u64,
        default_volume: u8,
    ) -> PlayerHandle {
        if let Some(existing) = self.actors.get(&guild_id) {
            return existing.clone();
        }
        let (tx, rx) = mpsc::channel(ACTOR_MAILBOX_CAPACITY);
        let handle = PlayerHandle { tx };
        self.actors.insert(guild_id, handle.clone());
        METRICS.active_players.set(self.actors.len() as f64);

        let actors = self.actors.clone();
        let nodes = self.nodes.clone();
        let listener = self.on_state_change.clone();

        tokio::spawn(async move {
            run_player_actor(guild_id, fencing_token, default_volume, rx, nodes, listener).await;
            actors.remove(&guild_id);
            METRICS.active_players.set(actors.len() as f64);
        });

        handle
    }

    pub async fn all_snapshots(&self) -> Vec<PlayerSnapshot> {
        let handles: Vec<PlayerHandle> = self.actors.iter().map(|e| e.value().clone()).collect();
        let mut out = Vec::with_capacity(handles.len());
        let mut total_q = 0usize;
        for h in handles {
            if let Ok(s) = h.snapshot().await {
                total_q += s.queue.len();
                out.push(s);
            }
        }
        METRICS.total_queue_tracks.set(total_q as f64);
        out
    }

    pub async fn snapshot_for(&self, guild_id: u64) -> Option<PlayerSnapshot> {
        let h = self.get(guild_id)?;
        h.snapshot().await.ok()
    }
}

async fn run_player_actor(
    guild_id: u64,
    fencing_token: u64,
    default_volume: u8,
    mut rx: mpsc::Receiver<PlayerActorCommand>,
    nodes: LavalinkNodePool,
    listener: Option<Arc<dyn Fn(PlayerSnapshot) + Send + Sync>>,
) {
    let mut state = PlayerState::new(guild_id.to_string(), fencing_token, default_volume);
    let emit = |s: &PlayerState| {
        if let Some(cb) = &listener {
            cb(s.snapshot());
        }
    };

    loop {
        let idle_wait = if state.stay_247 || state.playing {
            Duration::from_secs(IDLE_TIMEOUT_SECS)
        } else {
            Duration::from_secs(300)
        };

        let maybe_cmd = tokio::time::timeout(idle_wait, rx.recv()).await;
        let cmd = match maybe_cmd {
            Ok(Some(c)) => c,
            Ok(None) => break,
            Err(_) => {
                if !state.stay_247 && !state.playing && state.current.is_none() {
                    debug!(guild_id, "Cleaning up idle player actor");
                    if !state.node_name.is_empty() {
                        let _ = nodes
                            .destroy_player(&state.node_name, &state.guild_id)
                            .await;
                    }
                    break;
                }
                continue;
            }
        };

        match cmd {
            PlayerActorCommand::Enqueue {
                tracks,
                dedup,
                reply,
            } => {
                let mut added = 0usize;
                let existing_keys: HashSet<String> = state
                    .queue
                    .iter()
                    .map(TrackInfo::dedup_key)
                    .chain(state.current.iter().map(TrackInfo::dedup_key))
                    .collect();
                let mut seen = existing_keys;

                for t in tracks {
                    if state.queue.len() >= MAX_QUEUE_LIMIT {
                        break;
                    }
                    if dedup && !seen.insert(t.dedup_key()) {
                        continue;
                    }
                    state.queue.push_back(t);
                    added += 1;
                }

                if state.current.is_none() {
                    if let Some(first) = state.queue.pop_front() {
                        state.current = Some(first);
                        state.playing = true;
                        state.paused = false;
                        state.position_ms = 0;
                        state.connected = true;
                        state.sync_track_to_lavalink(&nodes).await;
                    }
                }
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok((added, snap)));
            }
            PlayerActorCommand::Pause { reply } => {
                if state.current.is_none() {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Nothing is playing.".to_owned(),
                    )));
                    continue;
                }
                state.paused = true;
                state.bump();
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "paused": true }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Resume { reply } => {
                if state.current.is_none() {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Nothing is playing.".to_owned(),
                    )));
                    continue;
                }
                state.paused = false;
                state.playing = true;
                state.bump();
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "paused": false }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Skip { reply } => {
                if state.current.is_none() && state.queue.is_empty() {
                    let _ = reply.send(Err(RippleError::Validation("Queue is empty.".to_owned())));
                    continue;
                }
                state.advance_track(&nodes, true).await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Previous { reply } => {
                let Some(prev) = state.history.pop_back() else {
                    let _ = reply.send(Err(RippleError::Validation(
                        "No previous track in history.".to_owned(),
                    )));
                    continue;
                };
                if let Some(cur) = state.current.take() {
                    state.queue.push_front(cur);
                }
                state.current = Some(prev);
                state.position_ms = 0;
                state.playing = true;
                state.paused = false;
                state.bump();
                state.sync_track_to_lavalink(&nodes).await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Stop { disconnect, reply } => {
                state.current = None;
                state.queue.clear();
                state.playing = false;
                state.paused = false;
                state.position_ms = 0;
                if disconnect && !state.stay_247 {
                    state.connected = false;
                    state.voice_channel_id = None;
                    if !state.node_name.is_empty() {
                        let _ = nodes
                            .destroy_player(&state.node_name, &state.guild_id)
                            .await;
                    }
                } else {
                    state.sync_track_to_lavalink(&nodes).await;
                }
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Replay { reply } => {
                if state.current.is_none() {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Nothing is playing.".to_owned(),
                    )));
                    continue;
                }
                state.position_ms = 0;
                state.paused = false;
                state.bump();
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "position": 0, "paused": false }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Shuffle { reply } => {
                let mut vec: Vec<TrackInfo> = state.queue.drain(..).collect();
                vec.shuffle(&mut rand::thread_rng());
                state.queue = vec.into_iter().collect();
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Clear { reply } => {
                state.queue.clear();
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetVolume { volume, reply } => {
                state.volume = volume.clamp(0, 150);
                state.bump();
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "volume": state.volume }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Seek { position_ms, reply } => {
                let Some(cur) = &state.current else {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Nothing is playing.".to_owned(),
                    )));
                    continue;
                };
                if cur.is_stream || !cur.is_seekable {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Cannot seek a live stream.".to_owned(),
                    )));
                    continue;
                }
                let clamped = position_ms.min(cur.length_ms);
                state.position_ms = clamped;
                state.bump();
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "position": clamped }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SeekRelative { delta_ms, reply } => {
                let Some(cur) = &state.current else {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Nothing is playing.".to_owned(),
                    )));
                    continue;
                };
                if cur.is_stream || !cur.is_seekable {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Cannot seek a live stream.".to_owned(),
                    )));
                    continue;
                }
                let target = if delta_ms >= 0 {
                    state.position_ms.saturating_add(delta_ms as u64)
                } else {
                    state.position_ms.saturating_sub(delta_ms.unsigned_abs())
                }
                .min(cur.length_ms);
                state.position_ms = target;
                state.bump();
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "position": target }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetLoop { mode, reply } => {
                state.loop_mode = mode;
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::CycleLoop { reply } => {
                state.loop_mode = state.loop_mode.cycle();
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetAutoplay { enabled, reply } => {
                state.autoplay = enabled;
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetStay247 { enabled, reply } => {
                state.stay_247 = enabled;
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Remove { index, reply } => {
                if index >= state.queue.len() {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Queue position out of range.".to_owned(),
                    )));
                    continue;
                }
                if let Some(removed) = state.queue.remove(index) {
                    state.bump();
                    let snap = state.snapshot();
                    emit(&state);
                    let _ = reply.send(Ok((removed, snap)));
                } else {
                    let _ = reply.send(Err(RippleError::NotFound("Track not found.".to_owned())));
                }
            }
            PlayerActorCommand::Move { from, to, reply } => {
                let len = state.queue.len();
                if from >= len || to >= len {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Queue indices out of range.".to_owned(),
                    )));
                    continue;
                }
                if let Some(item) = state.queue.remove(from) {
                    state.queue.insert(to, item);
                    state.bump();
                }
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::Jump { index, reply } => {
                if index >= state.queue.len() {
                    let _ = reply.send(Err(RippleError::Validation(
                        "Queue position out of range.".to_owned(),
                    )));
                    continue;
                }
                if let Some(prev) = state.current.take() {
                    state.push_history(prev);
                }
                for _ in 0..index {
                    if let Some(skipped) = state.queue.pop_front() {
                        state.push_history(skipped);
                    }
                }
                state.current = state.queue.pop_front();
                state.position_ms = 0;
                state.playing = state.current.is_some();
                state.paused = false;
                state.bump();
                state.sync_track_to_lavalink(&nodes).await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::ToggleFilter { preset, reply } => {
                toggle_filter_preset(&mut state.filters, preset);
                state.bump();
                let payload = build_lavalink_filters_payload(&state.filters);
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "filters": payload }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetVoiceEffects { mut effects, reply } => {
                effects.clamp_safe();
                state.filters.voice_effects = effects;
                state.bump();
                let payload = build_lavalink_filters_payload(&state.filters);
                let _ = nodes
                    .update_player(
                        (!state.node_name.is_empty()).then_some(state.node_name.as_str()),
                        &state.guild_id,
                        json!({ "filters": payload }),
                    )
                    .await;
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetChannels {
                voice_channel_id,
                text_channel_id,
                reply,
            } => {
                if voice_channel_id.is_some() {
                    state.voice_channel_id = voice_channel_id;
                    state.connected = true;
                }
                if text_channel_id.is_some() {
                    state.text_channel_id = text_channel_id;
                }
                state.bump();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::SetFencingToken { token, reply } => {
                if token < state.fencing_token {
                    let _ = reply.send(Err(RippleError::Conflict(
                        "Stale fencing token rejected".to_owned(),
                    )));
                } else {
                    state.fencing_token = token;
                    let _ = reply.send(Ok(()));
                }
            }
            PlayerActorCommand::RestoreSnapshot { snapshot, reply } => {
                state.voice_channel_id = snapshot.voice_channel_id;
                state.text_channel_id = snapshot.text_channel_id;
                state.volume = snapshot.volume.clamp(0, 150);
                state.loop_mode = snapshot.loop_mode;
                state.autoplay = snapshot.autoplay;
                state.stay_247 = snapshot.stay_247;
                state.current = snapshot.current;
                state.queue = snapshot.queue.into_iter().collect();
                state.position_ms = snapshot.position_ms;
                state.paused = snapshot.paused;
                state.filters = snapshot.filters;
                state.bump();
                METRICS
                    .player_recoveries_total
                    .with_label_values(&["restored"])
                    .inc();
                let snap = state.snapshot();
                emit(&state);
                let _ = reply.send(Ok(snap));
            }
            PlayerActorCommand::GetSnapshot { reply } => {
                let _ = reply.send(state.snapshot());
            }
            PlayerActorCommand::TrackEnded {
                track_identifier,
                reason,
                position_ms,
            } => {
                // Reject stale track-end events that don't match the currently playing track.
                let dedup_key = format!("end:{track_identifier}:{position_ms}:{reason}");
                if !state.processed_event_ids.insert(dedup_key) {
                    continue;
                }
                if state.processed_event_ids.len() > 200 {
                    state.processed_event_ids.clear();
                }
                if state
                    .current
                    .as_ref()
                    .map(|c| c.identifier != track_identifier)
                    .unwrap_or(true)
                {
                    continue;
                }
                if reason == "replaced" {
                    continue;
                }
                state.advance_track(&nodes, false).await;
                emit(&state);
            }
            PlayerActorCommand::TrackStuck { track_identifier } => {
                if state
                    .current
                    .as_ref()
                    .map(|c| c.identifier == track_identifier)
                    .unwrap_or(false)
                {
                    warn!(
                        guild_id,
                        track_identifier, "Stuck track detected; recovering by advancing"
                    );
                    METRICS
                        .player_recoveries_total
                        .with_label_values(&["stuck_skip"])
                        .inc();
                    state.advance_track(&nodes, true).await;
                    emit(&state);
                }
            }
            PlayerActorCommand::UpdatePosition { position_ms } => {
                state.position_ms = position_ms;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn fake_track(id: &str, title: &str) -> TrackInfo {
        TrackInfo {
            entry_id: Uuid::now_v7().to_string(),
            encoded: format!("enc-{id}"),
            identifier: id.to_owned(),
            title: title.to_owned(),
            author: "Ripple Artist".to_owned(),
            length_ms: 180_000,
            is_stream: false,
            is_seekable: true,
            uri: None,
            artwork_url: None,
            source: ripple_types::TrackSource::Youtube,
            requester_id: "1".to_owned(),
            requester_name: "Tester".to_owned(),
            added_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn serialized_queue_operations_and_dedup() {
        let mgr = PlayerManager::new(LavalinkNodePool::new(vec![]));
        let handle = mgr.get_or_spawn(123, 1, 80);

        let (added, snap) = handle
            .send(|reply| PlayerActorCommand::Enqueue {
                tracks: vec![
                    fake_track("a", "Track A"),
                    fake_track("a", "Track A dup"),
                    fake_track("b", "Track B"),
                    fake_track("c", "Track C"),
                ],
                dedup: true,
                reply,
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(added, 3);
        assert_eq!(snap.current.as_ref().unwrap().identifier, "a");
        assert_eq!(snap.queue.len(), 2);

        // Move track C (idx 1) to front (idx 0)
        let snap = handle
            .send(|reply| PlayerActorCommand::Move {
                from: 1,
                to: 0,
                reply,
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(snap.queue[0].identifier, "c");

        // Skip to C, then Previous back to A
        let snap = handle
            .send(|reply| PlayerActorCommand::Skip { reply })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(snap.current.as_ref().unwrap().identifier, "c");

        let snap = handle
            .send(|reply| PlayerActorCommand::Previous { reply })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(snap.current.as_ref().unwrap().identifier, "a");

        // Reject stale fencing token
        let err = handle
            .send(|reply| PlayerActorCommand::SetFencingToken { token: 0, reply })
            .await
            .unwrap();
        assert!(err.is_err());

        // Filter toggle & reset
        let snap = handle
            .send(|reply| PlayerActorCommand::ToggleFilter {
                preset: FilterPreset::Bassboost,
                reply,
            })
            .await
            .unwrap()
            .unwrap();
        assert!(snap.filters.presets.contains(&FilterPreset::Bassboost));

        let snap = handle
            .send(|reply| PlayerActorCommand::ToggleFilter {
                preset: FilterPreset::Reset,
                reply,
            })
            .await
            .unwrap()
            .unwrap();
        assert!(snap.filters.presets.is_empty());
    }

    #[tokio::test]
    async fn concurrent_enqueues_never_corrupt_queue() {
        let mgr = PlayerManager::new(LavalinkNodePool::new(vec![]));
        let handle = mgr.get_or_spawn(999, 1, 80);

        let mut tasks = Vec::new();
        for i in 0..20 {
            let h = handle.clone();
            tasks.push(tokio::spawn(async move {
                let _ = h
                    .send(|reply| PlayerActorCommand::Enqueue {
                        tracks: vec![fake_track(&format!("t-{i}"), &format!("Song {i}"))],
                        dedup: true,
                        reply,
                    })
                    .await
                    .unwrap();
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
        let snap = handle.snapshot().await.unwrap();
        assert_eq!(snap.queue.len() + usize::from(snap.current.is_some()), 20);
    }
}
