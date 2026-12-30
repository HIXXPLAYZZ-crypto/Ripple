/**
 * Authoritative centralized feature-gating & entitlement authorization service.
 *
 * Evaluation order:
 * 1. Validate identity, execution context, and mandatory security permissions.
 * 2. Check authoritative bot-owner authorization (trusted config + active DB owners).
 * 3. If authorized bot owner (and not persistent guild-wide automation), bypass
 *    premium tier restrictions and commercial usage quotas.
 * 4. Otherwise, check whether the feature is available on Free.
 * 5. If Premium is required, validate guild entitlement (fail-closed on DB outage).
 * 6. Enforce feature overrides and commercial usage limits.
 * 7. Return a typed AccessDecision object.
 */

import { RippleError } from '../utils/errors.js';
import {
  AccessLevel,
  DenialKind,
  EntitlementStatus,
  EntitlementTier,
  ExecutionContext,
  FeatureAvailability,
  FeatureId,
  FREE_LOG_RETENTION_DAYS,
  PREMIUM_LOG_RETENTION_DAYS,
  freeDefaultEntitlement,
  getFeatureDefinition,
  isPersistentGuildAutomation,
  isPremiumEntitlementActiveAt,
  tierLabel,
} from './registry.js';

export function evaluateAuthorization({
  def,
  userId,
  guildId = null,
  execCtx = ExecutionContext.SLASH,
  mandatorySecurityOk = true,
  isBotOwner = false,
  entitlement = null,
  featureOverride = null,
  currentUsage = null,
  nowMs = Date.now(),
}) {
  if (!def) {
    return {
      status: 'denied',
      allowed: false,
      feature: 'unknown',
      feature_name: 'Unknown Feature',
      required_plan: EntitlementTier.PREMIUM,
      current_plan: EntitlementTier.FREE,
      denial_kind: DenialKind.FEATURE_UNAVAILABLE,
      reason: 'Unknown feature identifier.',
    };
  }

  const uid = String(userId ?? '0');
  const persistentAutomation = isPersistentGuildAutomation(execCtx);

  // 1. Identity, execution context, and mandatory security check
  if ((uid === '0' || !uid) && !persistentAutomation) {
    return {
      status: 'denied',
      allowed: false,
      feature: def.id,
      feature_name: def.display_name,
      required_plan: def.required_tier,
      current_plan: EntitlementTier.FREE,
      denial_kind: DenialKind.SECURITY_DENIED,
      reason: 'Missing valid requester identity.',
    };
  }
  if (!mandatorySecurityOk) {
    return {
      status: 'denied',
      allowed: false,
      feature: def.id,
      feature_name: def.display_name,
      required_plan: def.required_tier,
      current_plan: EntitlementTier.FREE,
      denial_kind: DenialKind.SECURITY_DENIED,
      reason: 'Mandatory Discord or security permission check failed.',
    };
  }

  // Never advertise/enable Planned features to non-internal callers
  if (
    def.availability === FeatureAvailability.PLANNED &&
    execCtx !== ExecutionContext.INTERNAL_SERVICE
  ) {
    return {
      status: 'denied',
      allowed: false,
      feature: def.id,
      feature_name: def.display_name,
      required_plan: def.required_tier,
      current_plan: EntitlementTier.FREE,
      denial_kind: DenialKind.FEATURE_UNAVAILABLE,
      reason: 'This feature is registered for future release and is not yet available.',
    };
  }

  // 2 & 3. Bot-owner bypass (never bypasses persistent guild-wide automation)
  if (isBotOwner && def.owner_bypass_eligible && !persistentAutomation) {
    return {
      status: 'allowed',
      allowed: true,
      feature: def.id,
      access_level: AccessLevel.BOT_OWNER,
      owner_bypass: true,
      effective_limit: null,
      reason: 'Authorized bot owner bypass.',
    };
  }

  const guildIsPremium = isPremiumEntitlementActiveAt(entitlement, nowMs);
  const currentPlan = guildIsPremium ? EntitlementTier.PREMIUM : EntitlementTier.FREE;

  // Check active per-guild feature override
  if (featureOverride) {
    const ovActive =
      !featureOverride.expires_at ||
      new Date(featureOverride.expires_at).getTime() > nowMs;
    if (ovActive) {
      if (!featureOverride.enabled) {
        return {
          status: 'denied',
          allowed: false,
          feature: def.id,
          feature_name: def.display_name,
          required_plan: def.required_tier,
          current_plan: currentPlan,
          denial_kind: DenialKind.PREMIUM_REQUIRED,
          reason: 'This feature is disabled by a guild feature override.',
        };
      }
      const overrideLimit =
        featureOverride.custom_limit !== null && featureOverride.custom_limit !== undefined
          ? Math.max(0, Number(featureOverride.custom_limit))
          : null;
      if (currentUsage !== null && overrideLimit !== null && currentUsage >= overrideLimit) {
        return {
          status: 'denied',
          allowed: false,
          feature: def.id,
          feature_name: def.display_name,
          required_plan: def.required_tier,
          current_plan: currentPlan,
          denial_kind: DenialKind.QUOTA_EXCEEDED,
          reason: `Usage limit reached (${currentUsage}/${overrideLimit}).`,
        };
      }
      return {
        status: 'allowed',
        allowed: true,
        feature: def.id,
        access_level: guildIsPremium ? AccessLevel.PREMIUM : AccessLevel.FREE,
        owner_bypass: false,
        effective_limit: overrideLimit,
        reason: 'Allowed via active guild feature override.',
      };
    }
  }

  // 4. Free tier features
  if (def.required_tier === EntitlementTier.FREE) {
    const effectiveLimit = guildIsPremium ? def.premium_limit : def.free_limit;
    if (currentUsage !== null && effectiveLimit !== null && currentUsage >= effectiveLimit) {
      return {
        status: 'denied',
        allowed: false,
        feature: def.id,
        feature_name: def.display_name,
        required_plan: EntitlementTier.PREMIUM,
        current_plan: currentPlan,
        denial_kind: DenialKind.QUOTA_EXCEEDED,
        reason: `Free plan limit reached (${currentUsage}/${effectiveLimit}).`,
      };
    }
    return {
      status: 'allowed',
      allowed: true,
      feature: def.id,
      access_level: guildIsPremium ? AccessLevel.PREMIUM : AccessLevel.FREE,
      owner_bypass: false,
      effective_limit: effectiveLimit,
      reason: 'Included in Free plan.',
    };
  }

  // 5. Premium tier requires an actively entitled guild
  if (!guildId) {
    return {
      status: 'denied',
      allowed: false,
      feature: def.id,
      feature_name: def.display_name,
      required_plan: EntitlementTier.PREMIUM,
      current_plan: EntitlementTier.FREE,
      denial_kind: DenialKind.GUILD_ENTITLEMENT_REQUIRED,
      reason: 'This Premium feature requires an actively entitled guild.',
    };
  }

  if (!guildIsPremium) {
    let reason = 'This feature is available with Premium.';
    if (persistentAutomation) {
      reason = 'Persistent guild-wide Premium automation requires an active guild entitlement.';
    } else if (entitlement?.status === EntitlementStatus.EXPIRED) {
      reason = 'Guild Premium entitlement has expired.';
    } else if (entitlement?.status === EntitlementStatus.SUSPENDED) {
      reason = 'Guild Premium entitlement is suspended.';
    } else if (entitlement?.status === EntitlementStatus.REVOKED) {
      reason = 'Guild Premium entitlement has been revoked.';
    }
    return {
      status: 'denied',
      allowed: false,
      feature: def.id,
      feature_name: def.display_name,
      required_plan: EntitlementTier.PREMIUM,
      current_plan: EntitlementTier.FREE,
      denial_kind: persistentAutomation
        ? DenialKind.GUILD_ENTITLEMENT_REQUIRED
        : DenialKind.PREMIUM_REQUIRED,
      reason,
    };
  }

  // 6. Enforce Premium usage quota
  if (currentUsage !== null && def.premium_limit !== null && currentUsage >= def.premium_limit) {
    return {
      status: 'denied',
      allowed: false,
      feature: def.id,
      feature_name: def.display_name,
      required_plan: EntitlementTier.PREMIUM,
      current_plan: EntitlementTier.PREMIUM,
      denial_kind: DenialKind.QUOTA_EXCEEDED,
      reason: `Premium plan limit reached (${currentUsage}/${def.premium_limit}).`,
    };
  }

  // 7. Allowed
  return {
    status: 'allowed',
    allowed: true,
    feature: def.id,
    access_level: AccessLevel.PREMIUM,
    owner_bypass: false,
    effective_limit: def.premium_limit,
    reason: 'Active guild Premium entitlement.',
  };
}

export class EntitlementService {
  constructor(config, db, cache, logger = null) {
    this.config = config;
    this.db = db;
    this.cache = cache;
    this.logger = logger;
  }

  /**
   * Authoritative bot-owner check: trusted env config (`BOT_OWNER_IDS`/`DEVELOPER_USER_IDS`)
   * OR active persisted row in `authorized_bot_owners`. Never treats guild owners as bot owners.
   */
  async isAuthorizedBotOwner(userId) {
    const uid = String(userId ?? '');
    if (!uid || uid === '0') return false;
    if (this.config.isRootBotOwner(uid)) return true;

    const cached = await this.cache.getBotOwnerStatus(uid);
    if (cached !== null) return cached;

    if (!this.db) return false;
    try {
      const isOwner = await this.db.isDbAuthorizedBotOwner(uid);
      await this.cache.setBotOwnerStatus(uid, isOwner);
      return isOwner;
    } catch (err) {
      this.logger?.warn({ userId: uid, err: err.message }, 'DB unavailable checking bot owner; failing closed');
      return false;
    }
  }

  async getGuildEntitlementSafe(guildId) {
    const gid = String(guildId);
    const cached = await this.cache.getEntitlement(gid);
    if (cached) return cached;
    if (!this.db) throw RippleError.database('Database unavailable');
    const ent = (await this.db.getGuildEntitlement(gid)) ?? freeDefaultEntitlement(gid);
    await this.cache.setEntitlement(gid, ent);
    return ent;
  }

  async authorizeFeature(userId, guildId, featureId, execCtx = ExecutionContext.SLASH) {
    return this.authorizeWithContext({
      userId,
      guildId,
      featureId,
      execCtx,
      mandatorySecurityOk: true,
      currentUsage: null,
    });
  }

  async authorizeWithContext({
    userId,
    guildId = null,
    featureId,
    execCtx = ExecutionContext.SLASH,
    mandatorySecurityOk = true,
    currentUsage = null,
  }) {
    const def = getFeatureDefinition(featureId);
    const nowMs = Date.now();
    const isBotOwner = await this.isAuthorizedBotOwner(userId);

    // Fast path for authorized bot owners on interactive requests
    if (
      def &&
      isBotOwner &&
      mandatorySecurityOk &&
      def.owner_bypass_eligible &&
      !isPersistentGuildAutomation(execCtx) &&
      (def.availability === FeatureAvailability.AVAILABLE ||
        execCtx === ExecutionContext.INTERNAL_SERVICE)
    ) {
      return {
        status: 'allowed',
        allowed: true,
        feature: def.id,
        access_level: AccessLevel.BOT_OWNER,
        owner_bypass: true,
        effective_limit: null,
        reason: 'Authorized bot owner bypass.',
      };
    }

    // Fast path for Free available features with no quota lookup
    if (
      def &&
      mandatorySecurityOk &&
      def.required_tier === EntitlementTier.FREE &&
      def.availability === FeatureAvailability.AVAILABLE &&
      currentUsage === null
    ) {
      return evaluateAuthorization({
        def,
        userId,
        guildId,
        execCtx,
        mandatorySecurityOk: true,
        isBotOwner,
        nowMs,
      });
    }

    let entitlement = null;
    let dbFailed = false;
    if (guildId) {
      try {
        entitlement = await this.getGuildEntitlementSafe(guildId);
      } catch (err) {
        dbFailed = true;
        this.logger?.warn({ guildId, err: err.message }, 'Entitlement lookup failed; failing closed for Premium');
      }
    }

    if (dbFailed && def?.required_tier === EntitlementTier.PREMIUM) {
      return {
        status: 'denied',
        allowed: false,
        feature: def.id,
        feature_name: def.display_name,
        required_plan: EntitlementTier.PREMIUM,
        current_plan: EntitlementTier.FREE,
        denial_kind: DenialKind.ENTITLEMENT_UNAVAILABLE,
        reason: 'Unable to verify Premium entitlement right now. Baseline Free features remain available.',
      };
    }

    let featureOverride = null;
    if (guildId && def && this.db) {
      const cachedOv = await this.cache.getFeatureOverride(guildId, def.id);
      if (cachedOv !== undefined) {
        featureOverride = cachedOv;
      } else {
        try {
          featureOverride = await this.db.getActiveFeatureOverride(guildId, def.id);
          await this.cache.setFeatureOverride(guildId, def.id, featureOverride);
        } catch {
          featureOverride = null;
        }
      }
    }

    return evaluateAuthorization({
      def,
      userId,
      guildId,
      execCtx,
      mandatorySecurityOk,
      isBotOwner,
      entitlement,
      featureOverride,
      currentUsage,
      nowMs,
    });
  }

  async effectiveLogRetentionDays(userId, guildId) {
    const dec = await this.authorizeFeature(
      userId,
      guildId,
      FeatureId.EXTENDED_LOG_RETENTION,
      ExecutionContext.API,
    );
    return dec.allowed ? PREMIUM_LOG_RETENTION_DAYS : FREE_LOG_RETENTION_DAYS;
  }

  async invalidateGuild(guildId) {
    await this.cache.invalidateEntitlement(guildId);
  }

  async invalidateOwner(userId) {
    await this.cache.invalidateBotOwner(userId);
  }

  async invalidateOverride(guildId, featureId) {
    await this.cache.invalidateFeatureOverride(guildId, featureId);
  }

  upgradeUrl() {
    return this.config.premium.upgradeUrl;
  }

  supportUrl() {
    return this.config.premium.supportUrl;
  }

  static assertAllowed(decision) {
    if (decision.allowed) return;
    if (
      decision.denial_kind === DenialKind.PREMIUM_REQUIRED ||
      decision.denial_kind === DenialKind.GUILD_ENTITLEMENT_REQUIRED
    ) {
      throw RippleError.premiumRequired({
        featureId: decision.feature,
        featureName: decision.feature_name,
        requiredPlan: tierLabel(decision.required_plan),
        currentPlan: tierLabel(decision.current_plan),
      });
    }
    if (decision.denial_kind === DenialKind.SECURITY_DENIED) {
      throw RippleError.forbidden(decision.reason);
    }
    if (decision.denial_kind === DenialKind.QUOTA_EXCEEDED) {
      throw RippleError.rateLimited(60);
    }
    if (decision.denial_kind === DenialKind.FEATURE_UNAVAILABLE) {
      throw RippleError.notFound(decision.reason);
    }
    throw RippleError.serviceUnavailable(decision.reason);
  }
}
