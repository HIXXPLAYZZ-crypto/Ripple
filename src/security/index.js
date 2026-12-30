/**
 * Security primitives using native `node:crypto`, `node:dns`, and `node:net`:
 * - HS256 JWT sign & verify (short-lived access tokens)
 * - PKCE S256 generation
 * - Constant-time comparisons, SHA-256, HMAC-SHA256, opaque token generator
 * - Strict SSRF URL & DNS validation (blocks private/loopback/link-local/CGNAT/metadata IPs)
 * - Guild prefix validation & sanitization
 */

import crypto from 'node:crypto';
import dns from 'node:dns/promises';
import net from 'node:net';
import { RippleError } from '../utils/errors.js';

export const DISCORD_PERMS = {
  ADMINISTRATOR: 1n << 3n,
  MANAGE_GUILD: 1n << 5n,
  canManageGuild(bits, isOwner = false) {
    const b = BigInt(bits || 0);
    return (
      Boolean(isOwner) ||
      (b & this.ADMINISTRATOR) === this.ADMINISTRATOR ||
      (b & this.MANAGE_GUILD) === this.MANAGE_GUILD
    );
  },
};

function base64UrlEncode(buf) {
  return Buffer.from(buf).toString('base64url');
}

function base64UrlDecode(str) {
  return Buffer.from(str, 'base64url');
}

export class JwtManager {
  #secret;
  constructor(secret, expirationSecs = 900) {
    if (!secret || secret.length < 32) {
      throw RippleError.config('JWT secret must be at least 32 bytes');
    }
    this.#secret = secret;
    this.expirationSecs = expirationSecs;
    this.issuer = 'ripple-api';
    this.audience = 'ripple-dashboard';
  }

  issueAccessToken({ userId, username, isDev, sessionId }) {
    const now = Math.floor(Date.now() / 1000);
    const header = base64UrlEncode(JSON.stringify({ alg: 'HS256', typ: 'JWT' }));
    const payload = base64UrlEncode(
      JSON.stringify({
        sub: String(userId),
        username: String(username),
        is_dev: Boolean(isDev),
        sid: String(sessionId),
        iat: now,
        exp: now + this.expirationSecs,
        iss: this.issuer,
        aud: this.audience,
      }),
    );
    const sig = crypto
      .createHmac('sha256', this.#secret)
      .update(`${header}.${payload}`)
      .digest('base64url');
    return `${header}.${payload}.${sig}`;
  }

  verifyAccessToken(token) {
    if (typeof token !== 'string') {
      throw RippleError.unauthorized('Invalid or expired session token');
    }
    const parts = token.split('.');
    if (parts.length !== 3) {
      throw RippleError.unauthorized('Invalid or expired session token');
    }
    const [headerB64, payloadB64, sigB64] = parts;
    const expectedSig = crypto
      .createHmac('sha256', this.#secret)
      .update(`${headerB64}.${payloadB64}`)
      .digest('base64url');
    if (!constantTimeEq(sigB64, expectedSig)) {
      throw RippleError.unauthorized('Invalid or expired session token');
    }
    let header;
    let claims;
    try {
      header = JSON.parse(base64UrlDecode(headerB64).toString('utf8'));
      claims = JSON.parse(base64UrlDecode(payloadB64).toString('utf8'));
    } catch {
      throw RippleError.unauthorized('Invalid or expired session token');
    }
    const now = Math.floor(Date.now() / 1000);
    if (
      header.alg !== 'HS256' ||
      claims.iss !== this.issuer ||
      claims.aud !== this.audience ||
      typeof claims.exp !== 'number' ||
      claims.exp <= now
    ) {
      throw RippleError.unauthorized('Invalid or expired session token');
    }
    return claims;
  }
}

export function generateOpaqueToken(bytes = 32) {
  return crypto.randomBytes(bytes).toString('base64url');
}

export function sha256Hex(input) {
  return crypto.createHash('sha256').update(String(input)).digest('hex');
}

export function hmacSignHex(secret, payload) {
  return crypto.createHmac('sha256', String(secret)).update(String(payload)).digest('hex');
}

export function constantTimeEq(a, b) {
  const bufA = Buffer.from(String(a), 'utf8');
  const bufB = Buffer.from(String(b), 'utf8');
  if (bufA.length !== bufB.length) {
    // Still perform constant-time compare against self to avoid early length leak timing spikes.
    crypto.timingSafeEqual(bufA, bufA);
    return false;
  }
  return crypto.timingSafeEqual(bufA, bufB);
}

export function generatePkcePair() {
  const verifier = generateOpaqueToken(32);
  const challenge = crypto.createHash('sha256').update(verifier).digest('base64url');
  return { verifier, challenge };
}

export function isDisallowedIp(ip) {
  const clean = String(ip).trim().replace(/^\[/, '').replace(/\]$/, '');
  const version = net.isIP(clean);
  if (version === 4) return isDisallowedIpv4(clean);
  if (version === 6) return isDisallowedIpv6(clean);
  return true;
}

function isDisallowedIpv4(ip) {
  const octets = ip.split('.').map(Number);
  if (octets.length !== 4 || octets.some((n) => Number.isNaN(n) || n < 0 || n > 255)) return true;
  const [a, b, c] = octets;
  if (a === 0 || a === 10 || a === 127) return true; // unspecified, private, loopback
  if (a === 100 && b >= 64 && b <= 127) return true; // CGNAT
  if (a === 169 && b === 254) return true; // link-local / cloud metadata
  if (a === 172 && b >= 16 && b <= 31) return true; // private
  if (a === 192 && b === 168) return true; // private
  if (a === 192 && b === 0 && c === 2) return true; // TEST-NET-1
  if (a === 198 && (b === 18 || b === 19)) return true; // benchmarking
  if (a === 198 && b === 51 && c === 100) return true; // TEST-NET-2
  if (a === 203 && b === 0 && c === 113) return true; // TEST-NET-3
  if (a >= 224) return true; // multicast & reserved & broadcast
  return false;
}

function isDisallowedIpv6(ip) {
  const lower = ip.toLowerCase();
  if (lower === '::' || lower === '::1') return true;
  if (lower.startsWith('::ffff:')) {
    const mapped = lower.slice('::ffff:'.length);
    if (net.isIP(mapped) === 4) return isDisallowedIpv4(mapped);
  }
  const firstGroup = lower.split(':')[0];
  const seg0 = firstGroup ? parseInt(firstGroup, 16) : 0;
  if ((seg0 & 0xfe00) === 0xfc00) return true; // ULA fc00::/7
  if ((seg0 & 0xffc0) === 0xfe80) return true; // link-local fe80::/10
  if ((seg0 & 0xff00) === 0xff00) return true; // multicast ff00::/8
  return false;
}

export async function validateExternalUrlSsrf(raw) {
  let url;
  try {
    url = new URL(String(raw).trim());
  } catch (e) {
    throw RippleError.validation(`Invalid URL: ${e.message}`);
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') {
    throw RippleError.security('Only http and https URLs are permitted');
  }
  if (url.username || url.password) {
    throw RippleError.security('URLs with embedded credentials are not permitted');
  }
  const host = url.hostname.toLowerCase().replace(/^\[/, '').replace(/\]$/, '');
  if (
    !host ||
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host.endsWith('.local') ||
    host.endsWith('.internal') ||
    host === 'metadata.google.internal'
  ) {
    throw RippleError.security('Internal hostnames are not permitted');
  }
  if (net.isIP(host) !== 0) {
    if (isDisallowedIp(host)) {
      throw RippleError.security('Target IP address is blocked by SSRF policy');
    }
    return url;
  }
  let records;
  try {
    records = await dns.lookup(host, { all: true, verbatim: true });
  } catch {
    throw RippleError.validation('Could not resolve host');
  }
  if (!records || records.length === 0) {
    throw RippleError.validation('Host did not resolve to any address');
  }
  for (const rec of records) {
    if (isDisallowedIp(rec.address)) {
      throw RippleError.security('Resolved host IP is blocked by SSRF policy');
    }
  }
  return url;
}

export function validatePrefix(raw) {
  const trimmed = String(raw ?? '').trim();
  if (trimmed === '' || trimmed.toLowerCase() === 'none') {
    return '';
  }
  if (/\s/.test(trimmed)) {
    throw RippleError.validation('Prefix cannot contain internal whitespace.');
  }
  if ([...trimmed].length > 5) {
    throw RippleError.validation('Prefix cannot be longer than 5 characters.');
  }
  // eslint-disable-next-line no-control-regex
  if (/[\x00-\x1f\x7f]/.test(trimmed)) {
    throw RippleError.validation('Prefix cannot contain control characters.');
  }
  if (
    trimmed.includes('@everyone') ||
    trimmed.includes('@here') ||
    trimmed.includes('<@') ||
    trimmed.includes('<#') ||
    trimmed.includes('`')
  ) {
    throw RippleError.validation('Prefix contains disallowed Discord formatting or mention characters.');
  }
  return trimmed;
}
