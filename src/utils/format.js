/**
 * Formatting, duration parsing, truncation, and redaction helpers.
 */

export function formatDurationMs(ms) {
  const safe = Math.max(0, Math.floor(Number(ms) || 0));
  const totalSecs = Math.floor(safe / 1000);
  const hours = Math.floor(totalSecs / 3600);
  const mins = Math.floor((totalSecs % 3600) / 60);
  const secs = totalSecs % 60;
  if (hours > 0) {
    return `${hours}:${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
  }
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

/**
 * Parses `HH:MM:SS`, `MM:SS`, integer seconds, or unit strings (`1h2m30s`).
 * Returns milliseconds or `null` if invalid.
 */
export function parseDurationMs(input) {
  if (typeof input !== 'string') return null;
  const trimmed = input.trim().toLowerCase();
  if (!trimmed) return null;

  if (trimmed.includes(':')) {
    const parts = trimmed.split(':');
    if (parts.length === 2) {
      if (!/^\d+$/.test(parts[0]) || !/^\d+$/.test(parts[1])) return null;
      const m = Number(parts[0]);
      const s = Number(parts[1]);
      if (s >= 60) return null;
      return (m * 60 + s) * 1000;
    }
    if (parts.length === 3) {
      if (!/^\d+$/.test(parts[0]) || !/^\d+$/.test(parts[1]) || !/^\d+$/.test(parts[2])) return null;
      const h = Number(parts[0]);
      const m = Number(parts[1]);
      const s = Number(parts[2]);
      if (m >= 60 || s >= 60) return null;
      return (h * 3600 + m * 60 + s) * 1000;
    }
    return null;
  }

  if (/^\d+$/.test(trimmed)) {
    return Number(trimmed) * 1000;
  }

  let totalSecs = 0;
  let num = '';
  let matched = false;
  for (const ch of trimmed) {
    if (ch >= '0' && ch <= '9') {
      num += ch;
    } else if ((ch === 'h' || ch === 'm' || ch === 's') && num.length > 0) {
      const val = Number(num);
      num = '';
      totalSecs += val * (ch === 'h' ? 3600 : ch === 'm' ? 60 : 1);
      matched = true;
    } else {
      return null;
    }
  }
  if (num.length > 0) {
    totalSecs += Number(num);
    matched = true;
  }
  return matched ? totalSecs * 1000 : null;
}

export function formatUptimeHuman(secs) {
  const safe = Math.max(0, Math.floor(Number(secs) || 0));
  const days = Math.floor(safe / 86_400);
  const hours = Math.floor((safe % 86_400) / 3_600);
  const mins = Math.floor((safe % 3_600) / 60);
  const s = safe % 60;
  if (days > 0) return `${days}d ${hours}h ${mins}m ${s}s`;
  if (hours > 0) return `${hours}h ${mins}m ${s}s`;
  if (mins > 0) return `${mins}m ${s}s`;
  return `${s}s`;
}

export function formatWithCommas(n) {
  return Math.max(0, Math.floor(Number(n) || 0)).toLocaleString('en-US');
}

export function formatMiB(bytes) {
  return (Number(bytes) / (1024 * 1024)).toFixed(1);
}

export function truncate(str, maxChars) {
  if (typeof str !== 'string') return '';
  if (str.length <= maxChars) return str;
  return `${str.slice(0, Math.max(0, maxChars - 1))}…`;
}

export function redactSensitiveText(input) {
  if (typeof input !== 'string') return '';
  let out = input;
  for (const needle of ['authorization:', 'bearer ', 'token=', 'password=', 'secret=']) {
    const lower = out.toLowerCase();
    const pos = lower.indexOf(needle);
    if (pos !== -1) {
      const start = pos + needle.length;
      let end = out.length;
      for (let i = start; i < out.length; i++) {
        const c = out[i];
        if (c === ' ' || c === '\t' || c === '\n' || c === '&' || c === ';' || c === ',') {
          end = i;
          break;
        }
      }
      out = `${out.slice(0, start)}[REDACTED]${out.slice(end)}`;
    }
  }
  return out;
}

export function renderProgressBar(posMs, lenMs, isStream) {
  if (isStream || !lenMs || lenMs <= 0) {
    return '🔴 `▬▬▬▬▬▬▬▬▬▬▬▬ LIVE`';
  }
  const width = 14;
  const ratio = Math.min(1, Math.max(0, posMs / lenMs));
  const idx = Math.round(ratio * (width - 1));
  let bar = '';
  for (let i = 0; i < width; i++) {
    bar += i === idx ? '🔘' : '▬';
  }
  return bar;
}
