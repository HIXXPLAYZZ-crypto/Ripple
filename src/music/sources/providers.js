/**
 * Optional authorized metadata providers:
 * - Spotify metadata-only client (never provides audio streaming)
 * - Authorized lyrics API client (no restricted scraping)
 */

import { RippleError } from '../../utils/errors.js';

export function extractSpotifyTrackId(input) {
  if (typeof input !== 'string') return null;
  const trimmed = input.trim();
  const uriMatch = trimmed.match(/^spotify:track:([A-Za-z0-9]{10,32})$/);
  if (uriMatch) return uriMatch[1];
  try {
    const u = new URL(trimmed);
    if (!u.hostname.endsWith('spotify.com')) return null;
    const match = u.pathname.match(/\/track\/([A-Za-z0-9]{10,32})/);
    return match ? match[1] : null;
  } catch {
    return null;
  }
}

export class SpotifyMetadataClient {
  constructor(cfg) {
    this.cfg = cfg;
    this.cachedToken = null;
    this.tokenExpiresAt = 0;
  }

  isEnabled() {
    return Boolean(this.cfg && this.cfg.clientId && this.cfg.clientSecret);
  }

  async #getAccessToken() {
    if (!this.isEnabled()) return null;
    if (this.cachedToken && Date.now() < this.tokenExpiresAt - 30_000) {
      return this.cachedToken;
    }
    const creds = Buffer.from(
      `${this.cfg.clientId}:${this.cfg.clientSecret.expose()}`,
      'utf8',
    ).toString('base64');
    const res = await fetch('https://accounts.spotify.com/api/token', {
      method: 'POST',
      headers: {
        Authorization: `Basic ${creds}`,
        'Content-Type': 'application/x-www-form-urlencoded',
      },
      body: 'grant_type=client_credentials',
      signal: AbortSignal.timeout(8000),
    });
    if (!res.ok) {
      throw RippleError.serviceUnavailable(`Spotify token endpoint returned HTTP ${res.status}`);
    }
    const body = await res.json();
    this.cachedToken = body.access_token;
    this.tokenExpiresAt = Date.now() + Number(body.expires_in || 3600) * 1000;
    return this.cachedToken;
  }

  async resolveTrackMetadataQuery(input) {
    const trackId = extractSpotifyTrackId(input);
    if (!trackId || !this.isEnabled()) return null;
    const token = await this.#getAccessToken();
    const res = await fetch(`https://api.spotify.com/v1/tracks/${trackId}`, {
      headers: { Authorization: `Bearer ${token}` },
      signal: AbortSignal.timeout(8000),
    });
    if (!res.ok) return null;
    const data = await res.json();
    const artists = Array.isArray(data.artists)
      ? data.artists.map((a) => a.name).filter(Boolean).join(', ')
      : '';
    if (!data.name) return null;
    return `${data.name} ${artists}`.trim();
  }
}

export class AuthorizedLyricsClient {
  constructor(cfg) {
    this.cfg = cfg;
  }

  isEnabled() {
    return Boolean(this.cfg && this.cfg.apiUrl);
  }

  async fetchLyrics(title, artist = '') {
    if (!this.isEnabled()) {
      return { available: false, reason: 'No authorized lyrics provider is configured on this instance.' };
    }
    const url = new URL(this.cfg.apiUrl);
    url.searchParams.set('title', String(title || '').trim());
    if (artist) url.searchParams.set('artist', String(artist).trim());
    const headers = {};
    if (this.cfg.apiKey && !this.cfg.apiKey.isEmpty()) {
      headers.Authorization = `Bearer ${this.cfg.apiKey.expose()}`;
    }
    try {
      const res = await fetch(url, {
        headers,
        signal: AbortSignal.timeout(8000),
      });
      if (res.status === 404) {
        return { available: false, reason: 'Lyrics not found for this track.' };
      }
      if (!res.ok) {
        return { available: false, reason: `Lyrics provider returned HTTP ${res.status}.` };
      }
      const data = await res.json();
      if (!data.lyrics || typeof data.lyrics !== 'string') {
        return { available: false, reason: 'No lyrics returned for this track.' };
      }
      return {
        available: true,
        title: data.title || title,
        artist: data.artist || artist,
        lyrics: data.lyrics,
        source: data.source || 'Authorized Provider',
      };
    } catch {
      return { available: false, reason: 'Lyrics provider temporarily unreachable.' };
    }
  }
}
