//! PostgreSQL repository methods for guild premium entitlements, feature overrides,
//! authorized bot owners, usage counters, premium audit logs, and expiration sweeps.

use chrono::{DateTime, Utc};
use ripple_types::{
    AuthorizedBotOwnerDto, EntitlementStatus, EntitlementTier, GuildPremiumEntitlementDto,
    PremiumAuditLogDto, PremiumFeatureOverrideDto, RippleError, RippleResult,
    FREE_LOG_RETENTION_DAYS, PREMIUM_LOG_RETENTION_DAYS,
};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::Database;

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct GuildPremiumEntitlementRow {
    pub guild_id: i64,
    pub tier: String,
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub source: String,
    pub granted_by: i64,
    pub revision: i64,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl GuildPremiumEntitlementRow {
    pub fn into_dto(self, now: DateTime<Utc>) -> GuildPremiumEntitlementDto {
        let tier = EntitlementTier::from_db(&self.tier);
        let status = EntitlementStatus::from_db(&self.status);
        let mut dto = GuildPremiumEntitlementDto {
            guild_id: self.guild_id.to_string(),
            tier,
            status,
            started_at: self.started_at,
            expires_at: self.expires_at,
            source: self.source,
            granted_by: self.granted_by.to_string(),
            revision: self.revision,
            is_actively_entitled: false,
            created_at: self.created_at,
            updated_at: self.updated_at,
        };
        dto.is_actively_entitled = dto.is_premium_active_at(now);
        dto
    }
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct PremiumFeatureOverrideRow {
    pub guild_id: i64,
    pub feature_id: String,
    pub enabled: bool,
    pub custom_limit: Option<i64>,
    pub reason: Option<String>,
    pub granted_by: i64,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl PremiumFeatureOverrideRow {
    pub fn into_dto(self) -> PremiumFeatureOverrideDto {
        PremiumFeatureOverrideDto {
            guild_id: self.guild_id.to_string(),
            feature_id: self.feature_id,
            enabled: self.enabled,
            custom_limit: self.custom_limit,
            reason: self.reason,
            granted_by: self.granted_by.to_string(),
            expires_at: self.expires_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct AuthorizedBotOwnerRow {
    pub user_id: i64,
    pub role: String,
    pub granted_by: i64,
    pub reason: Option<String>,
    pub active: bool,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl AuthorizedBotOwnerRow {
    pub fn into_dto(self) -> AuthorizedBotOwnerDto {
        AuthorizedBotOwnerDto {
            user_id: self.user_id.to_string(),
            role: self.role,
            granted_by: self.granted_by.to_string(),
            reason: self.reason,
            active: self.active,
            revoked_at: self.revoked_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Clone, Debug, FromRow, Serialize, Deserialize)]
pub struct PremiumAuditLogRow {
    pub id: Uuid,
    pub guild_id: Option<i64>,
    pub actor_id: i64,
    pub action: String,
    pub feature_id: Option<String>,
    pub target_user_id: Option<i64>,
    pub source: String,
    pub reason: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

fn map_err(ctx: &str, err: sqlx::Error) -> RippleError {
    RippleError::Database(format!("{ctx}: {err}"))
}

impl Database {
    // --- Guild Premium Entitlements ---

    pub async fn get_guild_entitlement(
        &self,
        guild_id: i64,
    ) -> RippleResult<Option<GuildPremiumEntitlementDto>> {
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, GuildPremiumEntitlementRow>(
                "SELECT * FROM guild_premium_entitlements WHERE guild_id = $1",
            )
            .bind(guild_id)
            .fetch_optional(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("get_guild_entitlement timed out".to_owned()))?
        .map_err(|e| map_err("get_guild_entitlement", e))?;
        Ok(row.map(|r| r.into_dto(Utc::now())))
    }

    pub async fn grant_guild_entitlement(
        &self,
        guild_id: i64,
        tier: EntitlementTier,
        status: EntitlementStatus,
        expires_at: Option<DateTime<Utc>>,
        source: &str,
        granted_by: i64,
        reason: Option<&str>,
    ) -> RippleResult<GuildPremiumEntitlementDto> {
        self.ensure_guild(guild_id, None, None, None).await?;
        let now = Utc::now();
        let effective_expiry = if status == EntitlementStatus::Lifetime {
            None
        } else {
            expires_at
        };
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, GuildPremiumEntitlementRow>(
                r#"
                INSERT INTO guild_premium_entitlements
                    (guild_id, tier, status, started_at, expires_at, source, granted_by, revision, metadata)
                VALUES ($1, $2, $3, $4, $5, $6, $7, 1, $8)
                ON CONFLICT (guild_id) DO UPDATE SET
                    tier = EXCLUDED.tier,
                    status = EXCLUDED.status,
                    started_at = EXCLUDED.started_at,
                    expires_at = EXCLUDED.expires_at,
                    source = EXCLUDED.source,
                    granted_by = EXCLUDED.granted_by,
                    revision = guild_premium_entitlements.revision + 1,
                    metadata = EXCLUDED.metadata,
                    updated_at = NOW()
                RETURNING *
                "#,
            )
            .bind(guild_id)
            .bind(tier.as_db())
            .bind(status.as_db())
            .bind(now)
            .bind(effective_expiry)
            .bind(source)
            .bind(granted_by)
            .bind(serde_json::json!({ "reason": reason.unwrap_or("") }))
            .fetch_one(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("grant_guild_entitlement timed out".to_owned()))?
        .map_err(|e| map_err("grant_guild_entitlement", e))?;

        self.insert_premium_audit_log(
            Some(guild_id),
            granted_by,
            "grant_entitlement",
            None,
            None,
            source,
            reason,
            serde_json::json!({ "tier": tier.as_db(), "status": status.as_db(), "expires_at": effective_expiry }),
        )
        .await?;

        Ok(row.into_dto(now))
    }

    pub async fn extend_guild_entitlement(
        &self,
        guild_id: i64,
        additional_secs: i64,
        actor_id: i64,
        reason: Option<&str>,
    ) -> RippleResult<GuildPremiumEntitlementDto> {
        if additional_secs <= 0 {
            return Err(RippleError::Validation(
                "additional_secs must be positive".to_owned(),
            ));
        }
        let now = Utc::now();
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, GuildPremiumEntitlementRow>(
                r#"
                UPDATE guild_premium_entitlements
                SET tier = 'premium',
                    status = CASE WHEN status = 'lifetime' THEN 'lifetime' ELSE 'active' END,
                    expires_at = CASE
                        WHEN status = 'lifetime' THEN NULL
                        ELSE GREATEST(COALESCE(expires_at, NOW()), NOW())
                             + make_interval(secs => $2::double precision)
                    END,
                    revision = revision + 1,
                    updated_at = NOW()
                WHERE guild_id = $1
                RETURNING *
                "#,
            )
            .bind(guild_id)
            .bind(additional_secs)
            .fetch_optional(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("extend_guild_entitlement timed out".to_owned()))?
        .map_err(|e| map_err("extend_guild_entitlement", e))?
        .ok_or_else(|| RippleError::NotFound("Guild entitlement not found".to_owned()))?;

        self.insert_premium_audit_log(
            Some(guild_id),
            actor_id,
            "extend_entitlement",
            None,
            None,
            "internal_service",
            reason,
            serde_json::json!({ "additional_secs": additional_secs, "new_expires_at": row.expires_at }),
        )
        .await?;

        Ok(row.into_dto(now))
    }

    pub async fn set_guild_entitlement_status(
        &self,
        guild_id: i64,
        status: EntitlementStatus,
        action: &str,
        actor_id: i64,
        reason: Option<&str>,
    ) -> RippleResult<GuildPremiumEntitlementDto> {
        let now = Utc::now();
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, GuildPremiumEntitlementRow>(
                r#"
                UPDATE guild_premium_entitlements
                SET status = $2,
                    revision = revision + 1,
                    updated_at = NOW()
                WHERE guild_id = $1
                RETURNING *
                "#,
            )
            .bind(guild_id)
            .bind(status.as_db())
            .fetch_optional(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("set_guild_entitlement_status timed out".to_owned()))?
        .map_err(|e| map_err("set_guild_entitlement_status", e))?
        .ok_or_else(|| RippleError::NotFound("Guild entitlement not found".to_owned()))?;

        self.insert_premium_audit_log(
            Some(guild_id),
            actor_id,
            action,
            None,
            None,
            "internal_service",
            reason,
            serde_json::json!({ "status": status.as_db() }),
        )
        .await?;

        Ok(row.into_dto(now))
    }

    /// Transitions overdue active entitlements to `expired` without deleting saved user data.
    /// Returns the list of newly expired guild IDs for cache invalidation and cleanup.
    pub async fn expire_due_entitlements(&self) -> RippleResult<Vec<i64>> {
        let expired_ids: Vec<i64> = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_scalar::<_, i64>(
                r#"
                UPDATE guild_premium_entitlements
                SET status = 'expired',
                    revision = revision + 1,
                    updated_at = NOW()
                WHERE status = 'active'
                  AND expires_at IS NOT NULL
                  AND expires_at <= NOW()
                RETURNING guild_id
                "#,
            )
            .fetch_all(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("expire_due_entitlements timed out".to_owned()))?
        .map_err(|e| map_err("expire_due_entitlements", e))?;

        for gid in &expired_ids {
            let _ = self
                .insert_premium_audit_log(
                    Some(*gid),
                    0,
                    "entitlement_expired",
                    None,
                    None,
                    "worker",
                    Some("Subscription expiration elapsed"),
                    serde_json::json!({}),
                )
                .await;
        }
        Ok(expired_ids)
    }

    // --- Feature Overrides ---

    pub async fn upsert_feature_override(
        &self,
        guild_id: i64,
        feature_id: &str,
        enabled: bool,
        custom_limit: Option<i64>,
        reason: Option<&str>,
        granted_by: i64,
        expires_at: Option<DateTime<Utc>>,
    ) -> RippleResult<PremiumFeatureOverrideDto> {
        self.ensure_guild(guild_id, None, None, None).await?;
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, PremiumFeatureOverrideRow>(
                r#"
                INSERT INTO premium_feature_overrides
                    (guild_id, feature_id, enabled, custom_limit, reason, granted_by, expires_at)
                VALUES ($1, $2, $3, $4, $5, $6, $7)
                ON CONFLICT (guild_id, feature_id) DO UPDATE SET
                    enabled = EXCLUDED.enabled,
                    custom_limit = EXCLUDED.custom_limit,
                    reason = EXCLUDED.reason,
                    granted_by = EXCLUDED.granted_by,
                    expires_at = EXCLUDED.expires_at,
                    updated_at = NOW()
                RETURNING *
                "#,
            )
            .bind(guild_id)
            .bind(feature_id)
            .bind(enabled)
            .bind(custom_limit)
            .bind(reason)
            .bind(granted_by)
            .bind(expires_at)
            .fetch_one(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("upsert_feature_override timed out".to_owned()))?
        .map_err(|e| map_err("upsert_feature_override", e))?;

        self.insert_premium_audit_log(
            Some(guild_id),
            granted_by,
            "sync_feature_override",
            Some(feature_id),
            None,
            "internal_service",
            reason,
            serde_json::json!({ "enabled": enabled, "custom_limit": custom_limit }),
        )
        .await?;

        Ok(row.into_dto())
    }

    pub async fn get_active_feature_override(
        &self,
        guild_id: i64,
        feature_id: &str,
    ) -> RippleResult<Option<PremiumFeatureOverrideDto>> {
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, PremiumFeatureOverrideRow>(
                r#"
                SELECT * FROM premium_feature_overrides
                WHERE guild_id = $1 AND feature_id = $2
                  AND (expires_at IS NULL OR expires_at > NOW())
                "#,
            )
            .bind(guild_id)
            .bind(feature_id)
            .fetch_optional(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("get_active_feature_override timed out".to_owned()))?
        .map_err(|e| map_err("get_active_feature_override", e))?;
        Ok(row.map(PremiumFeatureOverrideRow::into_dto))
    }

    // --- Authorized Bot Owners ---

    pub async fn is_db_authorized_bot_owner(&self, user_id: i64) -> RippleResult<bool> {
        let found = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_scalar::<_, i32>(
                "SELECT 1 FROM authorized_bot_owners WHERE user_id = $1 AND active = TRUE LIMIT 1",
            )
            .bind(user_id)
            .fetch_optional(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("is_db_authorized_bot_owner timed out".to_owned()))?
        .map_err(|e| map_err("is_db_authorized_bot_owner", e))?;
        Ok(found.is_some())
    }

    pub async fn upsert_authorized_bot_owner(
        &self,
        user_id: i64,
        role: &str,
        granted_by: i64,
        reason: Option<&str>,
    ) -> RippleResult<AuthorizedBotOwnerDto> {
        let safe_role = if role == "root" { "root" } else { "delegated" };
        let row = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, AuthorizedBotOwnerRow>(
                r#"
                INSERT INTO authorized_bot_owners (user_id, role, granted_by, reason, active, revoked_at)
                VALUES ($1, $2, $3, $4, TRUE, NULL)
                ON CONFLICT (user_id) DO UPDATE SET
                    role = EXCLUDED.role,
                    granted_by = EXCLUDED.granted_by,
                    reason = EXCLUDED.reason,
                    active = TRUE,
                    revoked_at = NULL,
                    updated_at = NOW()
                RETURNING *
                "#,
            )
            .bind(user_id)
            .bind(safe_role)
            .bind(granted_by)
            .bind(reason)
            .fetch_one(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("upsert_authorized_bot_owner timed out".to_owned()))?
        .map_err(|e| map_err("upsert_authorized_bot_owner", e))?;

        self.insert_premium_audit_log(
            None,
            granted_by,
            "grant_bot_owner",
            None,
            Some(user_id),
            "internal_service",
            reason,
            serde_json::json!({ "role": safe_role }),
        )
        .await?;

        Ok(row.into_dto())
    }

    pub async fn revoke_authorized_bot_owner(
        &self,
        user_id: i64,
        actor_id: i64,
        reason: Option<&str>,
    ) -> RippleResult<bool> {
        let affected = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query(
                r#"
                UPDATE authorized_bot_owners
                SET active = FALSE, revoked_at = NOW(), updated_at = NOW()
                WHERE user_id = $1 AND active = TRUE
                "#,
            )
            .bind(user_id)
            .execute(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("revoke_authorized_bot_owner timed out".to_owned()))?
        .map_err(|e| map_err("revoke_authorized_bot_owner", e))?
        .rows_affected();

        if affected > 0 {
            self.insert_premium_audit_log(
                None,
                actor_id,
                "revoke_bot_owner",
                None,
                Some(user_id),
                "internal_service",
                reason,
                serde_json::json!({}),
            )
            .await?;
        }
        Ok(affected > 0)
    }

    // --- Usage Counters ---

    pub async fn get_usage_count(
        &self,
        guild_id: i64,
        feature_id: &str,
        window_key: &str,
    ) -> RippleResult<u64> {
        let val = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_scalar::<_, i64>(
                "SELECT used_count FROM premium_usage_counters WHERE guild_id = $1 AND feature_id = $2 AND window_key = $3",
            )
            .bind(guild_id)
            .bind(feature_id)
            .bind(window_key)
            .fetch_optional(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("get_usage_count timed out".to_owned()))?
        .map_err(|e| map_err("get_usage_count", e))?;
        Ok(val.unwrap_or(0).max(0) as u64)
    }

    pub async fn increment_usage_count(
        &self,
        guild_id: i64,
        feature_id: &str,
        window_key: &str,
        delta: i64,
    ) -> RippleResult<u64> {
        self.ensure_guild(guild_id, None, None, None).await?;
        let next = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_scalar::<_, i64>(
                r#"
                INSERT INTO premium_usage_counters (guild_id, feature_id, window_key, used_count)
                VALUES ($1, $2, $3, GREATEST($4, 0))
                ON CONFLICT (guild_id, feature_id, window_key) DO UPDATE SET
                    used_count = GREATEST(premium_usage_counters.used_count + $4, 0),
                    updated_at = NOW()
                RETURNING used_count
                "#,
            )
            .bind(guild_id)
            .bind(feature_id)
            .bind(window_key)
            .bind(delta)
            .fetch_one(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("increment_usage_count timed out".to_owned()))?
        .map_err(|e| map_err("increment_usage_count", e))?;
        Ok(next.max(0) as u64)
    }

    // --- Premium Audit Logs ---

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_premium_audit_log(
        &self,
        guild_id: Option<i64>,
        actor_id: i64,
        action: &str,
        feature_id: Option<&str>,
        target_user_id: Option<i64>,
        source: &str,
        reason: Option<&str>,
        metadata: serde_json::Value,
    ) -> RippleResult<()> {
        tokio::time::timeout(
            self.query_timeout(),
            sqlx::query(
                r#"
                INSERT INTO premium_audit_logs
                    (guild_id, actor_id, action, feature_id, target_user_id, source, reason, metadata)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                "#,
            )
            .bind(guild_id)
            .bind(actor_id)
            .bind(action)
            .bind(feature_id)
            .bind(target_user_id)
            .bind(source)
            .bind(reason)
            .bind(metadata)
            .execute(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("insert_premium_audit_log timed out".to_owned()))?
        .map_err(|e| map_err("insert_premium_audit_log", e))?;
        Ok(())
    }

    pub async fn list_premium_audit_logs(
        &self,
        guild_id: Option<i64>,
        limit: i64,
    ) -> RippleResult<Vec<PremiumAuditLogDto>> {
        let rows = match guild_id {
            Some(gid) => {
                tokio::time::timeout(
                    self.query_timeout(),
                    sqlx::query_as::<_, PremiumAuditLogRow>(
                        "SELECT * FROM premium_audit_logs WHERE guild_id = $1 ORDER BY created_at DESC LIMIT $2",
                    )
                    .bind(gid)
                    .bind(limit.clamp(1, 100))
                    .fetch_all(self.pool()),
                )
                .await
            }
            None => {
                tokio::time::timeout(
                    self.query_timeout(),
                    sqlx::query_as::<_, PremiumAuditLogRow>(
                        "SELECT * FROM premium_audit_logs ORDER BY created_at DESC LIMIT $1",
                    )
                    .bind(limit.clamp(1, 100))
                    .fetch_all(self.pool()),
                )
                .await
            }
        }
        .map_err(|_| RippleError::Timeout("list_premium_audit_logs timed out".to_owned()))?
        .map_err(|e| map_err("list_premium_audit_logs", e))?;

        Ok(rows
            .into_iter()
            .map(|r| PremiumAuditLogDto {
                id: r.id.to_string(),
                guild_id: r.guild_id.map(|g| g.to_string()),
                actor_id: r.actor_id.to_string(),
                action: r.action,
                feature_id: r.feature_id,
                target_user_id: r.target_user_id.map(|u| u.to_string()),
                source: r.source,
                reason: r.reason,
                metadata: r.metadata,
                created_at: r.created_at,
            })
            .collect())
    }

    // --- Tier-Aware Audit Log Retention Cleanup ---

    /// Deletes audit logs older than 7 days for Free guilds and older than 90 days
    /// for actively entitled Premium guilds.
    pub async fn run_tier_aware_audit_retention(&self) -> RippleResult<(u64, u64)> {
        let free_deleted = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query(
                r#"
                DELETE FROM audit_logs al
                WHERE al.created_at < NOW() - make_interval(days => $1::int)
                  AND NOT EXISTS (
                      SELECT 1 FROM guild_premium_entitlements gpe
                      WHERE gpe.guild_id = al.guild_id
                        AND gpe.tier = 'premium'
                        AND (
                            gpe.status = 'lifetime'
                            OR (gpe.status = 'active' AND (gpe.expires_at IS NULL OR gpe.expires_at > NOW()))
                        )
                  )
                "#,
            )
            .bind(FREE_LOG_RETENTION_DAYS as i32)
            .execute(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("cleanup_free_audit_logs timed out".to_owned()))?
        .map_err(|e| map_err("cleanup_free_audit_logs", e))?
        .rows_affected();

        let premium_deleted = tokio::time::timeout(
            self.query_timeout(),
            sqlx::query(
                "DELETE FROM audit_logs WHERE created_at < NOW() - make_interval(days => $1::int)",
            )
            .bind(PREMIUM_LOG_RETENTION_DAYS as i32)
            .execute(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("cleanup_premium_audit_logs timed out".to_owned()))?
        .map_err(|e| map_err("cleanup_premium_audit_logs", e))?
        .rows_affected();

        Ok((free_deleted, premium_deleted))
    }

    /// Fetch audit logs restricted by a retention window in days (`7` for Free, `90` for Premium).
    pub async fn list_audit_logs_within_days(
        &self,
        guild_id: i64,
        retention_days: i64,
        limit: i64,
        offset: i64,
    ) -> RippleResult<Vec<crate::models::AuditLogRow>> {
        tokio::time::timeout(
            self.query_timeout(),
            sqlx::query_as::<_, crate::models::AuditLogRow>(
                r#"
                SELECT * FROM audit_logs
                WHERE guild_id = $1
                  AND created_at >= NOW() - make_interval(days => $2::int)
                ORDER BY created_at DESC
                LIMIT $3 OFFSET $4
                "#,
            )
            .bind(guild_id)
            .bind(retention_days.clamp(1, PREMIUM_LOG_RETENTION_DAYS) as i32)
            .bind(limit.clamp(1, 100))
            .bind(offset.max(0))
            .fetch_all(self.pool()),
        )
        .await
        .map_err(|_| RippleError::Timeout("list_audit_logs_within_days timed out".to_owned()))?
        .map_err(|e| map_err("list_audit_logs_within_days", e))
    }
}
