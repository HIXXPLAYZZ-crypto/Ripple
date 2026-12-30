import test from 'node:test';
import assert from 'node:assert/strict';
import { BoundedCache, RippleCache } from '../src/cache/index.js';
import {
  availablePremiumFeatures,
  DenialKind,
  EntitlementStatus,
  EntitlementTier,
  ExecutionContext,
  FEATURE_REGISTRY,
  FeatureId,
  getFeatureDefinition,
} from '../src/premium/registry.js';
import { evaluateAuthorization } from '../src/premium/service.js';
import { buildAvailableFeaturesEmbed, buildLockedFeatureButtons, buildLockedFeatureEmbed } from '../src/music/dashboard/index.js';

function makeEnt(guildId, tier, status, expiresAtMs = null) {
  const now = Date.now();
  return {
    guild_id: String(guildId),
    tier,
    status,
    started_at: new Date(now - 86_400_000).toISOString(),
    expires_at: expiresAtMs !== null ? new Date(expiresAtMs).toISOString() : null,
    source: 'test',
    granted_by: '999',
    revision: 1,
  };
}

test('BoundedCache enforces LRU capacity and TTL expiration', async () => {
  const c = new BoundedCache(2, 50);
  c.set('a', 1);
  c.set('b', 2);
  assert.equal(c.get('a'), 1); // refreshes 'a'
  c.set('c', 3); // evicts 'b'
  assert.equal(c.get('b'), undefined);
  assert.equal(c.get('a'), 1);
  assert.equal(c.get('c'), 3);
  await new Promise((r) => setTimeout(r, 65));
  assert.equal(c.get('a'), undefined);
});

test('RippleCache local fallback handles cooldowns, idempotency, ownership fencing, and expired entitlement eviction', async () => {
  const cache = new RippleCache({ keyPrefix: 'test' }, 'inst-a', null, null);
  assert.equal(await cache.checkAndSetCooldown('cmd:g:u', 5), null);
  assert.ok((await cache.checkAndSetCooldown('cmd:g:u', 5)) >= 1);

  assert.equal(await cache.claimIdempotencyKey('ix:1', 60), true);
  assert.equal(await cache.claimIdempotencyKey('ix:1', 60), false);

  const tok1 = await cache.tryAcquireGuildLease('100', 30);
  assert.ok(tok1 > 0);
  assert.equal(await cache.tryAcquireGuildLease('100', 30), tok1);
  await cache.releaseGuildLease('100');

  // Expired entitlement must not be returned from cache
  await cache.setEntitlement('200', makeEnt('200', EntitlementTier.PREMIUM, EntitlementStatus.ACTIVE, Date.now() - 1000));
  assert.equal(await cache.getEntitlement('200'), null);

  // Valid entitlement cached & immediately invalidated
  await cache.setEntitlement('201', makeEnt('201', EntitlementTier.PREMIUM, EntitlementStatus.ACTIVE, Date.now() + 60_000));
  assert.equal((await cache.getEntitlement('201')).guild_id, '201');
  await cache.invalidateEntitlement('201');
  assert.equal(await cache.getEntitlement('201'), null);

  await cache.setBotOwnerStatus('42', true);
  assert.equal(await cache.getBotOwnerStatus('42'), true);
  await cache.invalidateBotOwner('42');
  assert.equal(await cache.getBotOwnerStatus('42'), null);

  await cache.close();
});

test('Premium feature registry has 53 unique definitions and gates every Available Premium feature', () => {
  assert.equal(FEATURE_REGISTRY.length, 53);
  const ids = new Set(FEATURE_REGISTRY.map((f) => f.id));
  assert.equal(ids.size, 53);

  const now = Date.now();
  const active = makeEnt('1', EntitlementTier.PREMIUM, EntitlementStatus.ACTIVE, now + 60_000);
  const lifetime = makeEnt('2', EntitlementTier.PREMIUM, EntitlementStatus.LIFETIME, null);

  for (const def of availablePremiumFeatures()) {
    // Free guild denied
    const denied = evaluateAuthorization({ def, userId: '10', guildId: '1', execCtx: ExecutionContext.API, nowMs: now });
    assert.equal(denied.allowed, false);
    assert.equal(denied.denial_kind, DenialKind.PREMIUM_REQUIRED);

    // Active & lifetime allowed
    assert.equal(evaluateAuthorization({ def, userId: '10', guildId: '1', entitlement: active, execCtx: ExecutionContext.API, nowMs: now }).allowed, true);
    assert.equal(evaluateAuthorization({ def, userId: '10', guildId: '2', entitlement: lifetime, execCtx: ExecutionContext.API, nowMs: now }).allowed, true);

    // Expired, suspended, revoked denied
    for (const bad of [
      makeEnt('1', EntitlementTier.PREMIUM, EntitlementStatus.ACTIVE, now - 1),
      makeEnt('1', EntitlementTier.PREMIUM, EntitlementStatus.EXPIRED, now - 1000),
      makeEnt('1', EntitlementTier.PREMIUM, EntitlementStatus.SUSPENDED, now + 1000),
      makeEnt('1', EntitlementTier.PREMIUM, EntitlementStatus.REVOKED, now + 1000),
    ]) {
      assert.equal(evaluateAuthorization({ def, userId: '10', guildId: '1', entitlement: bad, nowMs: now }).allowed, false);
    }

    // Bot owner bypasses in Free & expired guilds and ignores quota
    const ownerDec = evaluateAuthorization({
      def,
      userId: '42',
      guildId: '999',
      isBotOwner: true,
      currentUsage: 999999,
      execCtx: ExecutionContext.SLASH,
      nowMs: now,
    });
    assert.equal(ownerDec.allowed, true);
    assert.equal(ownerDec.owner_bypass, true);

    // Owner CANNOT bypass mandatory security failure
    assert.equal(
      evaluateAuthorization({ def, userId: '42', guildId: '999', isBotOwner: true, mandatorySecurityOk: false, nowMs: now }).allowed,
      false,
    );

    // Owner CANNOT bypass persistent guild-wide automation without guild entitlement
    assert.equal(
      evaluateAuthorization({ def, userId: '42', guildId: '999', isBotOwner: true, execCtx: ExecutionContext.SCHEDULED_TASK, nowMs: now }).allowed,
      false,
    );
  }

  // Free baseline features remain accessible without entitlement
  for (const id of [FeatureId.STANDARD_LOGGING, FeatureId.BASIC_PING_DIAGNOSTICS, FeatureId.CORE_MUSIC_PLAYBACK]) {
    assert.equal(evaluateAuthorization({ def: getFeatureDefinition(id), userId: '10', guildId: '1', nowMs: now }).allowed, true);
  }

  // Guild owner != bot owner
  const guildOwnerDenied = evaluateAuthorization({
    def: getFeatureDefinition(FeatureId.EXTENDED_LOG_RETENTION),
    userId: '888',
    guildId: '999',
    isBotOwner: false,
    nowMs: now,
  });
  assert.equal(guildOwnerDenied.allowed, false);

  // Branded locked-feature embed never advertises Planned features
  const locked = buildLockedFeatureEmbed('Extended Log Retention (90 Days)', 'Premium', 'Free').toJSON();
  assert.equal(locked.title, '🔒 Premium Feature');
  assert.equal(buildLockedFeatureButtons()[0].components.length, 2);
  const availJson = JSON.stringify(buildAvailableFeaturesEmbed().toJSON());
  assert.ok(availJson.includes('Extended Log Retention'));
  assert.ok(!availJson.includes('Custom Bot Avatar'));
});
