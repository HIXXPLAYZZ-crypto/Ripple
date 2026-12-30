-- ============================================================================
-- Ripple Centralized Premium Feature-Gating & Entitlement Schema
-- UTC TIMESTAMPTZ throughout; prepared for future external management service.
-- ============================================================================

-- 1. GuildPremiumEntitlement
CREATE TABLE IF NOT EXISTS guild_premium_entitlements (
    guild_id BIGINT PRIMARY KEY REFERENCES guilds(id) ON DELETE CASCADE,
    tier TEXT NOT NULL DEFAULT 'free' CHECK (tier IN ('free', 'premium')),
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'expired', 'suspended', 'revoked', 'lifetime')),
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ,
    source TEXT NOT NULL DEFAULT 'default',
    granted_by BIGINT NOT NULL DEFAULT 0,
    revision BIGINT NOT NULL DEFAULT 1 CHECK (revision >= 1),
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_lifetime_no_expiry CHECK (status <> 'lifetime' OR expires_at IS NULL)
);

CREATE INDEX IF NOT EXISTS idx_guild_entitlements_active_expiry
    ON guild_premium_entitlements(status, expires_at)
    WHERE tier = 'premium' AND status = 'active';

CREATE TRIGGER trg_guild_premium_entitlements_updated_at
    BEFORE UPDATE ON guild_premium_entitlements
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 2. PremiumFeatureOverride
CREATE TABLE IF NOT EXISTS premium_feature_overrides (
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    feature_id TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    custom_limit BIGINT CHECK (custom_limit IS NULL OR custom_limit >= 0),
    reason TEXT,
    granted_by BIGINT NOT NULL DEFAULT 0,
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (guild_id, feature_id)
);

CREATE INDEX IF NOT EXISTS idx_feature_overrides_expiry
    ON premium_feature_overrides(expires_at)
    WHERE expires_at IS NOT NULL;

CREATE TRIGGER trg_premium_feature_overrides_updated_at
    BEFORE UPDATE ON premium_feature_overrides
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 3. AuthorizedBotOwner (distinct from Discord guild owners)
CREATE TABLE IF NOT EXISTS authorized_bot_owners (
    user_id BIGINT PRIMARY KEY,
    role TEXT NOT NULL DEFAULT 'delegated' CHECK (role IN ('root', 'delegated')),
    granted_by BIGINT NOT NULL DEFAULT 0,
    reason TEXT,
    active BOOLEAN NOT NULL DEFAULT TRUE,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_authorized_bot_owners_active
    ON authorized_bot_owners(user_id)
    WHERE active = TRUE;

CREATE TRIGGER trg_authorized_bot_owners_updated_at
    BEFORE UPDATE ON authorized_bot_owners
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 4. PremiumUsageCounter
CREATE TABLE IF NOT EXISTS premium_usage_counters (
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    feature_id TEXT NOT NULL,
    window_key TEXT NOT NULL DEFAULT 'lifetime',
    used_count BIGINT NOT NULL DEFAULT 0 CHECK (used_count >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (guild_id, feature_id, window_key)
);

CREATE TRIGGER trg_premium_usage_counters_updated_at
    BEFORE UPDATE ON premium_usage_counters
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 5. PremiumAuditLog
CREATE TABLE IF NOT EXISTS premium_audit_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    guild_id BIGINT REFERENCES guilds(id) ON DELETE SET NULL,
    actor_id BIGINT NOT NULL,
    action TEXT NOT NULL,
    feature_id TEXT,
    target_user_id BIGINT,
    source TEXT NOT NULL DEFAULT 'internal_service',
    reason TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_premium_audit_guild_created
    ON premium_audit_logs(guild_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_premium_audit_created
    ON premium_audit_logs(created_at DESC);
