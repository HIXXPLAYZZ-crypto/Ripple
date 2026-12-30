//! Lavalink v4 DSP filter presets and voice effects builder.

use ripple_types::{ActiveFilters, FilterPreset, VoiceEffects};
use serde_json::{json, Value};

/// Builds a Lavalink v4 `filters` JSON object from the active preset stack and voice effects.
pub fn build_lavalink_filters_payload(active: &ActiveFilters) -> Value {
    let mut eq_bands: Vec<f32> = vec![0.0; 15];
    let mut timescale_speed = active.voice_effects.speed;
    let mut timescale_pitch = active.voice_effects.pitch;
    let timescale_rate = active.voice_effects.rate;
    let mut rotation: Option<Value> = None;
    let mut karaoke: Option<Value> = None;
    let mut tremolo: Option<Value> = None;
    let mut vibrato: Option<Value> = None;
    let mut low_pass: Option<Value> = None;

    for preset in &active.presets {
        match preset {
            FilterPreset::Bassboost => {
                eq_bands[0] = eq_bands[0].max(0.25);
                eq_bands[1] = eq_bands[1].max(0.22);
                eq_bands[2] = eq_bands[2].max(0.16);
                eq_bands[3] = eq_bands[3].max(0.08);
            }
            FilterPreset::Nightcore => {
                timescale_speed *= 1.25;
                timescale_pitch *= 1.20;
            }
            FilterPreset::Vaporwave => {
                timescale_speed *= 0.85;
                timescale_pitch *= 0.82;
            }
            FilterPreset::EightD => {
                rotation = Some(json!({ "rotationHz": 0.2 }));
            }
            FilterPreset::Karaoke => {
                karaoke = Some(json!({
                    "level": 1.0,
                    "monoLevel": 1.0,
                    "filterBand": 220.0,
                    "filterWidth": 100.0
                }));
            }
            FilterPreset::Tremolo => {
                tremolo = Some(json!({ "frequency": 4.0, "depth": 0.6 }));
            }
            FilterPreset::Vibrato => {
                vibrato = Some(json!({ "frequency": 4.0, "depth": 0.5 }));
            }
            FilterPreset::Lowpass => {
                low_pass = Some(json!({ "smoothing": 20.0 }));
            }
            FilterPreset::Equalizer => {
                let balanced = [
                    0.12, 0.08, 0.04, 0.0, -0.02, 0.0, 0.04, 0.06, 0.08, 0.10, 0.08, 0.05, 0.02,
                    0.0, 0.0,
                ];
                for (i, g) in balanced.iter().enumerate() {
                    eq_bands[i] = (eq_bands[i] + g).clamp(-0.25, 1.0);
                }
            }
            FilterPreset::Reset => {}
        }
    }

    let mut obj = serde_json::Map::new();

    if eq_bands.iter().any(|g| g.abs() > 0.001) {
        let bands: Vec<Value> = eq_bands
            .into_iter()
            .enumerate()
            .map(|(band, gain)| json!({ "band": band, "gain": gain.clamp(-0.25, 1.0) }))
            .collect();
        obj.insert("equalizer".to_owned(), Value::Array(bands));
    }

    let speed = timescale_speed.clamp(0.5, 2.0);
    let pitch = timescale_pitch.clamp(0.5, 2.0);
    let rate = timescale_rate.clamp(0.5, 2.0);
    if (speed - 1.0).abs() > 0.001 || (pitch - 1.0).abs() > 0.001 || (rate - 1.0).abs() > 0.001 {
        obj.insert(
            "timescale".to_owned(),
            json!({ "speed": speed, "pitch": pitch, "rate": rate }),
        );
    }

    if let Some(v) = rotation {
        obj.insert("rotation".to_owned(), v);
    }
    if let Some(v) = karaoke {
        obj.insert("karaoke".to_owned(), v);
    }
    if let Some(v) = tremolo {
        obj.insert("tremolo".to_owned(), v);
    }
    if let Some(v) = vibrato {
        obj.insert("vibrato".to_owned(), v);
    }
    if let Some(v) = low_pass {
        obj.insert("lowPass".to_owned(), v);
    }

    Value::Object(obj)
}

/// Apply a preset toggle or full reset cleanly.
pub fn toggle_filter_preset(active: &mut ActiveFilters, preset: FilterPreset) {
    if preset == FilterPreset::Reset {
        active.presets.clear();
        active.voice_effects = VoiceEffects::default();
        return;
    }
    if let Some(pos) = active.presets.iter().position(|p| *p == preset) {
        active.presets.remove(pos);
    } else {
        active.presets.push(preset);
    }
}
