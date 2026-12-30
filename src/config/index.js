/**
 * Strongly typed, validated environment configuration for Ripple.
 * Redacts all sensitive credentials in safe summaries and supports IPv6 hosts,
 * URL-encoded credentials, multiple Lavalink nodes, and optional integrations.
 */

import 'dotenv/config';
import net from 'node:net';
import { RippleError } from '../utils/errors.js';

export class RedactedValue {
  #value;
  constructor(val) {
    this.#value = String(val ?? '');
  }
  expose() { return this.#value; }
  isEmpty() { return this.#value.length === 0; }
  get length() { return this.#value.length; }
  toString() { return '[REDACTED]'; }
  toJSON() { return '[REDACTED]'; }
  [Symbol.for('nodejs.util.inspect.custom')]() { return '[REDACTED]'; }
}

function getNonEmpty(env, key) {
  const val = env[key];
  if (typeof val !== 'string') return null;
  const trimmed = val.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function getOr(env, key, def) {
  return getNonEmpty(env, key) ?? def;
}

function parseBool(env, key, def = false) {
  const v = getNonEmpty(env, key);
  if (v === null) return def;
  return ['1', 'true', 'yes', 'on'].includes(v.toLowerCase());
}

function parseIntRange(env, key, def, min = 0, max = Number.MAX_SAFE_INTEGER) {
  const v = getNonEmpty(env, key);
  if (v === null) return def;
  if (!/^-?\d+$/.test(v)) throw RippleError.config(`${key} must be a valid integer`);
  const n = Number(v);
  if (!Number.isSafeInteger(n) || n < min || n > max) {
    throw RippleError.config(`${key} must be between ${min} and ${max}`);
  }
  return n;
}

function parseIdSet(raw) {
  const set = new Set();
  for (const part of String(raw || '').split(',')) {
    const clean = part.trim();
    if (/^\d{5,25}$/.test(clean)) set.add(clean);
  }
  return set;
}

function parseIdList(raw) {
  return [...parseIdSet(raw)].sort();
}

function validatePostgresUrl(raw) {
  let u;
  try { u = new URL(raw); } catch {
    throw RippleError.config('Invalid DATABASE_URL format');
  }
  if (u.protocol !== 'postgres:' && u.protocol !== 'postgresql:') {
    throw RippleError.config('DATABASE_URL must use postgres:// or postgresql:// scheme');
  }
  if (!u.hostname) throw RippleError.config('DATABASE_URL must include a host');
}

function validateRedisUrl(raw) {
  let u;
  try { u = new URL(raw); } catch {
    throw RippleError.config('Invalid REDIS_URL format');
  }
  if (u.protocol !== 'redis:' && u.protocol !== 'rediss:') {
    throw RippleError.config('REDIS_URL must use redis:// or rediss:// scheme');
  }
}

function validateBindHost(host) {
  if (host.toLowerCase() === 'localhost') return;
  const clean = host.replace(/^\[/, '').replace(/\]$/, '');
  if (net.isIP(clean) === 0) {
    throw RippleError.config(`API_HOST must be an IPv4/IPv6 address or localhost, got '${host}'`);
  }
}

function parseLavalinkNodes(env) {
  const nodes = [];
  for (let i = 1; i <= 32; i++) {
    const hostRaw = getNonEmpty(env, `LAVALINK_NODE_${i}_HOST`);
    if (!hostRaw) continue;
    const host = hostRaw.replace(/^\[/, '').replace(/\]$/, '');
    const password = getNonEmpty(env, `LAVALINK_NODE_${i}_PASSWORD`);
    if (!password) throw RippleError.config(`LAVALINK_NODE_${i}_PASSWORD is required`);
    const port = parseIntRange(env, `LAVALINK_NODE_${i}_PORT`, 2333, 1, 65535);
    const secure = parseBool(env, `LAVALINK_NODE_${i}_SECURE`, false);
    const name = getOr(env, `LAVALINK_NODE_${i}_NAME`, `node-${i}`);
    const region = getOr(env, `LAVALINK_NODE_${i}_REGION`, 'default');
    const maxPlayers = parseIntRange(env, `LAVALINK_NODE_${i}_MAX_PLAYERS`, 500, 1, 50000);
    const hostAddr = host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`;
    nodes.push({
      name,
      host,
      port,
      password: new RedactedValue(password),
      secure,
      region,
      maxPlayers,
      restBaseUrl: `${secure ? 'https' : 'http'}://${hostAddr}`,
      wsUrl: `${secure ? 'wss' : 'ws'}://${hostAddr}/v4/websocket`,
    });
  }

  if (nodes.length === 0) {
    const hostRaw = getNonEmpty(env, 'LAVALINK_NODE_HOST');
    if (hostRaw) {
      const password = getNonEmpty(env, 'LAVALINK_NODE_PASSWORD');
      if (!password) throw RippleError.config('LAVALINK_NODE_PASSWORD is required');
      const host = hostRaw.replace(/^\[/, '').replace(/\]$/, '');
      const port = parseIntRange(env, 'LAVALINK_NODE_PORT', 2333, 1, 65535);
      const secure = parseBool(env, 'LAVALINK_NODE_SECURE', false);
      const hostAddr = host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`;
      nodes.push({
        name: getOr(env, 'LAVALINK_NODE_NAME', 'primary'),
        host,
        port,
        password: new RedactedValue(password),
        secure,
        region: getOr(env, 'LAVALINK_NODE_REGION', 'default'),
        maxPlayers: parseIntRange(env, 'LAVALINK_NODE_MAX_PLAYERS', 500, 1, 50000),
        restBaseUrl: `${secure ? 'https' : 'http'}://${hostAddr}`,
        wsUrl: `${secure ? 'wss' : 'ws'}://${hostAddr}/v4/websocket`,
      });
    }
  }

  return nodes;
}

/**
 * Load & validate config for mode: 'bot' | 'api' | 'worker' | 'migrate' | 'all'.
 */
export function loadConfig(env = process.env, mode = 'all') {
  const envNameRaw = getOr(env, 'ENVIRONMENT', getOr(env, 'NODE_ENV', 'development')).toLowerCase();
  const environment =
    envNameRaw === 'production' || envNameRaw === 'prod'
      ? 'production'
      : envNameRaw === 'staging' || envNameRaw === 'stage'
        ? 'staging'
        : 'development';
  const isProduction = environment === 'production';

  const tokenRaw = getNonEmpty(env, 'DISCORD_TOKEN');
  if (!tokenRaw && (mode === 'bot' || mode === 'all')) {
    throw RippleError.config('DISCORD_TOKEN is required for the bot service');
  }

  const clientId = getNonEmpty(env, 'DISCORD_CLIENT_ID');
  if (clientId && !/^\d{5,25}$/.test(clientId)) {
    throw RippleError.config('DISCORD_CLIENT_ID must be a valid snowflake');
  }
  if (!clientId && (mode === 'bot' || mode === 'api' || mode === 'all')) {
    throw RippleError.config('DISCORD_CLIENT_ID is required');
  }

  const clientSecretRaw = getNonEmpty(env, 'DISCORD_CLIENT_SECRET');
  if (!clientSecretRaw && isProduction && (mode === 'api' || mode === 'all')) {
    throw RippleError.config('DISCORD_CLIENT_SECRET is required in production API mode');
  }

  const dbUrlRaw = getNonEmpty(env, 'DATABASE_URL');
  if (!dbUrlRaw) throw RippleError.config('DATABASE_URL is required');
  validatePostgresUrl(dbUrlRaw);

  const redisUrlRaw = getNonEmpty(env, 'REDIS_URL');
  if (redisUrlRaw) validateRedisUrl(redisUrlRaw);

  const lavalinkNodes = parseLavalinkNodes(env);
  if (lavalinkNodes.length === 0 && (mode === 'bot' || mode === 'all')) {
    throw RippleError.config('At least one LAVALINK_NODE_1_* configuration is required');
  }

  const apiHost = getOr(env, 'API_HOST', '0.0.0.0');
  validateBindHost(apiHost);

  const jwtRaw =
    getNonEmpty(env, 'JWT_SECRET') ??
    (isProduction && (mode === 'api' || mode === 'all')
      ? ''
      : 'dev-only-ripple-jwt-secret-change-me-in-production-32bytes');
  if ((mode === 'api' || mode === 'all') && jwtRaw.length < 32) {
    throw RippleError.config('JWT_SECRET must be at least 32 characters long');
  }

  const sessionRaw =
    getNonEmpty(env, 'SESSION_SECRET') ??
    (isProduction && (mode === 'api' || mode === 'all')
      ? ''
      : 'dev-only-ripple-session-secret-change-me-in-prod-32bytes');
  if ((mode === 'api' || mode === 'all') && sessionRaw.length < 32) {
    throw RippleError.config('SESSION_SECRET must be at least 32 characters long');
  }

  const developerUserIds = parseIdSet(getOr(env, 'DEVELOPER_USER_IDS', ''));
  const botOwnerIds = parseIdSet(getOr(env, 'BOT_OWNER_IDS', ''));
  for (const id of developerUserIds) botOwnerIds.add(id);

  const spotifyClientId = getNonEmpty(env, 'SPOTIFY_CLIENT_ID');
  const spotifyClientSecret = getNonEmpty(env, 'SPOTIFY_CLIENT_SECRET');
  const lyricsUrl = getNonEmpty(env, 'LYRICS_API_URL');

  const testGuildId = getNonEmpty(env, 'DISCORD_TEST_GUILD_ID');
  if (testGuildId && !/^\d{5,25}$/.test(testGuildId)) {
    throw RippleError.config('DISCORD_TEST_GUILD_ID must be a valid snowflake');
  }

  const logLevel =
    getNonEmpty(env, 'LOG_LEVEL') ??
    (isProduction ? 'info' : 'debug');

  return {
    environment,
    isProduction,
    logLevel,
    metricsPort: parseIntRange(env, 'METRICS_PORT', 9090, 1, 65535),
    discord: {
      token: new RedactedValue(tokenRaw ?? ''),
      clientId: clientId ?? '',
      clientSecret: clientSecretRaw ? new RedactedValue(clientSecretRaw) : null,
      publicKey: getNonEmpty(env, 'DISCORD_PUBLIC_KEY'),
      defaultPrefix: env.DISCORD_DEFAULT_PREFIX !== undefined ? String(env.DISCORD_DEFAULT_PREFIX) : '!',
      testGuildId,
      developerUserIds,
      shardCount: parseIntRange(env, 'DISCORD_SHARD_COUNT', 0, 0, 2048),
    },
    database: {
      url: new RedactedValue(dbUrlRaw),
      maxConnections: parseIntRange(env, 'DATABASE_MAX_CONNECTIONS', 20, 1, 200),
      minConnections: parseIntRange(env, 'DATABASE_MIN_CONNECTIONS', 2, 0, 200),
      connectTimeoutSecs: parseIntRange(env, 'DATABASE_CONNECT_TIMEOUT_SECS', 10, 1, 120),
      queryTimeoutSecs: parseIntRange(env, 'DATABASE_QUERY_TIMEOUT_SECS', 15, 1, 120),
    },
    redis: {
      url: redisUrlRaw ? new RedactedValue(redisUrlRaw) : null,
      host: getOr(env, 'REDIS_HOST', 'localhost'),
      port: parseIntRange(env, 'REDIS_PORT', 6379, 1, 65535),
      password: getNonEmpty(env, 'REDIS_PASSWORD') ? new RedactedValue(getNonEmpty(env, 'REDIS_PASSWORD')) : null,
      db: parseIntRange(env, 'REDIS_DB', 0, 0, 15),
      tls: parseBool(env, 'REDIS_TLS', false),
      keyPrefix: getOr(env, 'REDIS_KEY_PREFIX', 'ripple'),
      connectTimeoutMs: parseIntRange(env, 'REDIS_CONNECT_TIMEOUT_MS', 2000, 100, 30000),
      operationTimeoutMs: parseIntRange(env, 'REDIS_OPERATION_TIMEOUT_MS', 1500, 100, 30000),
      maxRetries: parseIntRange(env, 'REDIS_MAX_RETRIES', 3, 0, 10),
    },
    lavalinkNodes,
    spotify:
      spotifyClientId && spotifyClientSecret
        ? { clientId: spotifyClientId, clientSecret: new RedactedValue(spotifyClientSecret) }
        : null,
    lyrics: lyricsUrl
      ? {
          apiUrl: lyricsUrl,
          apiKey: getNonEmpty(env, 'LYRICS_API_KEY')
            ? new RedactedValue(getNonEmpty(env, 'LYRICS_API_KEY'))
            : null,
        }
      : null,
    api: {
      enabled: parseBool(env, 'API_ENABLED', true),
      host: apiHost,
      port: parseIntRange(env, 'API_PORT', 4000, 1, 65535),
      publicUrl: getOr(env, 'API_PUBLIC_URL', 'http://localhost:4000'),
      corsOrigins: getOr(env, 'API_CORS_ORIGINS', 'http://localhost:3000')
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
      maxBodyBytes: parseIntRange(env, 'API_MAX_BODY_BYTES', 1_048_576, 1024, 16_777_216),
      rateLimitPerMin: parseIntRange(env, 'API_RATE_LIMIT_PER_MIN', 120, 10, 100_000),
      metricsAuthToken: getNonEmpty(env, 'METRICS_AUTH_TOKEN')
        ? new RedactedValue(getNonEmpty(env, 'METRICS_AUTH_TOKEN'))
        : null,
    },
    auth: {
      jwtSecret: new RedactedValue(jwtRaw),
      jwtExpirationSecs: parseIntRange(env, 'JWT_EXPIRATION', 900, 60, 86_400),
      refreshTokenExpirationSecs: parseIntRange(env, 'REFRESH_TOKEN_EXPIRATION', 604_800, 3600, 2_592_000),
      sessionSecret: new RedactedValue(sessionRaw),
      oauthRedirectUri: getOr(env, 'OAUTH_REDIRECT_URI', 'http://localhost:4000/api/v1/auth/callback'),
      dashboardUrl: getOr(env, 'DASHBOARD_URL', 'http://localhost:3000'),
      cookieSecure: parseBool(env, 'COOKIE_SECURE', isProduction),
      cookieDomain: getNonEmpty(env, 'COOKIE_DOMAIN'),
    },
    premium: {
      botOwnerIds,
      upgradeUrl: getNonEmpty(env, 'PREMIUM_UPGRADE_URL'),
      supportUrl: getNonEmpty(env, 'PREMIUM_SUPPORT_URL'),
      adminToken: getNonEmpty(env, 'PREMIUM_ADMIN_TOKEN')
        ? new RedactedValue(getNonEmpty(env, 'PREMIUM_ADMIN_TOKEN'))
        : null,
    },
    publicTeam: {
      rootOwnerId: /^\d{5,25}$/.test(getOr(env, 'PUBLIC_ROOT_OWNER_ID', ''))
        ? getNonEmpty(env, 'PUBLIC_ROOT_OWNER_ID')
        : null,
      publicOwnerIds: parseIdList(getOr(env, 'PUBLIC_BOT_OWNER_IDS', '')),
      developerIds: parseIdList(getOr(env, 'PUBLIC_DEVELOPER_IDS', '')),
    },
    isDeveloper(userId) {
      return this.discord.developerUserIds.has(String(userId));
    },
    isRootBotOwner(userId) {
      return this.premium.botOwnerIds.has(String(userId));
    },
  };
}
