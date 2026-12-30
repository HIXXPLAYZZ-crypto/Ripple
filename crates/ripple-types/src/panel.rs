//! Stable, versioned custom IDs and layout definition for the Signature Ripple
//! Music Control Panel (exact 3×5 button grid = 15 unique buttons + suggested songs menu).

pub const PANEL_VERSION: &str = "v1";

pub const SUGGESTED_SELECT_ID: &str = "ripple:v1:suggested:select";
pub const SUGGESTED_PLACEHOLDER: &str = "Select a suggested song";

pub const FILTER_SELECT_ID: &str = "ripple:v1:filters:select";
pub const VOICE_EFFECTS_SELECT_ID: &str = "ripple:v1:voice:select";
pub const VOICE_EFFECTS_MODAL_ID: &str = "ripple:v1:voice:modal";
pub const SETTINGS_SELECT_ID: &str = "ripple:v1:settings:select";
pub const SETTINGS_VOLUME_MODAL_ID: &str = "ripple:v1:settings:volume_modal";

/// Exact 3×5 button grid identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelButton {
    // Row 1
    PlayResume,
    Previous,
    Pause,
    Skip,
    Loop,
    // Row 2
    VolumeDown,
    SeekBack15,
    Favorite,
    SeekForward15,
    VolumeUp,
    // Row 3
    VoiceEffects,
    Shuffle,
    Stop,
    Filters,
    Settings,
}

impl PanelButton {
    pub const ROW_1: [PanelButton; 5] = [
        PanelButton::PlayResume,
        PanelButton::Previous,
        PanelButton::Pause,
        PanelButton::Skip,
        PanelButton::Loop,
    ];

    pub const ROW_2: [PanelButton; 5] = [
        PanelButton::VolumeDown,
        PanelButton::SeekBack15,
        PanelButton::Favorite,
        PanelButton::SeekForward15,
        PanelButton::VolumeUp,
    ];

    pub const ROW_3: [PanelButton; 5] = [
        PanelButton::VoiceEffects,
        PanelButton::Shuffle,
        PanelButton::Stop,
        PanelButton::Filters,
        PanelButton::Settings,
    ];

    pub const ROWS: [[PanelButton; 5]; 3] = [Self::ROW_1, Self::ROW_2, Self::ROW_3];

    pub const ALL: [PanelButton; 15] = [
        PanelButton::PlayResume,
        PanelButton::Previous,
        PanelButton::Pause,
        PanelButton::Skip,
        PanelButton::Loop,
        PanelButton::VolumeDown,
        PanelButton::SeekBack15,
        PanelButton::Favorite,
        PanelButton::SeekForward15,
        PanelButton::VolumeUp,
        PanelButton::VoiceEffects,
        PanelButton::Shuffle,
        PanelButton::Stop,
        PanelButton::Filters,
        PanelButton::Settings,
    ];

    pub const fn custom_id(self) -> &'static str {
        match self {
            Self::PlayResume => "ripple:v1:ctrl:play_resume",
            Self::Previous => "ripple:v1:ctrl:previous",
            Self::Pause => "ripple:v1:ctrl:pause",
            Self::Skip => "ripple:v1:ctrl:skip",
            Self::Loop => "ripple:v1:ctrl:loop",
            Self::VolumeDown => "ripple:v1:ctrl:vol_down",
            Self::SeekBack15 => "ripple:v1:ctrl:seek_back_15",
            Self::Favorite => "ripple:v1:ctrl:favorite",
            Self::SeekForward15 => "ripple:v1:ctrl:seek_fwd_15",
            Self::VolumeUp => "ripple:v1:ctrl:vol_up",
            Self::VoiceEffects => "ripple:v1:ctrl:voice_effects",
            Self::Shuffle => "ripple:v1:ctrl:shuffle",
            Self::Stop => "ripple:v1:ctrl:stop",
            Self::Filters => "ripple:v1:ctrl:filters",
            Self::Settings => "ripple:v1:ctrl:settings",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PlayResume => "Resume",
            Self::Previous => "Previous",
            Self::Pause => "Pause",
            Self::Skip => "Skip",
            Self::Loop => "Loop",
            Self::VolumeDown => "Vol −",
            Self::SeekBack15 => "−15s",
            Self::Favorite => "Favorite",
            Self::SeekForward15 => "+15s",
            Self::VolumeUp => "Vol +",
            Self::VoiceEffects => "Effects",
            Self::Shuffle => "Shuffle",
            Self::Stop => "Stop",
            Self::Filters => "Filters",
            Self::Settings => "Settings",
        }
    }

    pub const fn emoji(self) -> &'static str {
        match self {
            Self::PlayResume => "▶️",
            Self::Previous => "⏮️",
            Self::Pause => "⏸️",
            Self::Skip => "⏭️",
            Self::Loop => "🔁",
            Self::VolumeDown => "🔉",
            Self::SeekBack15 => "⏪",
            Self::Favorite => "💙",
            Self::SeekForward15 => "⏩",
            Self::VolumeUp => "🔊",
            Self::VoiceEffects => "🎙️",
            Self::Shuffle => "🔀",
            Self::Stop => "⏹️",
            Self::Filters => "🎛️",
            Self::Settings => "⚙️",
        }
    }

    pub fn from_custom_id(id: &str) -> Option<Self> {
        match id {
            "ripple:v1:ctrl:play_resume" => Some(Self::PlayResume),
            "ripple:v1:ctrl:previous" => Some(Self::Previous),
            "ripple:v1:ctrl:pause" => Some(Self::Pause),
            "ripple:v1:ctrl:skip" => Some(Self::Skip),
            "ripple:v1:ctrl:loop" => Some(Self::Loop),
            "ripple:v1:ctrl:vol_down" => Some(Self::VolumeDown),
            "ripple:v1:ctrl:seek_back_15" => Some(Self::SeekBack15),
            "ripple:v1:ctrl:favorite" => Some(Self::Favorite),
            "ripple:v1:ctrl:seek_fwd_15" => Some(Self::SeekForward15),
            "ripple:v1:ctrl:vol_up" => Some(Self::VolumeUp),
            "ripple:v1:ctrl:voice_effects" => Some(Self::VoiceEffects),
            "ripple:v1:ctrl:shuffle" => Some(Self::Shuffle),
            "ripple:v1:ctrl:stop" => Some(Self::Stop),
            "ripple:v1:ctrl:filters" => Some(Self::Filters),
            "ripple:v1:ctrl:settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

/// Ripple brand colors (deep navy/electric blue/cyan accessible palette).
pub mod colors {
    pub const ELECTRIC_BLUE: u32 = 0x0EA5E9;
    pub const CYAN_ACCENT: u32 = 0x22D3EE;
    pub const DEEP_NAVY: u32 = 0x0F172A;
    pub const SUCCESS: u32 = 0x10B981;
    pub const WARNING: u32 = 0xF59E0B;
    pub const ERROR: u32 = 0xEF4444;
}
