-- ============================================================================
-- Ripple Persistent Interactive Music Dashboard Lifecycle Metadata
-- ============================================================================

ALTER TABLE control_panels
    ADD COLUMN IF NOT EXISTS revision BIGINT NOT NULL DEFAULT 1,
    ADD COLUMN IF NOT EXISTS player_session_id TEXT,
    ADD COLUMN IF NOT EXISTS enabled BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN IF NOT EXISTS auto_reposition BOOLEAN NOT NULL DEFAULT TRUE;

CREATE INDEX IF NOT EXISTS idx_control_panels_enabled
    ON control_panels(guild_id)
    WHERE enabled = TRUE;
