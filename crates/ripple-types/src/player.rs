use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    #[default]
    Off,
    Track,
    Queue,
}

impl LoopMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Track,
            Self::Track => Self::Queue,
            Self::Queue => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Track => "Track",
            Self::Queue => "Queue",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackSource {
    #[default]
    Youtube,
    YoutubeMusic,
    Soundcloud,
    SpotifyMetadata,
    Bandcamp,
    Twitch,
    Vimeo,
    Http,
    Other,
}

impl TrackSource {
    pub fn from_source_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "youtube" | "yt" => Self::Youtube,
            "youtubemusic" | "ytm" | "ytmsearch" => Self::YoutubeMusic,
            "soundcloud" | "sc" => Self::Soundcloud,
            "spotify" => Self::SpotifyMetadata,
            "bandcamp" => Self::Bandcamp,
            "twitch" => Self::Twitch,
            "vimeo" => Self::Vimeo,
            "http" => Self::Http,
            _ => Self::Other,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Youtube => "YouTube",
            Self::YoutubeMusic => "YouTube Music",
            Self::Soundcloud => "SoundCloud",
            Self::SpotifyMetadata => "Spotify (matched)",
            Self::Bandcamp => "Bandcamp",
            Self::Twitch => "Twitch",
            Self::Vimeo => "Vimeo",
            Self::Http => "Direct HTTP",
            Self::Other => "Audio",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TrackInfo {
    /// Unique queue entry identifier (stable for move/remove/reorder).
    pub entry_id: String,
    /// Lavalink base64-encoded track payload.
    pub encoded: String,
    pub identifier: String,
    pub title: String,
    pub author: String,
    pub length_ms: u64,
    pub is_stream: bool,
    pub is_seekable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artwork_url: Option<String>,
    pub source: TrackSource,
    pub requester_id: String,
    pub requester_name: String,
    pub added_at: DateTime<Utc>,
}

impl TrackInfo {
    pub fn dedup_key(&self) -> String {
        format!("{:?}:{}", self.source, self.identifier)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterPreset {
    Bassboost,
    Nightcore,
    Vaporwave,
    EightD,
    Karaoke,
    Tremolo,
    Vibrato,
    Lowpass,
    Equalizer,
    Reset,
}

impl FilterPreset {
    pub const ALL: &'static [FilterPreset] = &[
        FilterPreset::Bassboost,
        FilterPreset::Nightcore,
        FilterPreset::Vaporwave,
        FilterPreset::EightD,
        FilterPreset::Karaoke,
        FilterPreset::Tremolo,
        FilterPreset::Vibrato,
        FilterPreset::Lowpass,
        FilterPreset::Equalizer,
        FilterPreset::Reset,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Bassboost => "Bassboost",
            Self::Nightcore => "Nightcore",
            Self::Vaporwave => "Vaporwave",
            Self::EightD => "8D Audio",
            Self::Karaoke => "Karaoke",
            Self::Tremolo => "Tremolo",
            Self::Vibrato => "Vibrato",
            Self::Lowpass => "Lowpass",
            Self::Equalizer => "Equalizer",
            Self::Reset => "Reset Filters",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bassboost => "bassboost",
            Self::Nightcore => "nightcore",
            Self::Vaporwave => "vaporwave",
            Self::EightD => "8d",
            Self::Karaoke => "karaoke",
            Self::Tremolo => "tremolo",
            Self::Vibrato => "vibrato",
            Self::Lowpass => "lowpass",
            Self::Equalizer => "equalizer",
            Self::Reset => "reset",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bassboost" | "bb" | "bass" => Some(Self::Bassboost),
            "nightcore" | "nc" => Some(Self::Nightcore),
            "vaporwave" | "vw" => Some(Self::Vaporwave),
            "8d" | "eight_d" | "rotation" => Some(Self::EightD),
            "karaoke" => Some(Self::Karaoke),
            "tremolo" => Some(Self::Tremolo),
            "vibrato" => Some(Self::Vibrato),
            "lowpass" | "lp" => Some(Self::Lowpass),
            "equalizer" | "eq" => Some(Self::Equalizer),
            "reset" | "off" | "none" | "clear" => Some(Self::Reset),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct VoiceEffects {
    /// Pitch multiplier (0.5 - 2.0, default 1.0).
    pub pitch: f32,
    /// Speed multiplier (0.5 - 2.0, default 1.0).
    pub speed: f32,
    /// Sample rate multiplier (0.5 - 2.0, default 1.0).
    pub rate: f32,
}

impl Default for VoiceEffects {
    fn default() -> Self {
        Self {
            pitch: 1.0,
            speed: 1.0,
            rate: 1.0,
        }
    }
}

impl VoiceEffects {
    pub fn clamp_safe(&mut self) {
        self.pitch = self.pitch.clamp(0.5, 2.0);
        self.speed = self.speed.clamp(0.5, 2.0);
        self.rate = self.rate.clamp(0.5, 2.0);
    }

    pub fn is_default(&self) -> bool {
        (self.pitch - 1.0).abs() < 0.001
            && (self.speed - 1.0).abs() < 0.001
            && (self.rate - 1.0).abs() < 0.001
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ActiveFilters {
    pub presets: Vec<FilterPreset>,
    pub voice_effects: VoiceEffects,
}

impl Default for ActiveFilters {
    fn default() -> Self {
        Self {
            presets: Vec::new(),
            voice_effects: VoiceEffects::default(),
        }
    }
}

/// Complete revisioned snapshot of a guild's audio player state.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct PlayerSnapshot {
    pub guild_id: String,
    pub revision: u64,
    pub fencing_token: u64,
    pub node_name: String,
    pub connected: bool,
    pub voice_channel_id: Option<String>,
    pub text_channel_id: Option<String>,
    pub playing: bool,
    pub paused: bool,
    pub position_ms: u64,
    pub volume: u8,
    pub loop_mode: LoopMode,
    pub autoplay: bool,
    pub stay_247: bool,
    pub current: Option<TrackInfo>,
    pub queue: Vec<TrackInfo>,
    pub history_size: usize,
    pub filters: ActiveFilters,
    pub updated_at: DateTime<Utc>,
}

impl PlayerSnapshot {
    pub fn empty(guild_id: impl Into<String>) -> Self {
        Self {
            guild_id: guild_id.into(),
            revision: 0,
            fencing_token: 0,
            node_name: String::new(),
            connected: false,
            voice_channel_id: None,
            text_channel_id: None,
            playing: false,
            paused: false,
            position_ms: 0,
            volume: 80,
            loop_mode: LoopMode::Off,
            autoplay: false,
            stay_247: false,
            current: None,
            queue: Vec::new(),
            history_size: 0,
            filters: ActiveFilters::default(),
            updated_at: Utc::now(),
        }
    }
}

/// Status snapshot for a configured Lavalink node.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct NodeStatusSnapshot {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub secure: bool,
    pub region: String,
    pub healthy: bool,
    pub latency_ms: u64,
    pub active_players: u32,
    pub total_players: u32,
    pub cpu_load: f64,
    pub memory_used_mb: u64,
    pub memory_allocated_mb: u64,
    pub circuit_state: String,
    pub score: f64,
    pub last_checked_at: DateTime<Utc>,
}

/// Format milliseconds into `MM:SS` or `H:MM:SS`.
pub fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Parse user-friendly duration strings such as `1:30`, `1:02:03`, `90s`, `2m30s`, `1h5m`.
pub fn parse_duration_ms(input: &str) -> Option<u64> {
    let trimmed = input.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }

    // Colon syntax: HH:MM:SS or MM:SS
    if trimmed.contains(':') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        if parts.len() == 2 {
            let m: u64 = parts[0].parse().ok()?;
            let s: u64 = parts[1].parse().ok()?;
            if s >= 60 {
                return None;
            }
            return Some((m * 60 + s) * 1000);
        } else if parts.len() == 3 {
            let h: u64 = parts[0].parse().ok()?;
            let m: u64 = parts[1].parse().ok()?;
            let s: u64 = parts[2].parse().ok()?;
            if m >= 60 || s >= 60 {
                return None;
            }
            return Some((h * 3600 + m * 60 + s) * 1000);
        }
        return None;
    }

    // Pure integer treated as seconds
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs.saturating_mul(1000));
    }

    // Unit syntax: e.g. 1h2m30s
    let mut total_secs: u64 = 0;
    let mut current_num = String::new();
    let mut matched_any = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            current_num.push(ch);
        } else if matches!(ch, 'h' | 'm' | 's') && !current_num.is_empty() {
            let val: u64 = current_num.parse().ok()?;
            current_num.clear();
            let mult = match ch {
                'h' => 3600,
                'm' => 60,
                's' => 1,
                _ => return None,
            };
            total_secs = total_secs.saturating_add(val.saturating_mul(mult));
            matched_any = true;
        } else {
            return None;
        }
    }
    if !current_num.is_empty() {
        let val: u64 = current_num.parse().ok()?;
        total_secs = total_secs.saturating_add(val);
        matched_any = true;
    }
    matched_any.then_some(total_secs.saturating_mul(1000))
}
