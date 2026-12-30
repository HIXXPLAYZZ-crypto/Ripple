//! Optional external providers:
//! - Spotify strictly for permitted metadata retrieval and search query matching
//!   (never implied to provide direct audio streaming).
//! - Authorized/licensed lyrics provider client (gracefully disabled when unconfigured).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use parking_lot::RwLock;
use reqwest::Client;
use ripple_config::{LyricsConfig, SpotifyConfig};
use ripple_types::{RippleError, RippleResult};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct SpotifyMetadataClient {
    cfg: SpotifyConfig,
    http: Client,
    token_cache: Arc<RwLock<Option<(String, Instant)>>>,
}

impl std::fmt::Debug for SpotifyMetadataClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpotifyMetadataClient")
            .field("configured", &true)
            .finish()
    }
}

impl SpotifyMetadataClient {
    pub fn new(cfg: SpotifyConfig) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            cfg,
            http,
            token_cache: Arc::new(RwLock::new(None)),
        }
    }

    async fn access_token(&self) -> RippleResult<String> {
        if let Some((tok, exp)) = self.token_cache.read().clone() {
            if Instant::now() < exp {
                return Ok(tok);
            }
        }
        let creds = format!(
            "{}:{}",
            self.cfg.client_id,
            self.cfg.client_secret.expose_secret()
        );
        let auth_header = format!("Basic {}", STANDARD.encode(creds));
        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .header("Authorization", auth_header)
            .form(&[("grant_type", "client_credentials")])
            .send()
            .await
            .map_err(|e| RippleError::Audio(format!("Spotify token request failed: {e}")))?;

        if !resp.status().is_success() {
            return Err(RippleError::Audio(
                "Spotify metadata authentication failed".to_owned(),
            ));
        }

        let body: Value = resp
            .json()
            .await
            .map_err(|e| RippleError::Audio(format!("Spotify token parse error: {e}")))?;
        let token = body
            .get("access_token")
            .and_then(Value::as_str)
            .ok_or_else(|| RippleError::Audio("Missing Spotify access_token".to_owned()))?
            .to_owned();
        let expires_in = body
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3600);
        *self.token_cache.write() = Some((
            token.clone(),
            Instant::now() + Duration::from_secs(expires_in.saturating_sub(60)),
        ));
        Ok(token)
    }

    /// Resolves a Spotify track URL strictly to a `"Title Artist"` search string for matching
    /// against an authorized audio source via Lavalink.
    pub async fn resolve_track_metadata_query(
        &self,
        spotify_track_id: &str,
    ) -> RippleResult<String> {
        let token = self.access_token().await?;
        let url = format!("https://api.spotify.com/v1/tracks/{spotify_track_id}");
        let resp = self
            .http
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| RippleError::Audio(format!("Spotify metadata fetch failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(RippleError::NotFound(
                "Spotify track metadata not found".to_owned(),
            ));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| RippleError::Audio(format!("Spotify metadata parse error: {e}")))?;
        let title = body.get("name").and_then(Value::as_str).unwrap_or("");
        let artist = body
            .pointer("/artists/0/name")
            .and_then(Value::as_str)
            .unwrap_or("");
        Ok(format!("{title} {artist}").trim().to_owned())
    }
}

#[derive(Clone)]
pub struct AuthorizedLyricsClient {
    cfg: LyricsConfig,
    http: Client,
}

impl std::fmt::Debug for AuthorizedLyricsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthorizedLyricsClient")
            .field("configured", &true)
            .finish()
    }
}

impl AuthorizedLyricsClient {
    pub fn new(cfg: LyricsConfig) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { cfg, http }
    }

    pub async fn fetch_lyrics(&self, title: &str, artist: &str) -> RippleResult<Option<String>> {
        let mut req = self
            .http
            .get(&self.cfg.api_url)
            .query(&[("title", title), ("artist", artist)]);
        if let Some(key) = &self.cfg.api_key {
            req = req.bearer_auth(key.expose_secret());
        }
        let resp = req
            .send()
            .await
            .map_err(|e| RippleError::Audio(format!("Lyrics provider error: {e}")))?;
        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(RippleError::ServiceUnavailable(
                "Authorized lyrics provider is currently unavailable.".to_owned(),
            ));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| RippleError::Audio(format!("Invalid lyrics response: {e}")))?;
        Ok(body
            .get("lyrics")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }
}

/// Extracts a Spotify track ID if the input is an `open.spotify.com/track/...` URL.
pub fn extract_spotify_track_id(input: &str) -> Option<String> {
    let parsed = url::Url::parse(input.trim()).ok()?;
    if parsed.host_str()? != "open.spotify.com" {
        return None;
    }
    let segments: Vec<&str> = parsed.path_segments()?.collect();
    if segments.len() >= 2 && segments[0] == "track" {
        let id = segments[1].trim();
        if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Some(id.to_owned());
        }
    }
    None
}
