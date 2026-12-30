-- ============================================================================
-- Ripple Distributed Discord Music Ecosystem — Initial PostgreSQL Schema
-- Covers all 17 domain entities with FKs, indexes, constraints, and cascades.
-- ============================================================================

CREATE EXTENSION IF NOT EXISTS "pgcrypto";

-- Auto-update trigger for updated_at columns
CREATE OR REPLACE FUNCTION set_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- 1. User
CREATE TABLE IF NOT EXISTS users (
    id BIGINT PRIMARY KEY,
    username TEXT NOT NULL,
    global_name TEXT,
    avatar TEXT,
    no_prefix_authorized BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TRIGGER trg_users_updated_at
    BEFORE UPDATE ON users
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 2. UserPreference
CREATE TABLE IF NOT EXISTS user_preferences (
    user_id BIGINT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    default_volume SMALLINT NOT NULL DEFAULT 80 CHECK (default_volume BETWEEN 0 AND 150),
    dm_notifications BOOLEAN NOT NULL DEFAULT FALSE,
    compact_embeds BOOLEAN NOT NULL DEFAULT FALSE,
    locale TEXT NOT NULL DEFAULT 'en',
    theme TEXT NOT NULL DEFAULT 'ripple-dark',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TRIGGER trg_user_preferences_updated_at
    BEFORE UPDATE ON user_preferences
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 3. Guild
CREATE TABLE IF NOT EXISTS guilds (
    id BIGINT PRIMARY KEY,
    name TEXT NOT NULL DEFAULT 'Unknown Server',
    icon TEXT,
    owner_id BIGINT,
    member_count INTEGER,
    bot_present BOOLEAN NOT NULL DEFAULT TRUE,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_guilds_bot_present ON guilds(bot_present);

CREATE TRIGGER trg_guilds_updated_at
    BEFORE UPDATE ON guilds
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 4. GuildConfig
CREATE TABLE IF NOT EXISTS guild_configs (
    guild_id BIGINT PRIMARY KEY REFERENCES guilds(id) ON DELETE CASCADE,
    -- NULL = use DISCORD_DEFAULT_PREFIX; '' = intentionally empty (no-prefix mode)
    prefix TEXT CHECK (prefix IS NULL OR char_length(prefix) <= 5),
    no_prefix_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    default_volume SMALLINT NOT NULL DEFAULT 80 CHECK (default_volume BETWEEN 0 AND 150),
    autoplay_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    stay_247 BOOLEAN NOT NULL DEFAULT FALSE,
    dj_mode BOOLEAN NOT NULL DEFAULT FALSE,
    vote_skip_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    vote_skip_ratio REAL NOT NULL DEFAULT 0.5 CHECK (vote_skip_ratio > 0.0 AND vote_skip_ratio <= 1.0),
    music_channel_id BIGINT,
    allowed_channel_ids BIGINT[] NOT NULL DEFAULT '{}',
    max_queue_size INTEGER NOT NULL DEFAULT 500 CHECK (max_queue_size BETWEEN 10 AND 5000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TRIGGER trg_guild_configs_updated_at
    BEFORE UPDATE ON guild_configs
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 5. ControlPanel
CREATE TABLE IF NOT EXISTS control_panels (
    guild_id BIGINT PRIMARY KEY REFERENCES guilds(id) ON DELETE CASCADE,
    channel_id BIGINT NOT NULL,
    message_id BIGINT NOT NULL,
    panel_version TEXT NOT NULL DEFAULT 'v1',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TRIGGER trg_control_panels_updated_at
    BEFORE UPDATE ON control_panels
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 6. DJRole
CREATE TABLE IF NOT EXISTS dj_roles (
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    role_id BIGINT NOT NULL,
    added_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (guild_id, role_id)
);

-- 7. GuildPermission
CREATE TABLE IF NOT EXISTS guild_permissions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    target_type TEXT NOT NULL CHECK (target_type IN ('role', 'user', 'channel')),
    target_id BIGINT NOT NULL,
    command_name TEXT NOT NULL,
    effect TEXT NOT NULL CHECK (effect IN ('allow', 'deny')),
    created_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (guild_id, target_type, target_id, command_name)
);

CREATE INDEX IF NOT EXISTS idx_guild_permissions_lookup
    ON guild_permissions(guild_id, command_name);

-- 8. Playlist
CREATE TABLE IF NOT EXISTS playlists (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    description TEXT CHECK (description IS NULL OR char_length(description) <= 500),
    is_public BOOLEAN NOT NULL DEFAULT FALSE,
    share_code TEXT UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (owner_id, name)
);

CREATE INDEX IF NOT EXISTS idx_playlists_owner ON playlists(owner_id);
CREATE INDEX IF NOT EXISTS idx_playlists_share_code ON playlists(share_code) WHERE share_code IS NOT NULL;

CREATE TRIGGER trg_playlists_updated_at
    BEFORE UPDATE ON playlists
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 9. PlaylistTrack
CREATE TABLE IF NOT EXISTS playlist_tracks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    playlist_id UUID NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    track_identifier TEXT NOT NULL,
    encoded TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    length_ms BIGINT NOT NULL DEFAULT 0 CHECK (length_ms >= 0),
    uri TEXT,
    artwork_url TEXT,
    source TEXT NOT NULL,
    added_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
    added_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_playlist_tracks_order
    ON playlist_tracks(playlist_id, position);

-- 10. FavoriteTrack
CREATE TABLE IF NOT EXISTS favorite_tracks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    track_identifier TEXT NOT NULL,
    encoded TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    length_ms BIGINT NOT NULL DEFAULT 0 CHECK (length_ms >= 0),
    uri TEXT,
    artwork_url TEXT,
    source TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (user_id, track_identifier, source)
);

CREATE INDEX IF NOT EXISTS idx_favorite_tracks_user
    ON favorite_tracks(user_id, created_at DESC);

-- 11. ListeningHistory
CREATE TABLE IF NOT EXISTS listening_history (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    guild_id BIGINT NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
    track_identifier TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    length_ms BIGINT NOT NULL DEFAULT 0 CHECK (length_ms >= 0),
    uri TEXT,
    artwork_url TEXT,
    source TEXT NOT NULL,
    played_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_history_user_played
    ON listening_history(user_id, played_at DESC);
CREATE INDEX IF NOT EXISTS idx_history_guild_played
    ON listening_history(guild_id, played_at DESC);
CREATE INDEX IF NOT EXISTS idx_history_played_at
    ON listening_history(played_at);

-- 12. QueuePersistence
CREATE TABLE IF NOT EXISTS queue_persistence (
    guild_id BIGINT PRIMARY KEY REFERENCES guilds(id) ON DELETE CASCADE,
    voice_channel_id BIGINT,
    text_channel_id BIGINT,
    current_track JSONB,
    queue_tracks JSONB NOT NULL DEFAULT '[]'::jsonb,
    position_ms BIGINT NOT NULL DEFAULT 0 CHECK (position_ms >= 0),
    volume SMALLINT NOT NULL DEFAULT 80 CHECK (volume BETWEEN 0 AND 150),
    loop_mode TEXT NOT NULL DEFAULT 'off' CHECK (loop_mode IN ('off', 'track', 'queue')),
    autoplay BOOLEAN NOT NULL DEFAULT FALSE,
    stay_247 BOOLEAN NOT NULL DEFAULT FALSE,
    paused BOOLEAN NOT NULL DEFAULT FALSE,
    filters JSONB NOT NULL DEFAULT '{}'::jsonb,
    revision BIGINT NOT NULL DEFAULT 0,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TRIGGER trg_queue_persistence_updated_at
    BEFORE UPDATE ON queue_persistence
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 13. LavalinkNode
CREATE TABLE IF NOT EXISTS lavalink_nodes (
    name TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    port INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    secure BOOLEAN NOT NULL DEFAULT FALSE,
    region TEXT NOT NULL DEFAULT 'default',
    max_players INTEGER NOT NULL DEFAULT 500,
    healthy BOOLEAN NOT NULL DEFAULT FALSE,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    active_players INTEGER NOT NULL DEFAULT 0,
    cpu_load DOUBLE PRECISION NOT NULL DEFAULT 0.0,
    last_seen_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TRIGGER trg_lavalink_nodes_updated_at
    BEFORE UPDATE ON lavalink_nodes
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- 14. AuditLog
CREATE TABLE IF NOT EXISTS audit_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    guild_id BIGINT REFERENCES guilds(id) ON DELETE SET NULL,
    actor_id BIGINT NOT NULL,
    action TEXT NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('slash', 'prefix', 'component', 'api', 'system', 'worker')),
    target TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    request_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_audit_logs_guild_created
    ON audit_logs(guild_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_audit_logs_actor_created
    ON audit_logs(actor_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_audit_logs_created_at
    ON audit_logs(created_at);

-- 15. Blacklist
CREATE TABLE IF NOT EXISTS blacklists (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    target_type TEXT NOT NULL CHECK (target_type IN ('user', 'guild')),
    target_id BIGINT NOT NULL,
    reason TEXT NOT NULL DEFAULT 'No reason provided',
    created_by BIGINT NOT NULL,
    expires_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (target_type, target_id)
);

CREATE INDEX IF NOT EXISTS idx_blacklists_lookup
    ON blacklists(target_type, target_id);

-- 16. UserSession
CREATE TABLE IF NOT EXISTS user_sessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    refresh_token_hash TEXT NOT NULL UNIQUE,
    discord_access_token_enc TEXT,
    discord_refresh_token_enc TEXT,
    user_agent TEXT,
    ip_address TEXT,
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_user_sessions_user
    ON user_sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_user_sessions_expires
    ON user_sessions(expires_at);

-- 17. GuildOwnership (distributed lease & fencing token)
CREATE TABLE IF NOT EXISTS guild_ownership (
    guild_id BIGINT PRIMARY KEY REFERENCES guilds(id) ON DELETE CASCADE,
    owner_instance_id TEXT NOT NULL,
    fencing_token BIGINT NOT NULL DEFAULT 1,
    lease_expires_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_guild_ownership_expires
    ON guild_ownership(lease_expires_at);

-- System runtime flags (e.g. maintenance mode)
CREATE TABLE IF NOT EXISTS system_state (
    key TEXT PRIMARY KEY,
    value JSONB NOT NULL,
    updated_by BIGINT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
