//! Lavalink v4 multi-node pool with health checks, latency/load scoring,
//! circuit breakers, session resumption support, SSRF-safe track resolution, and failover.

use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use reqwest::Client;
use ripple_config::LavalinkNodeConfig;
use ripple_security::validate_external_url_ssrf;
use ripple_telemetry::METRICS;
use ripple_types::{NodeStatusSnapshot, RippleError, RippleResult, TrackInfo, TrackSource};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{debug, warn};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeCircuitState {
    Closed,
    Open,
    HalfOpen,
}

impl NodeCircuitState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Open => "open",
            Self::HalfOpen => "half_open",
        }
    }
}

#[derive(Debug)]
struct ManagedNode {
    cfg: LavalinkNodeConfig,
    session_id: Option<String>,
    healthy: bool,
    latency_ms: u64,
    active_players: u32,
    total_players: u32,
    cpu_load: f64,
    memory_used_mb: u64,
    memory_allocated_mb: u64,
    consecutive_failures: u32,
    circuit_state: NodeCircuitState,
    circuit_opened_at: Option<Instant>,
    last_checked_at: DateTime<Utc>,
}

impl ManagedNode {
    fn new(cfg: LavalinkNodeConfig) -> Self {
        Self {
            cfg,
            session_id: None,
            healthy: false,
            latency_ms: 0,
            active_players: 0,
            total_players: 0,
            cpu_load: 0.0,
            memory_used_mb: 0,
            memory_allocated_mb: 0,
            consecutive_failures: 0,
            circuit_state: NodeCircuitState::Closed,
            circuit_opened_at: None,
            last_checked_at: Utc::now(),
        }
    }

    fn score(&self) -> f64 {
        if !self.healthy || self.circuit_state == NodeCircuitState::Open {
            return f64::INFINITY;
        }
        let load_ratio = if self.cfg.max_players > 0 {
            self.active_players as f64 / self.cfg.max_players as f64
        } else {
            1.0
        };
        (self.latency_ms as f64) + (self.cpu_load * 500.0) + (load_ratio * 250.0)
    }

    fn snapshot(&self) -> NodeStatusSnapshot {
        NodeStatusSnapshot {
            name: self.cfg.name.clone(),
            host: self.cfg.host.clone(),
            port: self.cfg.port,
            secure: self.cfg.secure,
            region: self.cfg.region.clone(),
            healthy: self.healthy,
            latency_ms: self.latency_ms,
            active_players: self.active_players,
            total_players: self.total_players,
            cpu_load: self.cpu_load,
            memory_used_mb: self.memory_used_mb,
            memory_allocated_mb: self.memory_allocated_mb,
            circuit_state: self.circuit_state.as_str().to_owned(),
            score: if self.score().is_finite() {
                (self.score() * 100.0).round() / 100.0
            } else {
                -1.0
            },
            last_checked_at: self.last_checked_at,
        }
    }

    fn record_success(&mut self, latency_ms: u64) {
        self.healthy = true;
        self.latency_ms = latency_ms;
        self.consecutive_failures = 0;
        self.circuit_state = NodeCircuitState::Closed;
        self.circuit_opened_at = None;
        self.last_checked_at = Utc::now();
    }

    fn record_failure(&mut self) {
        self.healthy = false;
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= 3 {
            self.circuit_state = NodeCircuitState::Open;
            self.circuit_opened_at = Some(Instant::now());
        }
        self.last_checked_at = Utc::now();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VoiceDispatchPayload {
    pub token: String,
    pub endpoint: String,
    pub session_id: String,
}

#[derive(Clone, Debug)]
pub enum TrackLoadResult {
    Track(TrackInfo),
    Playlist {
        name: String,
        tracks: Vec<TrackInfo>,
    },
    Search(Vec<TrackInfo>),
    Empty,
}

#[derive(Clone)]
pub struct LavalinkNodePool {
    http: Client,
    nodes: Arc<RwLock<Vec<ManagedNode>>>,
}

impl std::fmt::Debug for LavalinkNodePool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LavalinkNodePool")
            .field("node_count", &self.nodes.read().len())
            .finish()
    }
}

impl LavalinkNodePool {
    pub fn new(configs: Vec<LavalinkNodeConfig>) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| Client::new());
        let nodes = configs.into_iter().map(ManagedNode::new).collect();
        Self {
            http,
            nodes: Arc::new(RwLock::new(nodes)),
        }
    }

    pub fn node_count(&self) -> usize {
        self.nodes.read().len()
    }

    pub fn snapshots(&self) -> Vec<NodeStatusSnapshot> {
        self.nodes
            .read()
            .iter()
            .map(ManagedNode::snapshot)
            .collect()
    }

    pub fn set_session_id(&self, node_name: &str, session_id: String) {
        if let Some(node) = self
            .nodes
            .write()
            .iter_mut()
            .find(|n| n.cfg.name == node_name)
        {
            node.session_id = Some(session_id);
        }
    }

    pub fn select_best_node(&self) -> Option<(LavalinkNodeConfig, Option<String>)> {
        let guard = self.nodes.read();
        let best = guard
            .iter()
            .filter(|n| n.healthy && n.circuit_state != NodeCircuitState::Open)
            .min_by(|a, b| a.score().total_cmp(&b.score()))?;
        Some((best.cfg.clone(), best.session_id.clone()))
    }

    /// Returns any configured node even if health probe hasn't completed yet (for failover attempts).
    fn candidate_nodes(&self) -> Vec<(String, LavalinkNodeConfig, Option<String>)> {
        let mut list: Vec<(f64, String, LavalinkNodeConfig, Option<String>)> = self
            .nodes
            .read()
            .iter()
            .filter(|n| match n.circuit_state {
                NodeCircuitState::Open => n
                    .circuit_opened_at
                    .map(|t| t.elapsed() >= Duration::from_secs(20))
                    .unwrap_or(true),
                _ => true,
            })
            .map(|n| {
                (
                    n.score(),
                    n.cfg.name.clone(),
                    n.cfg.clone(),
                    n.session_id.clone(),
                )
            })
            .collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        list.into_iter()
            .map(|(_, name, cfg, sid)| (name, cfg, sid))
            .collect()
    }

    /// Probe `/v4/stats` on all configured Lavalink nodes and update health/latency/load scores.
    pub async fn probe_all_nodes(&self) {
        let configs: Vec<LavalinkNodeConfig> =
            { self.nodes.read().iter().map(|n| n.cfg.clone()).collect() };

        let mut best_latency: Option<u64> = None;

        for cfg in configs {
            let url = format!("{}/v4/stats", cfg.rest_base_url());
            let start = Instant::now();
            let res = self
                .http
                .get(&url)
                .header("Authorization", cfg.password.expose_secret())
                .send()
                .await;

            match res {
                Ok(resp) if resp.status().is_success() => {
                    let latency = start.elapsed().as_millis() as u64;
                    let stats = resp.json::<Value>().await.unwrap_or_default();
                    best_latency = Some(best_latency.map_or(latency, |b| b.min(latency)));
                    if let Some(node) = self
                        .nodes
                        .write()
                        .iter_mut()
                        .find(|n| n.cfg.name == cfg.name)
                    {
                        node.record_success(latency);
                        node.active_players = stats
                            .get("playingPlayers")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as u32;
                        node.total_players =
                            stats.get("players").and_then(Value::as_u64).unwrap_or(0) as u32;
                        node.cpu_load = stats
                            .pointer("/cpu/lavalinkLoad")
                            .and_then(Value::as_f64)
                            .unwrap_or(0.0);
                        node.memory_used_mb = stats
                            .pointer("/memory/used")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            / (1024 * 1024);
                        node.memory_allocated_mb = stats
                            .pointer("/memory/allocated")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            / (1024 * 1024);
                    }
                }
                Ok(resp) => {
                    debug!(node = %cfg.name, status = %resp.status(), "Lavalink stats probe returned non-2xx");
                    if let Some(node) = self
                        .nodes
                        .write()
                        .iter_mut()
                        .find(|n| n.cfg.name == cfg.name)
                    {
                        node.record_failure();
                    }
                }
                Err(e) => {
                    debug!(node = %cfg.name, error = %e, "Lavalink stats probe failed");
                    if let Some(node) = self
                        .nodes
                        .write()
                        .iter_mut()
                        .find(|n| n.cfg.name == cfg.name)
                    {
                        node.record_failure();
                    }
                }
            }
        }

        if let Some(lat) = best_latency {
            METRICS.lavalink_node_latency_ms.set(lat as f64);
        }
    }

    /// Resolve a search query or URL through Lavalink v4 `/v4/loadtracks` with SSRF validation
    /// for direct URLs and automatic node failover.
    pub async fn load_tracks(
        &self,
        raw_query: &str,
        requester_id: &str,
        requester_name: &str,
    ) -> RippleResult<TrackLoadResult> {
        let trimmed = raw_query.trim();
        if trimmed.is_empty() {
            return Err(RippleError::Validation(
                "Search query cannot be empty".to_owned(),
            ));
        }

        let identifier = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            // Strict SSRF check on user-supplied direct URLs before asking Lavalink to fetch them.
            let validated = validate_external_url_ssrf(trimmed).await?;
            validated.to_string()
        } else if trimmed.starts_with("ytsearch:")
            || trimmed.starts_with("ytmsearch:")
            || trimmed.starts_with("scsearch:")
        {
            trimmed.to_owned()
        } else {
            format!("ytmsearch:{trimmed}")
        };

        let candidates = self.candidate_nodes();
        if candidates.is_empty() {
            return Err(RippleError::ServiceUnavailable(
                "No Lavalink audio nodes are currently available.".to_owned(),
            ));
        }

        let encoded = utf8_percent_encode(&identifier, NON_ALPHANUMERIC).to_string();
        let mut last_err = String::from("All Lavalink nodes failed");

        for (name, cfg, _) in candidates {
            let url = format!("{}/v4/loadtracks?identifier={encoded}", cfg.rest_base_url());
            let start = Instant::now();
            match self
                .http
                .get(&url)
                .header("Authorization", cfg.password.expose_secret())
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    let latency = start.elapsed().as_millis() as u64;
                    if let Some(node) = self.nodes.write().iter_mut().find(|n| n.cfg.name == name) {
                        node.record_success(latency);
                    }
                    let body: Value = resp.json().await.map_err(|e| {
                        RippleError::Audio(format!("Invalid Lavalink response: {e}"))
                    })?;
                    return Ok(parse_load_tracks_response(
                        &body,
                        requester_id,
                        requester_name,
                    ));
                }
                Ok(resp) => {
                    last_err = format!("Node {name} returned HTTP {}", resp.status());
                    warn!(node = %name, status = %resp.status(), "Lavalink loadtracks error");
                    if let Some(node) = self.nodes.write().iter_mut().find(|n| n.cfg.name == name) {
                        node.record_failure();
                    }
                }
                Err(e) => {
                    last_err = format!("Node {name} unreachable: {e}");
                    warn!(node = %name, error = %e, "Lavalink loadtracks request failed");
                    if let Some(node) = self.nodes.write().iter_mut().find(|n| n.cfg.name == name) {
                        node.record_failure();
                    }
                }
            }
        }

        Err(RippleError::Audio(last_err))
    }

    /// Update a Lavalink v4 guild player via REST `PATCH /v4/sessions/{sessionId}/players/{guildId}`.
    pub async fn update_player(
        &self,
        node_name: Option<&str>,
        guild_id: &str,
        body: Value,
    ) -> RippleResult<String> {
        let candidates = self.candidate_nodes();
        if candidates.is_empty() {
            return Err(RippleError::ServiceUnavailable(
                "No Lavalink audio nodes available".to_owned(),
            ));
        }

        // Prefer the pinned node if still healthy
        let mut ordered = candidates;
        if let Some(preferred) = node_name {
            if let Some(pos) = ordered.iter().position(|(n, _, _)| n == preferred) {
                let item = ordered.remove(pos);
                ordered.insert(0, item);
            }
        }

        for (name, cfg, session_opt) in ordered {
            let Some(session_id) = session_opt else {
                continue;
            };
            let url = format!(
                "{}/v4/sessions/{session_id}/players/{guild_id}?noReplace=false",
                cfg.rest_base_url()
            );
            match self
                .http
                .patch(&url)
                .header("Authorization", cfg.password.expose_secret())
                .json(&body)
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    return Ok(name);
                }
                Ok(resp) => {
                    warn!(node = %name, guild_id, status = %resp.status(), "Lavalink update_player failed");
                }
                Err(e) => {
                    warn!(node = %name, guild_id, error = %e, "Lavalink update_player error");
                }
            }
        }

        Err(RippleError::ServiceUnavailable(
            "No active Lavalink session available for playback.".to_owned(),
        ))
    }

    /// Enable Lavalink v4 session resumption (`PATCH /v4/sessions/{sessionId}`).
    pub async fn configure_session_resuming(
        &self,
        node_name: &str,
        session_id: &str,
        timeout_secs: u64,
    ) -> RippleResult<()> {
        let cfg = self
            .nodes
            .read()
            .iter()
            .find(|n| n.cfg.name == node_name)
            .map(|n| n.cfg.clone())
            .ok_or_else(|| RippleError::NotFound(format!("Lavalink node {node_name} not found")))?;
        let url = format!("{}/v4/sessions/{session_id}", cfg.rest_base_url());
        let resp = self
            .http
            .patch(&url)
            .header("Authorization", cfg.password.expose_secret())
            .json(&json!({ "resuming": true, "timeout": timeout_secs }))
            .send()
            .await
            .map_err(|e| RippleError::Audio(format!("Session resume config failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(RippleError::Audio(format!(
                "Lavalink returned HTTP {} configuring resuming",
                resp.status()
            )));
        }
        Ok(())
    }

    pub async fn destroy_player(&self, node_name: &str, guild_id: &str) -> RippleResult<()> {
        let entry = self
            .nodes
            .read()
            .iter()
            .find(|n| n.cfg.name == node_name)
            .map(|n| (n.cfg.clone(), n.session_id.clone()));
        let Some((cfg, Some(session_id))) = entry else {
            return Ok(());
        };
        let url = format!(
            "{}/v4/sessions/{session_id}/players/{guild_id}",
            cfg.rest_base_url()
        );
        let _ = self
            .http
            .delete(&url)
            .header("Authorization", cfg.password.expose_secret())
            .send()
            .await;
        Ok(())
    }
}

fn parse_track(val: &Value, requester_id: &str, requester_name: &str) -> Option<TrackInfo> {
    let encoded = val.get("encoded")?.as_str()?.to_owned();
    let info = val.get("info")?;
    let identifier = info.get("identifier")?.as_str()?.to_owned();
    let title = info
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Unknown Title")
        .to_owned();
    let author = info
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or("Unknown Artist")
        .to_owned();
    let length_ms = info.get("length").and_then(Value::as_u64).unwrap_or(0);
    let is_stream = info
        .get("isStream")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let is_seekable = info
        .get("isSeekable")
        .and_then(Value::as_bool)
        .unwrap_or(!is_stream);
    let uri = info.get("uri").and_then(Value::as_str).map(str::to_owned);
    let artwork_url = info
        .get("artworkUrl")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let source = info
        .get("sourceName")
        .and_then(Value::as_str)
        .map(TrackSource::from_source_name)
        .unwrap_or(TrackSource::Youtube);

    Some(TrackInfo {
        entry_id: Uuid::now_v7().to_string(),
        encoded,
        identifier,
        title,
        author,
        length_ms,
        is_stream,
        is_seekable,
        uri,
        artwork_url,
        source,
        requester_id: requester_id.to_owned(),
        requester_name: requester_name.to_owned(),
        added_at: Utc::now(),
    })
}

fn parse_load_tracks_response(
    body: &Value,
    requester_id: &str,
    requester_name: &str,
) -> TrackLoadResult {
    let load_type = body
        .get("loadType")
        .and_then(Value::as_str)
        .unwrap_or("empty");
    let data = body.get("data").unwrap_or(&Value::Null);

    match load_type {
        "track" => match parse_track(data, requester_id, requester_name) {
            Some(t) => TrackLoadResult::Track(t),
            None => TrackLoadResult::Empty,
        },
        "playlist" => {
            let name = data
                .pointer("/info/name")
                .and_then(Value::as_str)
                .unwrap_or("Playlist")
                .to_owned();
            let tracks = data
                .get("tracks")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| parse_track(v, requester_id, requester_name))
                        .collect()
                })
                .unwrap_or_default();
            TrackLoadResult::Playlist { name, tracks }
        }
        "search" => {
            let tracks = data
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| parse_track(v, requester_id, requester_name))
                        .collect()
                })
                .unwrap_or_default();
            TrackLoadResult::Search(tracks)
        }
        _ => TrackLoadResult::Empty,
    }
}
