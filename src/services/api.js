/**
 * Native `node:http` REST API + `ws` WebSocket server for Ripple.
 * Zero extra web framework dependencies; includes security headers, CORS,
 * body limits, per-IP rate limiting, HS256 JWT auth, Discord OAuth2+PKCE,
 * and fail-closed internal entitlement management endpoints.
 */

import http from 'node:http';
import crypto from 'node:crypto';
import { WebSocketServer } from 'ws';
import { commandDocs } from '../commands/registry.js';
import {
  availableFeatures,
  EntitlementStatus,
  EntitlementTier,
  ExecutionContext,
  FEATURE_REGISTRY,
  FeatureId,
} from '../premium/registry.js';
import { EntitlementService } from '../premium/service.js';
import {
  constantTimeEq,
  generateOpaqueToken,
  generatePkcePair,
  JwtManager,
  sha256Hex,
} from '../security/index.js';
import { RippleError } from '../utils/errors.js';

function parseCookies(header = '') {
  const out = {};
  for (const part of String(header).split(';')) {
    const idx = part.indexOf('=');
    if (idx === -1) continue;
    const k = part.slice(0, idx).trim();
    const v = part.slice(idx + 1).trim();
    if (k) out[k] = decodeURIComponent(v);
  }
  return out;
}

function setSecurityHeaders(res, origin, allowedOrigins) {
  res.setHeader('X-Content-Type-Options', 'nosniff');
  res.setHeader('X-Frame-Options', 'DENY');
  res.setHeader('Referrer-Policy', 'no-referrer');
  res.setHeader('Cache-Control', 'no-store');
  if (origin && (allowedOrigins.includes(origin) || allowedOrigins.includes('*'))) {
    res.setHeader('Access-Control-Allow-Origin', origin);
    res.setHeader('Access-Control-Allow-Credentials', 'true');
    res.setHeader('Access-Control-Allow-Methods', 'GET,POST,PATCH,PUT,DELETE,OPTIONS');
    res.setHeader('Access-Control-Allow-Headers', 'Content-Type,Authorization,Idempotency-Key');
  }
}

function sendJson(res, status, data, extraHeaders = {}) {
  const body = JSON.stringify(data);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    ...extraHeaders,
  });
  res.end(body);
}

async function readJsonBody(req, maxBytes) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > maxBytes) {
        req.destroy();
        reject(new RippleError('PAYLOAD_TOO_LARGE', 'Request body too large', 413));
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => {
      if (size === 0) return resolve({});
      try {
        resolve(JSON.parse(Buffer.concat(chunks).toString('utf8')));
      } catch {
        reject(RippleError.validation('Invalid JSON payload'));
      }
    });
    req.on('error', reject);
  });
}

function extractBearer(req) {
  const auth = req.headers.authorization || '';
  if (auth.toLowerCase().startsWith('bearer ')) return auth.slice(7).trim();
  const cookies = parseCookies(req.headers.cookie);
  return cookies.ripple_access || null;
}

export function createApiServer(core) {
  const config = core.config;
  const jwt = new JwtManager(config.auth.jwtSecret.expose(), config.auth.jwtExpirationSecs);
  const rateBuckets = new Map(); // ip -> { count, resetAt }

  function checkRateLimit(ip) {
    const now = Date.now();
    const limit = config.api.rateLimitPerMin || 120;
    let bucket = rateBuckets.get(ip);
    if (!bucket || now >= bucket.resetAt) {
      bucket = { count: 0, resetAt: now + 60_000 };
      rateBuckets.set(ip, bucket);
      if (rateBuckets.size > 10_000) {
        for (const [k, v] of rateBuckets) {
          if (now >= v.resetAt) rateBuckets.delete(k);
        }
      }
    }
    bucket.count += 1;
    if (bucket.count > limit) {
      throw RippleError.rateLimited(Math.max(1, Math.ceil((bucket.resetAt - now) / 1000)));
    }
  }

  function requireAuth(req) {
    const token = extractBearer(req);
    if (!token) throw RippleError.unauthorized('Authentication required');
    return jwt.verifyAccessToken(token);
  }

  function requireInternalAdmin(req) {
    const configured = config.premium.adminToken?.expose();
    if (!configured) {
      throw RippleError.serviceUnavailable('Internal entitlement API is disabled (PREMIUM_ADMIN_TOKEN not configured)');
    }
    const auth = req.headers.authorization || '';
    const presented = auth.toLowerCase().startsWith('bearer ') ? auth.slice(7).trim() : '';
    if (!presented || !constantTimeEq(presented, configured)) {
      throw RippleError.unauthorized('Invalid internal service credential');
    }
  }

  function buildCookieHeader(name, value, maxAgeSecs) {
    const parts = [
      `${name}=${encodeURIComponent(value)}`,
      'HttpOnly',
      'SameSite=Lax',
      'Path=/',
      `Max-Age=${maxAgeSecs}`,
    ];
    if (config.auth.cookieSecure) parts.push('Secure');
    if (config.auth.cookieDomain) parts.push(`Domain=${config.auth.cookieDomain}`);
    return parts.join('; ');
  }

  const server = http.createServer(async (req, res) => {
    const requestId = crypto.randomUUID();
    res.setHeader('X-Request-Id', requestId);
    const origin = req.headers.origin;
    setSecurityHeaders(res, origin, config.api.corsOrigins);

    if (req.method === 'OPTIONS') {
      res.writeHead(204);
      res.end();
      return;
    }

    try {
      const ip = String(req.headers['x-forwarded-for'] || req.socket.remoteAddress || 'unknown').split(',')[0].trim();
      const url = new URL(req.url || '/', `http://${req.headers.host || 'localhost'}`);
      const p = url.pathname;
      const m = req.method || 'GET';

      if (p !== '/health' && p !== '/ready') checkRateLimit(ip);

      // ==================== OPERATIONAL ====================
      if (m === 'GET' && p === '/health') {
        return sendJson(res, 200, { status: 'ok', service: 'ripple', uptime_secs: core.telemetry.uptimeSecs() });
      }
      if (m === 'GET' && p === '/ready') {
        const dbOk = core.db ? await core.db.healthCheck() : false;
        const ok = dbOk || !core.db;
        return sendJson(res, ok ? 200 : 503, {
          ready: ok,
          database: dbOk,
          redis: core.cache.isRedisHealthy(),
          lavalink_healthy: core.nodes.healthyCount(),
        });
      }
      if (m === 'GET' && p === '/metrics') {
        const authTok = config.api.metricsAuthToken?.expose();
        if (authTok) {
          const presented = (req.headers.authorization || '').replace(/^Bearer\s+/i, '');
          if (!constantTimeEq(presented, authTok)) throw RippleError.unauthorized('Unauthorized');
        }
        const body = core.telemetry.renderPrometheusMetrics();
        res.writeHead(200, { 'Content-Type': 'text/plain; version=0.0.4; charset=utf-8' });
        res.end(body);
        return;
      }

      // ==================== PUBLIC API ====================
      if (m === 'GET' && p === '/api/v1/status') {
        const agg = core.shardStats.aggregate();
        return sendJson(res, 200, {
          service: 'ripple',
          version: '1.0.0',
          maintenance: core.isMaintenance(),
          redis_healthy: core.cache.isRedisHealthy(),
          database_healthy: core.db ? await core.db.healthCheck() : false,
          active_players: core.players.activeCount(),
          guilds: agg.total_guilds,
          lavalink_nodes: core.nodes.statuses(),
        });
      }
      if (m === 'GET' && p === '/api/v1/commands') {
        return sendJson(res, 200, { commands: commandDocs() });
      }
      if (m === 'GET' && p === '/api/v1/features') {
        return sendJson(res, 200, { features: availableFeatures() });
      }

      // ==================== AUTH (Discord OAuth2 + PKCE) ====================
      if (m === 'GET' && p === '/api/v1/auth/login') {
        const state = generateOpaqueToken(24);
        const { verifier, challenge } = generatePkcePair();
        await core.cache.setSessionState(`oauth:${state}`, verifier, 300);
        const authUrl = new URL('https://discord.com/oauth2/authorize');
        authUrl.searchParams.set('client_id', config.discord.clientId);
        authUrl.searchParams.set('redirect_uri', config.auth.oauthRedirectUri);
        authUrl.searchParams.set('response_type', 'code');
        authUrl.searchParams.set('scope', 'identify guilds');
        authUrl.searchParams.set('state', state);
        authUrl.searchParams.set('code_challenge', challenge);
        authUrl.searchParams.set('code_challenge_method', 'S256');
        return sendJson(res, 200, { url: authUrl.toString(), state });
      }
      if (m === 'GET' && p === '/api/v1/auth/callback') {
        const code = url.searchParams.get('code');
        const state = url.searchParams.get('state');
        if (!code || !state) throw RippleError.validation('Missing OAuth code or state');
        const verifier = await core.cache.getSessionState(`oauth:${state}`);
        if (!verifier) throw RippleError.unauthorized('Invalid or expired OAuth state');
        await core.cache.deleteSessionState(`oauth:${state}`);

        const secret = config.discord.clientSecret?.expose();
        if (!secret) throw RippleError.serviceUnavailable('DISCORD_CLIENT_SECRET is not configured');

        const form = new URLSearchParams({
          client_id: config.discord.clientId,
          client_secret: secret,
          grant_type: 'authorization_code',
          code,
          redirect_uri: config.auth.oauthRedirectUri,
          code_verifier: verifier,
        });
        const tokRes = await fetch('https://discord.com/api/v10/oauth2/token', {
          method: 'POST',
          headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
          body: form,
          signal: AbortSignal.timeout(8000),
        });
        if (!tokRes.ok) throw RippleError.unauthorized('Discord OAuth exchange failed');
        const tokData = await tokRes.json();

        const meRes = await fetch('https://discord.com/api/v10/users/@me', {
          headers: { Authorization: `Bearer ${tokData.access_token}` },
          signal: AbortSignal.timeout(8000),
        });
        if (!meRes.ok) throw RippleError.unauthorized('Could not load Discord user profile');
        const me = await meRes.json();

        const refreshRaw = generateOpaqueToken(32);
        const expiresAt = new Date(Date.now() + config.auth.refreshTokenExpirationSecs * 1000);
        let sessionId = crypto.randomUUID();
        if (core.db) {
          await core.db.ensureUser(me.id, me.username, me.global_name || null, me.avatar || null);
          const sess = await core.db.createSession(
            me.id,
            sha256Hex(refreshRaw),
            req.headers['user-agent'] || null,
            ip,
            expiresAt,
          );
          sessionId = sess.id;
        }
        const access = jwt.issueAccessToken({
          userId: me.id,
          username: me.username,
          isDev: config.isDeveloper(me.id),
          sessionId,
        });
        res.setHeader('Set-Cookie', [
          buildCookieHeader('ripple_access', access, config.auth.jwtExpirationSecs),
          buildCookieHeader('ripple_refresh', refreshRaw, config.auth.refreshTokenExpirationSecs),
        ]);
        res.writeHead(302, { Location: `${config.auth.dashboardUrl}/dashboard` });
        res.end();
        return;
      }
      if (m === 'POST' && p === '/api/v1/auth/logout') {
        res.setHeader('Set-Cookie', [
          buildCookieHeader('ripple_access', '', 0),
          buildCookieHeader('ripple_refresh', '', 0),
        ]);
        return sendJson(res, 200, { ok: true });
      }
      if (m === 'GET' && p === '/api/v1/auth/me') {
        const claims = requireAuth(req);
        return sendJson(res, 200, {
          user_id: claims.sub,
          username: claims.username,
          is_developer: Boolean(claims.is_dev),
        });
      }

      // ==================== INTERNAL ENTITLEMENT API ====================
      if (p.startsWith('/api/v1/internal/entitlements/')) {
        requireInternalAdmin(req);
        if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');

        if (m === 'GET' && p === '/api/v1/internal/entitlements/features') {
          return sendJson(res, 200, { features: FEATURE_REGISTRY });
        }
        const gMatch = p.match(/^\/api\/v1\/internal\/entitlements\/guilds\/(\d{5,25})$/);
        if (m === 'GET' && gMatch) {
          const ent = await core.entitlements.getGuildEntitlementSafe(gMatch[1]);
          return sendJson(res, 200, ent);
        }
        if (m === 'POST' && p === '/api/v1/internal/entitlements/grant') {
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          if (!body.guild_id || !body.granted_by) throw RippleError.validation('guild_id and granted_by required');
          const status = body.lifetime ? EntitlementStatus.LIFETIME : EntitlementStatus.ACTIVE;
          const expiresAt = body.lifetime
            ? null
            : new Date(Date.now() + Number(body.duration_secs || 2_592_000) * 1000).toISOString();
          const dto = await core.db.grantGuildEntitlement({
            guildId: body.guild_id,
            tier: body.tier === EntitlementTier.FREE ? EntitlementTier.FREE : EntitlementTier.PREMIUM,
            status,
            expiresAt,
            source: body.source || 'internal_service',
            grantedBy: body.granted_by,
            reason: body.reason || null,
          });
          await core.entitlements.invalidateGuild(body.guild_id);
          return sendJson(res, 200, dto);
        }
        if (m === 'POST' && p === '/api/v1/internal/entitlements/extend') {
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          const dto = await core.db.extendGuildEntitlement({
            guildId: body.guild_id,
            additionalSecs: Number(body.additional_secs),
            actorId: body.actor_id || '0',
            reason: body.reason || null,
          });
          await core.entitlements.invalidateGuild(body.guild_id);
          return sendJson(res, 200, dto);
        }
        for (const [sub, st] of [
          ['revoke', EntitlementStatus.REVOKED],
          ['suspend', EntitlementStatus.SUSPENDED],
          ['resume', EntitlementStatus.ACTIVE],
        ]) {
          if (m === 'POST' && p === `/api/v1/internal/entitlements/${sub}`) {
            const body = await readJsonBody(req, config.api.maxBodyBytes);
            const dto = await core.db.setGuildEntitlementStatus({
              guildId: body.guild_id,
              status: st,
              action: `${sub}_entitlement`,
              actorId: body.actor_id || '0',
              reason: body.reason || null,
            });
            await core.entitlements.invalidateGuild(body.guild_id);
            return sendJson(res, 200, dto);
          }
        }
        if (m === 'POST' && p === '/api/v1/internal/entitlements/owners') {
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          if (!body.user_id || !body.actor_id) throw RippleError.validation('user_id and actor_id required');
          const row = await core.db.upsertAuthorizedBotOwner({
            userId: body.user_id,
            role: body.role || 'delegated',
            grantedBy: body.actor_id,
            reason: body.reason || null,
          });
          await core.entitlements.invalidateOwner(body.user_id);
          return sendJson(res, 200, row);
        }
        const ownMatch = p.match(/^\/api\/v1\/internal\/entitlements\/owners\/(\d{5,25})$/);
        if (m === 'DELETE' && ownMatch) {
          const ok = await core.db.revokeAuthorizedBotOwner(ownMatch[1], '0', 'Revoked via internal API');
          await core.entitlements.invalidateOwner(ownMatch[1]);
          return sendJson(res, 200, { revoked: ok });
        }
        if (m === 'POST' && p === '/api/v1/internal/entitlements/features/sync') {
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          const ov = await core.db.upsertFeatureOverride({
            guildId: body.guild_id,
            featureId: body.feature_id,
            enabled: Boolean(body.enabled),
            customLimit: body.custom_limit ?? null,
            reason: body.reason || null,
            grantedBy: body.actor_id || '0',
            expiresAt: body.expires_at || null,
          });
          await core.entitlements.invalidateOverride(body.guild_id, body.feature_id);
          return sendJson(res, 200, ov);
        }
      }

      // ==================== AUTHENTICATED USER & GUILD ROUTES ====================
      const claims = requireAuth(req);
      const userId = claims.sub;

      const guildRoute = p.match(/^\/api\/v1\/guilds\/(\d{5,25})(\/.*)?$/);
      if (guildRoute) {
        const gid = guildRoute[1];
        const sub = guildRoute[2] || '';
        if (m === 'GET' && sub === '/config') {
          return sendJson(res, 200, await core.getGuildConfig(gid));
        }
        if (m === 'PATCH' && sub === '/config') {
          if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          const updated = await core.db.updateGuildSettings(gid, body);
          await core.updateGuildConfigCache(gid, updated);
          core.recordAuditAsync({ guildId: gid, actorId: userId, action: 'api_config_update', source: 'api', requestId });
          return sendJson(res, 200, updated);
        }
        if (m === 'GET' && sub === '/player') {
          return sendJson(res, 200, core.players.getSnapshot(gid));
        }
        if (m === 'POST' && sub === '/player/action') {
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          const snap = await core.executePlaybackAction(gid, body, userId);
          return sendJson(res, 200, snap);
        }
        if (m === 'GET' && sub === '/audit-logs') {
          if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
          const days = await core.entitlements.effectiveLogRetentionDays(userId, gid);
          const rows = await core.db.listAuditLogsWithinDays(gid, days, 50, 0);
          return sendJson(res, 200, { retention_days: days, logs: rows });
        }
        if (m === 'GET' && sub === '/entitlement') {
          const ent = await core.entitlements.getGuildEntitlementSafe(gid);
          const dec = await core.entitlements.authorizeFeature(
            userId,
            gid,
            FeatureId.EXTENDED_LOG_RETENTION,
            ExecutionContext.API,
          );
          return sendJson(res, 200, { entitlement: ent, extended_log_retention: dec });
        }
      }

      if (m === 'GET' && p === '/api/v1/playlists') {
        if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
        return sendJson(res, 200, { playlists: await core.db.listUserPlaylists(userId) });
      }
      if (m === 'GET' && p === '/api/v1/favorites') {
        if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
        return sendJson(res, 200, { favorites: await core.db.listFavorites(userId, 50, 0) });
      }
      if (m === 'GET' && p === '/api/v1/history') {
        if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
        return sendJson(res, 200, { history: await core.db.listHistory(userId, 50, 0) });
      }
      if (m === 'GET' && p === '/api/v1/stats') {
        if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
        return sendJson(res, 200, await core.db.getUserStats(userId));
      }

      // Developer admin endpoints
      if (p.startsWith('/api/v1/admin/')) {
        if (!claims.is_dev) throw RippleError.forbidden('Developer access required');
        if (m === 'GET' && p === '/api/v1/admin/overview') {
          return sendJson(res, 200, await core.buildBotstatsReport());
        }
        if (m === 'POST' && p === '/api/v1/admin/maintenance') {
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          await core.setMaintenance(Boolean(body.enabled), body.reason || 'API toggle', userId);
          return sendJson(res, 200, { maintenance: core.isMaintenance() });
        }
        if (m === 'POST' && p === '/api/v1/admin/blacklist') {
          if (!core.db) throw RippleError.serviceUnavailable('Database unavailable');
          const body = await readJsonBody(req, config.api.maxBodyBytes);
          await core.db.addBlacklist(body.target_type, body.target_id, body.reason || '', userId, null);
          return sendJson(res, 200, { ok: true });
        }
      }

      // Return structured error if premium gate throws
      EntitlementService.assertAllowed;
      throw RippleError.notFound('Endpoint not found');
    } catch (err) {
      if (err instanceof RippleError) {
        return sendJson(res, err.httpStatus, {
          error: err.code,
          message: err.publicMessage(),
          request_id: requestId,
          ...(err.code === 'PREMIUM_REQUIRED'
            ? {
                feature_id: err.featureId,
                feature_name: err.featureName,
                required_plan: err.requiredPlan,
                current_plan: err.currentPlan,
              }
            : {}),
        });
      }
      core.logger?.error({ err: err?.message, requestId }, 'Unhandled API error');
      return sendJson(res, 500, { error: 'INTERNAL_ERROR', message: 'Internal server error', request_id: requestId });
    }
  });

  // WebSocket server at /ws
  const wss = new WebSocketServer({ server, path: '/ws', maxPayload: 16_384 });
  const unsubEvents = core.cache.onEvent((env) => {
    const serialized = JSON.stringify(env);
    for (const ws of wss.clients) {
      if (ws.readyState !== 1) continue;
      if (ws.bufferedAmount > 256_000) continue; // slow-client protection
      if (!env.guild_id || ws._subscribedGuilds?.has(env.guild_id)) {
        ws.send(serialized);
      }
    }
  });

  wss.on('connection', (ws, req) => {
    if (wss.clients.size > 500) {
      ws.close(1013, 'Connection limit reached');
      return;
    }
    const token = extractBearer(req) || new URL(req.url || '/', 'http://localhost').searchParams.get('token');
    try {
      ws._claims = jwt.verifyAccessToken(token);
    } catch {
      ws.close(4401, 'Unauthorized');
      return;
    }
    ws._subscribedGuilds = new Set();
    core.telemetry.wsConnections = wss.clients.size;

    ws.on('message', (data) => {
      try {
        const msg = JSON.parse(data.toString('utf8'));
        if (msg.type === 'subscribe' && /^\d{5,25}$/.test(String(msg.guild_id || ''))) {
          const gid = String(msg.guild_id);
          ws._subscribedGuilds.add(gid);
          ws.send(JSON.stringify({ type: 'PLAYER_STATE', guild_id: gid, snapshot: core.players.getSnapshot(gid) }));
        } else if (msg.type === 'ping') {
          ws.send(JSON.stringify({ type: 'pong', ts: Date.now() }));
        }
      } catch {
        // ignore invalid client frame
      }
    });

    ws.on('close', () => {
      core.telemetry.wsConnections = wss.clients.size;
    });
  });

  server.on('close', () => {
    unsubEvents?.();
    wss.close();
  });

  return server;
}
