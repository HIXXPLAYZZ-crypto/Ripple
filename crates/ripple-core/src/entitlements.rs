//! Authoritative centralized feature-gating & entitlement authorization service.
//!
//! Evaluation order for `authorize_feature(user_id, guild_id, feature, ctx)`:
//! 1. Validate identity, execution context, and mandatory security permissions.
//! 2. Check authoritative bot-owner authorization (trusted config + active DB owners).
//! 3. If authorized bot owner (and not persistent guild-wide automation), bypass
//!    premium tier restrictions and commercial usage quotas.
//! 4. Otherwise, check whether the feature is available on Free.
//! 5. If Premium is required, validate the guild entitlement (strictly fail-closed on DB errors).
//! 6. Enforce applicable feature overrides and commercial usage limits.
//! 7. Return a typed `AccessDecision`.

use chrono::{DateTime, Utc};
use ripple_cache::RippleCache;
use ripple_config::AppConfig;
use ripple_database::Database;
use ripple_types::{
    AccessDecision, AccessLevel, DenialKind, EntitlementStatus, EntitlementTier, ExecutionContext,
    FeatureAvailability, FeatureDefinition, FeatureId, GuildPremiumEntitlementDto,
    PremiumFeatureOverrideDto, RippleError, RippleResult, FREE_LOG_RETENTION_DAYS,
    PREMIUM_LOG_RETENTION_DAYS,
};
use std::sync::Arc;
use tracing::warn;

#[derive(Clone, Debug)]
pub struct AuthCheckRequest {
    pub user_id: u64,
    pub guild_id: Option<u64>,
    pub feature: FeatureId,
    pub exec_ctx: ExecutionContext,
    /// Mandatory security/Discord permission gate evaluated *before* any owner bypass.
    pub mandatory_security_ok: bool,
    /// Optional current usage count for quota-limited features.
    pub current_usage: Option<u64>,
}

/// Pure, deterministic 7-step authorization evaluator used both in production
/// and in unit tests covering every edge case.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_authorization(
    def: &'static FeatureDefinition,
    user_id: u64,
    guild_id: Option<u64>,
    exec_ctx: ExecutionContext,
    mandatory_security_ok: bool,
    is_bot_owner: bool,
    entitlement: Option<&GuildPremiumEntitlementDto>,
    feature_override: Option<&PremiumFeatureOverrideDto>,
    current_usage: Option<u64>,
    now: DateTime<Utc>,
) -> AccessDecision {
    // 1. Validate identity, execution context, and mandatory security permissions.
    if user_id == 0 && !exec_ctx.is_persistent_guild_automation() {
        return AccessDecision::Denied {
            feature: def.id,
            feature_name: def.display_name.to_owned(),
            required_plan: def.required_tier,
            current_plan: EntitlementTier::Free,
            denial_kind: DenialKind::SecurityDenied,
            reason: "Missing valid requester identity.".to_owned(),
        };
    }
    if !mandatory_security_ok {
        return AccessDecision::Denied {
            feature: def.id,
            feature_name: def.display_name.to_owned(),
            required_plan: def.required_tier,
            current_plan: EntitlementTier::Free,
            denial_kind: DenialKind::SecurityDenied,
            reason: "Mandatory Discord or security permission check failed.".to_owned(),
        };
    }

    // Never present unimplemented features as operational to non-internal callers.
    if def.availability == FeatureAvailability::Planned
        && exec_ctx != ExecutionContext::InternalService
    {
        return AccessDecision::Denied {
            feature: def.id,
            feature_name: def.display_name.to_owned(),
            required_plan: def.required_tier,
            current_plan: EntitlementTier::Free,
            denial_kind: DenialKind::FeatureUnavailable,
            reason: "This feature is registered for future release and is not yet available."
                .to_owned(),
        };
    }

    // 2 & 3. Bot-owner bypass applies to monetization restrictions & commercial quotas only.
    // Persistent guild-wide automation requires an active guild entitlement (even if created by owner).
    let persistent_automation = exec_ctx.is_persistent_guild_automation();
    if is_bot_owner && def.owner_bypass_eligible && !persistent_automation {
        return AccessDecision::Allowed {
            feature: def.id,
            access_level: AccessLevel::BotOwner,
            owner_bypass: true,
            effective_limit: None,
            reason: "Authorized bot owner bypass.".to_owned(),
        };
    }

    // Resolve guild's active entitlement status at `now`.
    let guild_is_premium = entitlement
        .map(|e| e.is_premium_active_at(now))
        .unwrap_or(false);
    let current_plan = if guild_is_premium {
        EntitlementTier::Premium
    } else {
        EntitlementTier::Free
    };

    // Check explicit per-guild feature override if present and not expired.
    if let Some(ov) = feature_override {
        let ov_active = ov.expires_at.map(|exp| exp > now).unwrap_or(true);
        if ov_active {
            if !ov.enabled {
                return AccessDecision::Denied {
                    feature: def.id,
                    feature_name: def.display_name.to_owned(),
                    required_plan: def.required_tier,
                    current_plan,
                    denial_kind: DenialKind::PremiumRequired,
                    reason: "This feature is disabled by a guild feature override.".to_owned(),
                };
            }
            let override_limit = ov.custom_limit.map(|l| l.max(0) as u64);
            if let (Some(used), Some(limit)) = (current_usage, override_limit) {
                if used >= limit {
                    return AccessDecision::Denied {
                        feature: def.id,
                        feature_name: def.display_name.to_owned(),
                        required_plan: def.required_tier,
                        current_plan,
                        denial_kind: DenialKind::QuotaExceeded,
                        reason: format!("Usage limit reached ({used}/{limit})."),
                    };
                }
            }
            return AccessDecision::Allowed {
                feature: def.id,
                access_level: if guild_is_premium {
                    AccessLevel::Premium
                } else {
                    AccessLevel::Free
                },
                owner_bypass: false,
                effective_limit: override_limit,
                reason: "Allowed via active guild feature override.".to_owned(),
            };
        }
    }

    // 4. Free features are available without a Premium entitlement (subject to Free quota).
    if def.required_tier == EntitlementTier::Free {
        let effective_limit = if guild_is_premium {
            def.premium_limit
        } else {
            def.free_limit
        };
        if let (Some(used), Some(limit)) = (current_usage, effective_limit) {
            if used >= limit {
                return AccessDecision::Denied {
                    feature: def.id,
                    feature_name: def.display_name.to_owned(),
                    required_plan: EntitlementTier::Premium,
                    current_plan,
                    denial_kind: DenialKind::QuotaExceeded,
                    reason: format!("Free plan limit reached ({used}/{limit})."),
                };
            }
        }
        return AccessDecision::Allowed {
            feature: def.id,
            access_level: if guild_is_premium {
                AccessLevel::Premium
            } else {
                AccessLevel::Free
            },
            owner_bypass: false,
            effective_limit,
            reason: "Included in Free plan.".to_owned(),
        };
    }

    // 5. Premium required — validate active guild entitlement.
    if guild_id.is_none() {
        return AccessDecision::Denied {
            feature: def.id,
            feature_name: def.display_name.to_owned(),
            required_plan: EntitlementTier::Premium,
            current_plan: EntitlementTier::Free,
            denial_kind: DenialKind::GuildEntitlementRequired,
            reason: "This Premium feature requires an actively entitled guild.".to_owned(),
        };
    }

    if !guild_is_premium {
        let denial_kind = if persistent_automation {
            DenialKind::GuildEntitlementRequired
        } else {
            DenialKind::PremiumRequired
        };
        let reason = if persistent_automation {
            "Persistent guild-wide Premium automation requires an active guild entitlement."
                .to_owned()
        } else {
            match entitlement.map(|e| e.status) {
                Some(EntitlementStatus::Expired) => "Guild Premium entitlement has expired.",
                Some(EntitlementStatus::Suspended) => "Guild Premium entitlement is suspended.",
                Some(EntitlementStatus::Revoked) => "Guild Premium entitlement has been revoked.",
                _ => "This feature is available with Premium.",
            }
            .to_owned()
        };
        return AccessDecision::Denied {
            feature: def.id,
            feature_name: def.display_name.to_owned(),
            required_plan: EntitlementTier::Premium,
            current_plan: EntitlementTier::Free,
            denial_kind,
            reason,
        };
    }

    // 6. Enforce Premium usage quotas.
    if let (Some(used), Some(limit)) = (current_usage, def.premium_limit) {
        if used >= limit {
            return AccessDecision::Denied {
                feature: def.id,
                feature_name: def.display_name.to_owned(),
                required_plan: EntitlementTier::Premium,
                current_plan: EntitlementTier::Premium,
                denial_kind: DenialKind::QuotaExceeded,
                reason: format!("Premium plan limit reached ({used}/{limit})."),
            };
        }
    }

    // 7. Allowed!
    AccessDecision::Allowed {
        feature: def.id,
        access_level: AccessLevel::Premium,
        owner_bypass: false,
        effective_limit: def.premium_limit,
        reason: "Active guild Premium entitlement.".to_owned(),
    }
}

#[derive(Clone, Debug)]
pub struct EntitlementService {
    config: Arc<AppConfig>,
    db: Database,
    cache: RippleCache,
}

impl EntitlementService {
    pub fn new(config: Arc<AppConfig>, db: Database, cache: RippleCache) -> Self {
        Self { config, db, cache }
    }

    /// Authoritative bot-owner check: trusted env config (`BOT_OWNER_IDS` / `DEVELOPER_USER_IDS`)
    /// OR active persisted row in `authorized_bot_owners`. Never treats guild owners as bot owners.
    /// Fails closed (returns `false`) on database outage for DB-delegated owners.
    pub async fn is_authorized_bot_owner(&self, user_id: u64) -> bool {
        if user_id == 0 {
            return false;
        }
        if self.config.is_root_bot_owner(user_id) {
            return true;
        }
        if let Some(cached) = self.cache.get_bot_owner_status(user_id).await {
            return cached;
        }
        match self.db.is_db_authorized_bot_owner(user_id as i64).await {
            Ok(is_owner) => {
                self.cache.set_bot_owner_status(user_id, is_owner).await;
                is_owner
            }
            Err(e) => {
                warn!(user_id, error = %e, "DB unavailable checking bot owner; failing closed");
                false
            }
        }
    }

    /// Fetches a guild's entitlement through Moka -> Redis -> PostgreSQL.
    /// Returns `None` on DB outage (fails closed for Premium while Free stays operational).
    pub async fn get_guild_entitlement_safe(
        &self,
        guild_id: u64,
    ) -> Result<GuildPremiumEntitlementDto, RippleError> {
        if let Some(cached) = self.cache.get_entitlement(guild_id).await {
            return Ok(cached);
        }
        let ent = self
            .db
            .get_guild_entitlement(guild_id as i64)
            .await?
            .unwrap_or_else(|| GuildPremiumEntitlementDto::free_default(guild_id.to_string()));
        self.cache.set_entitlement(guild_id, &ent).await;
        Ok(ent)
    }

    /// Authorizes a single feature request across slash, prefix, component, modal, API, WS, or worker.
    pub async fn authorize_feature(
        &self,
        user_id: u64,
        guild_id: Option<u64>,
        feature: FeatureId,
        exec_ctx: ExecutionContext,
    ) -> AccessDecision {
        self.authorize_with_context(AuthCheckRequest {
            user_id,
            guild_id,
            feature,
            exec_ctx,
            mandatory_security_ok: true,
            current_usage: None,
        })
        .await
    }

    pub async fn authorize_with_context(&self, req: AuthCheckRequest) -> AccessDecision {
        let def = req.feature.definition();
        let now = Utc::now();

        let is_bot_owner = self.is_authorized_bot_owner(req.user_id).await;

        // Fast path: authorized bot owners bypass DB entitlement lookup for interactive operations.
        if is_bot_owner
            && req.mandatory_security_ok
            && def.owner_bypass_eligible
            && !req.exec_ctx.is_persistent_guild_automation()
            && (def.availability == FeatureAvailability::Available
                || req.exec_ctx == ExecutionContext::InternalService)
        {
            return AccessDecision::Allowed {
                feature: def.id,
                access_level: AccessLevel::BotOwner,
                owner_bypass: true,
                effective_limit: None,
                reason: "Authorized bot owner bypass.".to_owned(),
            };
        }

        // Fast path for Free features with no quota lookup needed.
        if req.mandatory_security_ok
            && def.required_tier == EntitlementTier::Free
            && def.availability == FeatureAvailability::Available
            && req.current_usage.is_none()
        {
            return evaluate_authorization(
                def,
                req.user_id,
                req.guild_id,
                req.exec_ctx,
                true,
                is_bot_owner,
                None,
                None,
                None,
                now,
            );
        }

        let (entitlement, db_failed) = match req.guild_id {
            Some(gid) => match self.get_guild_entitlement_safe(gid).await {
                Ok(e) => (Some(e), false),
                Err(e) => {
                    warn!(guild_id = gid, error = %e, "Entitlement lookup failed; failing closed for Premium");
                    (None, true)
                }
            },
            None => (None, false),
        };

        if db_failed && def.required_tier == EntitlementTier::Premium {
            return AccessDecision::Denied {
                feature: def.id,
                feature_name: def.display_name.to_owned(),
                required_plan: EntitlementTier::Premium,
                current_plan: EntitlementTier::Free,
                denial_kind: DenialKind::EntitlementUnavailable,
                reason: "Unable to verify Premium entitlement right now. Baseline Free features remain available.".to_owned(),
            };
        }

        let feature_override = match req.guild_id {
            Some(gid) => {
                if let Some(cached) = self.cache.get_feature_override(gid, def.id.key()).await {
                    cached
                } else {
                    match self
                        .db
                        .get_active_feature_override(gid as i64, def.id.key())
                        .await
                    {
                        Ok(ov) => {
                            self.cache
                                .set_feature_override(gid, def.id.key(), ov.clone())
                                .await;
                            ov
                        }
                        Err(_) => None,
                    }
                }
            }
            None => None,
        };

        evaluate_authorization(
            def,
            req.user_id,
            req.guild_id,
            req.exec_ctx,
            req.mandatory_security_ok,
            is_bot_owner,
            entitlement.as_ref(),
            feature_override.as_ref(),
            req.current_usage,
            now,
        )
    }

    /// Returns the effective audit-log retention window (`7` Free, `90` Premium / owner).
    pub async fn effective_log_retention_days(&self, user_id: u64, guild_id: u64) -> i64 {
        let decision = self
            .authorize_feature(
                user_id,
                Some(guild_id),
                FeatureId::ExtendedLogRetention,
                ExecutionContext::Api,
            )
            .await;
        if decision.is_allowed() {
            PREMIUM_LOG_RETENTION_DAYS
        } else {
            FREE_LOG_RETENTION_DAYS
        }
    }

    /// Invalidates cached entitlement state immediately after any grant/revoke/extend/suspend/resume.
    pub async fn invalidate_guild(&self, guild_id: u64) {
        self.cache.invalidate_entitlement(guild_id).await;
    }

    /// Invalidates cached bot-owner state immediately after any owner grant/revoke.
    pub async fn invalidate_owner(&self, user_id: u64) {
        self.cache.invalidate_bot_owner(user_id).await;
    }

    /// Invalidates a cached per-guild feature override immediately.
    pub async fn invalidate_override(&self, guild_id: u64, feature_id: &str) {
        self.cache
            .invalidate_feature_override(guild_id, feature_id)
            .await;
    }

    pub fn upgrade_url(&self) -> Option<&str> {
        self.config.premium.upgrade_url.as_deref()
    }

    pub fn support_url(&self) -> Option<&str> {
        self.config.premium.support_url.as_deref()
    }

    /// Helper converting a denied `AccessDecision` into `RippleError`.
    pub fn decision_to_error(decision: AccessDecision) -> RippleResult<()> {
        match decision {
            AccessDecision::Allowed { .. } => Ok(()),
            AccessDecision::Denied {
                feature,
                feature_name,
                required_plan,
                current_plan,
                denial_kind,
                reason,
            } => match denial_kind {
                DenialKind::PremiumRequired | DenialKind::GuildEntitlementRequired => {
                    Err(RippleError::PremiumRequired {
                        feature_id: feature.key().to_owned(),
                        feature_name,
                        required_plan: required_plan.label().to_owned(),
                        current_plan: current_plan.label().to_owned(),
                    })
                }
                DenialKind::SecurityDenied => Err(RippleError::Forbidden(reason)),
                DenialKind::QuotaExceeded => Err(RippleError::RateLimited {
                    retry_after_secs: 60,
                }),
                DenialKind::FeatureUnavailable => Err(RippleError::NotFound(reason)),
                DenialKind::EntitlementUnavailable => Err(RippleError::ServiceUnavailable(reason)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use ripple_config::RedisConfig;
    use ripple_types::{available_features, available_premium_features, FEATURE_REGISTRY};

    fn make_ent(
        guild_id: &str,
        tier: EntitlementTier,
        status: EntitlementStatus,
        expires_at: Option<DateTime<Utc>>,
    ) -> GuildPremiumEntitlementDto {
        let now = Utc::now();
        let mut dto = GuildPremiumEntitlementDto {
            guild_id: guild_id.to_owned(),
            tier,
            status,
            started_at: now - Duration::days(1),
            expires_at,
            source: "test".to_owned(),
            granted_by: "999".to_owned(),
            revision: 1,
            is_actively_entitled: false,
            created_at: now - Duration::days(1),
            updated_at: now - Duration::days(1),
        };
        dto.is_actively_entitled = dto.is_premium_active_at(now);
        dto
    }

    #[test]
    fn free_feature_access_allowed_without_entitlement() {
        let now = Utc::now();
        for f in [
            FeatureId::StandardLogging,
            FeatureId::BasicPingDiagnostics,
            FeatureId::StandardDashboardAccess,
            FeatureId::SevenDayLogRetention,
            FeatureId::CoreMusicPlayback,
        ] {
            let dec = evaluate_authorization(
                f.definition(),
                1001,
                Some(2001),
                ExecutionContext::Slash,
                true,
                false,
                None,
                None,
                None,
                now,
            );
            assert!(dec.is_allowed(), "Free feature {:?} must be allowed", f);
        }
    }

    #[test]
    fn every_available_premium_feature_locked_for_free_and_allowed_for_active_premium() {
        let now = Utc::now();
        let active_prem = make_ent(
            "2001",
            EntitlementTier::Premium,
            EntitlementStatus::Active,
            Some(now + Duration::days(30)),
        );
        let lifetime_prem = make_ent(
            "2002",
            EntitlementTier::Premium,
            EntitlementStatus::Lifetime,
            None,
        );

        let prem_feats = available_premium_features();
        assert!(!prem_feats.is_empty());

        for def in prem_feats {
            // Free guild denied
            let free_dec = evaluate_authorization(
                def,
                1001,
                Some(2001),
                ExecutionContext::Api,
                true,
                false,
                None,
                None,
                None,
                now,
            );
            assert!(
                matches!(
                    free_dec,
                    AccessDecision::Denied {
                        denial_kind: DenialKind::PremiumRequired,
                        current_plan: EntitlementTier::Free,
                        required_plan: EntitlementTier::Premium,
                        ..
                    }
                ),
                "Expected PremiumRequired for {:?}",
                def.id
            );

            // Active Premium guild allowed
            let ok_dec = evaluate_authorization(
                def,
                1001,
                Some(2001),
                ExecutionContext::Api,
                true,
                false,
                Some(&active_prem),
                None,
                None,
                now,
            );
            assert!(ok_dec.is_allowed());

            // Lifetime Premium guild allowed
            let lt_dec = evaluate_authorization(
                def,
                1001,
                Some(2002),
                ExecutionContext::Api,
                true,
                false,
                Some(&lifetime_prem),
                None,
                None,
                now,
            );
            assert!(lt_dec.is_allowed());
        }
    }

    #[test]
    fn expired_suspended_and_revoked_entitlements_denied() {
        let now = Utc::now();
        let cases = [
            make_ent(
                "10",
                EntitlementTier::Premium,
                EntitlementStatus::Active,
                Some(now - Duration::seconds(1)),
            ),
            make_ent(
                "10",
                EntitlementTier::Premium,
                EntitlementStatus::Expired,
                Some(now - Duration::days(2)),
            ),
            make_ent(
                "10",
                EntitlementTier::Premium,
                EntitlementStatus::Suspended,
                Some(now + Duration::days(10)),
            ),
            make_ent(
                "10",
                EntitlementTier::Premium,
                EntitlementStatus::Revoked,
                Some(now + Duration::days(10)),
            ),
        ];

        for ent in cases {
            let dec = evaluate_authorization(
                FeatureId::ExtendedLogRetention.definition(),
                1001,
                Some(10),
                ExecutionContext::Api,
                true,
                false,
                Some(&ent),
                None,
                None,
                now,
            );
            assert!(
                !dec.is_allowed(),
                "Expected denial for status {:?}",
                ent.status
            );
        }
    }

    #[test]
    fn bot_owner_bypasses_tier_and_quota_even_in_free_or_expired_guilds() {
        let now = Utc::now();
        let expired = make_ent(
            "77",
            EntitlementTier::Premium,
            EntitlementStatus::Expired,
            Some(now - Duration::days(5)),
        );

        // In Free guild with no entitlement and usage far over quota
        let dec = evaluate_authorization(
            FeatureId::ExtendedLogRetention.definition(),
            42,
            Some(55),
            ExecutionContext::Slash,
            true,
            true,
            None,
            None,
            Some(999_999),
            now,
        );
        assert!(matches!(
            dec,
            AccessDecision::Allowed {
                access_level: AccessLevel::BotOwner,
                owner_bypass: true,
                effective_limit: None,
                ..
            }
        ));

        // In expired Premium guild
        let dec2 = evaluate_authorization(
            FeatureId::DetailedPerformanceStats.definition(),
            42,
            Some(77),
            ExecutionContext::Api,
            true,
            true,
            Some(&expired),
            None,
            None,
            now,
        );
        assert!(dec2.is_allowed());
    }

    #[test]
    fn owner_bypass_does_not_bypass_mandatory_security_or_guild_automation() {
        let now = Utc::now();
        // Mandatory security failure blocks even a bot owner
        let sec_dec = evaluate_authorization(
            FeatureId::ExtendedLogRetention.definition(),
            42,
            Some(55),
            ExecutionContext::Slash,
            false,
            true,
            None,
            None,
            None,
            now,
        );
        assert!(matches!(
            sec_dec,
            AccessDecision::Denied {
                denial_kind: DenialKind::SecurityDenied,
                ..
            }
        ));

        // Persistent guild-wide automation requires active guild entitlement even for bot owner
        let auto_dec = evaluate_authorization(
            FeatureId::ExtendedLogRetention.definition(),
            42,
            Some(55),
            ExecutionContext::ScheduledTask,
            true,
            true,
            None,
            None,
            None,
            now,
        );
        assert!(matches!(
            auto_dec,
            AccessDecision::Denied {
                denial_kind: DenialKind::GuildEntitlementRequired,
                ..
            }
        ));
    }

    #[test]
    fn guild_owner_is_not_bot_owner_and_cannot_escalate() {
        let now = Utc::now();
        // Discord guild owner passing is_bot_owner = false MUST still be denied Premium
        let dec = evaluate_authorization(
            FeatureId::ExtendedLogRetention.definition(),
            888,
            Some(999),
            ExecutionContext::Component,
            true,
            false,
            None,
            None,
            None,
            now,
        );
        assert!(matches!(
            dec,
            AccessDecision::Denied {
                denial_kind: DenialKind::PremiumRequired,
                ..
            }
        ));
    }

    #[test]
    fn planned_features_are_never_exposed_as_available() {
        let now = Utc::now();
        assert!(available_features()
            .iter()
            .all(|f| f.availability == FeatureAvailability::Available));

        // Even an active Premium guild cannot invoke a Planned feature interactively
        let active = make_ent(
            "1",
            EntitlementTier::Premium,
            EntitlementStatus::Lifetime,
            None,
        );
        let dec = evaluate_authorization(
            FeatureId::CustomBotAvatar.definition(),
            1001,
            Some(1),
            ExecutionContext::Slash,
            true,
            false,
            Some(&active),
            None,
            None,
            now,
        );
        assert!(matches!(
            dec,
            AccessDecision::Denied {
                denial_kind: DenialKind::FeatureUnavailable,
                ..
            }
        ));

        // Registry integrity: every feature has a unique key
        let mut keys = std::collections::HashSet::new();
        for f in FEATURE_REGISTRY {
            assert!(
                keys.insert(f.id.key()),
                "Duplicate feature key: {}",
                f.id.key()
            );
        }
    }

    #[test]
    fn usage_quota_enforcement_and_feature_override() {
        let now = Utc::now();
        let active = make_ent(
            "1",
            EntitlementTier::Premium,
            EntitlementStatus::Active,
            Some(now + Duration::days(10)),
        );
        // Free quota reached (7/7)
        let q_dec = evaluate_authorization(
            FeatureId::SevenDayLogRetention.definition(),
            1001,
            Some(1),
            ExecutionContext::Api,
            true,
            false,
            None,
            None,
            Some(7),
            now,
        );
        assert!(matches!(
            q_dec,
            AccessDecision::Denied {
                denial_kind: DenialKind::QuotaExceeded,
                ..
            }
        ));

        // Explicit guild override disables a feature even with active Premium
        let disabled_ov = PremiumFeatureOverrideDto {
            guild_id: "1".to_owned(),
            feature_id: FeatureId::ExtendedLogRetention.key().to_owned(),
            enabled: false,
            custom_limit: None,
            reason: Some("Admin hold".to_owned()),
            granted_by: "999".to_owned(),
            expires_at: Some(now + Duration::days(1)),
            updated_at: now,
        };
        let ov_dec = evaluate_authorization(
            FeatureId::ExtendedLogRetention.definition(),
            1001,
            Some(1),
            ExecutionContext::Api,
            true,
            false,
            Some(&active),
            Some(&disabled_ov),
            None,
            now,
        );
        assert!(!ov_dec.is_allowed());
    }

    #[tokio::test]
    async fn cache_evicts_expired_entitlement_and_isolates_guilds() {
        let cfg = RedisConfig {
            url: None,
            host: "localhost".into(),
            port: 6379,
            password: None,
            db: 0,
            tls: false,
            key_prefix: "test".into(),
            connect_timeout_ms: 100,
            operation_timeout_ms: 100,
            max_retries: 0,
        };
        let cache = RippleCache::new(&cfg, "inst-ent-test").await;
        let now = Utc::now();

        let active_g1 = make_ent(
            "111",
            EntitlementTier::Premium,
            EntitlementStatus::Active,
            Some(now + Duration::seconds(30)),
        );
        let expired_g2 = make_ent(
            "222",
            EntitlementTier::Premium,
            EntitlementStatus::Active,
            Some(now - Duration::seconds(5)),
        );

        cache.set_entitlement(111, &active_g1).await;
        cache.set_entitlement(222, &expired_g2).await;

        // Cross-guild isolation + expired eviction
        assert!(cache.get_entitlement(111).await.is_some());
        assert!(cache.get_entitlement(222).await.is_none());
        assert!(cache.get_entitlement(333).await.is_none());

        // Immediate invalidation after revoke
        cache.invalidate_entitlement(111).await;
        assert!(cache.get_entitlement(111).await.is_none());

        // Immediate owner invalidation
        cache.set_bot_owner_status(42, true).await;
        assert_eq!(cache.get_bot_owner_status(42).await, Some(true));
        cache.invalidate_bot_owner(42).await;
        assert_eq!(cache.get_bot_owner_status(42).await, None);
    }
}
