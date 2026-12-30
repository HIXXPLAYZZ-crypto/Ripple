/**
 * Lavalink v4 DSP filter presets and voice effects builder.
 */

export const FILTER_PRESETS = Object.freeze([
  { id: 'bassboost', label: 'Bassboost' },
  { id: 'nightcore', label: 'Nightcore' },
  { id: 'vaporwave', label: 'Vaporwave' },
  { id: '8d', label: '8D Audio' },
  { id: 'karaoke', label: 'Karaoke' },
  { id: 'tremolo', label: 'Tremolo' },
  { id: 'vibrato', label: 'Vibrato' },
  { id: 'lowpass', label: 'Lowpass' },
  { id: 'equalizer', label: 'Equalizer' },
  { id: 'reset', label: 'Reset Filters' },
]);

const ALIAS_MAP = new Map([
  ['bassboost', 'bassboost'],
  ['bb', 'bassboost'],
  ['bass', 'bassboost'],
  ['nightcore', 'nightcore'],
  ['nc', 'nightcore'],
  ['vaporwave', 'vaporwave'],
  ['vw', 'vaporwave'],
  ['8d', '8d'],
  ['eightd', '8d'],
  ['karaoke', 'karaoke'],
  ['tremolo', 'tremolo'],
  ['vibrato', 'vibrato'],
  ['lowpass', 'lowpass'],
  ['lp', 'lowpass'],
  ['equalizer', 'equalizer'],
  ['eq', 'equalizer'],
  ['reset', 'reset'],
  ['clear', 'reset'],
  ['off', 'reset'],
]);

export function parseFilterPreset(raw) {
  if (typeof raw !== 'string') return null;
  return ALIAS_MAP.get(raw.trim().toLowerCase()) ?? null;
}

export function defaultActiveFilters() {
  return {
    presets: [],
    voice_effects: { pitch: 1.0, speed: 1.0, rate: 1.0 },
  };
}

function clamp(v, min, max) {
  return Math.min(max, Math.max(min, Number(v) || 0));
}

/**
 * Builds a Lavalink v4 `filters` JSON payload from active presets & voice effects.
 */
export function buildLavalinkFiltersPayload(active = defaultActiveFilters()) {
  const presets = Array.isArray(active.presets) ? active.presets : [];
  const ve = active.voice_effects || { pitch: 1.0, speed: 1.0, rate: 1.0 };

  const eqBands = new Array(15).fill(0.0);
  let timescaleSpeed = Number(ve.speed ?? 1.0);
  let timescalePitch = Number(ve.pitch ?? 1.0);
  const timescaleRate = Number(ve.rate ?? 1.0);
  let rotation = null;
  let karaoke = null;
  let tremolo = null;
  let vibrato = null;
  let lowPass = null;

  for (const preset of presets) {
    if (preset === 'bassboost') {
      eqBands[0] = Math.max(eqBands[0], 0.25);
      eqBands[1] = Math.max(eqBands[1], 0.22);
      eqBands[2] = Math.max(eqBands[2], 0.16);
      eqBands[3] = Math.max(eqBands[3], 0.08);
    } else if (preset === 'nightcore') {
      timescaleSpeed *= 1.25;
      timescalePitch *= 1.2;
    } else if (preset === 'vaporwave') {
      timescaleSpeed *= 0.85;
      timescalePitch *= 0.82;
    } else if (preset === '8d') {
      rotation = { rotationHz: 0.2 };
    } else if (preset === 'karaoke') {
      karaoke = { level: 1.0, monoLevel: 1.0, filterBand: 220.0, filterWidth: 100.0 };
    } else if (preset === 'tremolo') {
      tremolo = { frequency: 4.0, depth: 0.6 };
    } else if (preset === 'vibrato') {
      vibrato = { frequency: 4.0, depth: 0.5 };
    } else if (preset === 'lowpass') {
      lowPass = { smoothing: 20.0 };
    } else if (preset === 'equalizer') {
      const balanced = [
        0.12, 0.08, 0.04, 0.0, -0.02, 0.0, 0.04, 0.06, 0.08, 0.1, 0.08, 0.05, 0.02, 0.0, 0.0,
      ];
      for (let i = 0; i < balanced.length; i++) {
        eqBands[i] = clamp(eqBands[i] + balanced[i], -0.25, 1.0);
      }
    }
  }

  const out = {};
  if (eqBands.some((g) => Math.abs(g) > 0.001)) {
    out.equalizer = eqBands.map((gain, band) => ({
      band,
      gain: Number(clamp(gain, -0.25, 1.0).toFixed(3)),
    }));
  }

  const speed = clamp(timescaleSpeed, 0.5, 2.0);
  const pitch = clamp(timescalePitch, 0.5, 2.0);
  const rate = clamp(timescaleRate, 0.5, 2.0);
  if (
    Math.abs(speed - 1.0) > 0.001 ||
    Math.abs(pitch - 1.0) > 0.001 ||
    Math.abs(rate - 1.0) > 0.001
  ) {
    out.timescale = {
      speed: Number(speed.toFixed(3)),
      pitch: Number(pitch.toFixed(3)),
      rate: Number(rate.toFixed(3)),
    };
  }

  if (rotation) out.rotation = rotation;
  if (karaoke) out.karaoke = karaoke;
  if (tremolo) out.tremolo = tremolo;
  if (vibrato) out.vibrato = vibrato;
  if (lowPass) out.lowPass = lowPass;
  return out;
}

export function toggleFilterPreset(active, preset) {
  if (preset === 'reset') {
    active.presets = [];
    active.voice_effects = { pitch: 1.0, speed: 1.0, rate: 1.0 };
    return active;
  }
  const idx = active.presets.indexOf(preset);
  if (idx >= 0) active.presets.splice(idx, 1);
  else active.presets.push(preset);
  return active;
}
