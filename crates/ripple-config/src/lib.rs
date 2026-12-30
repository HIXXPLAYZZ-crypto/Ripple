//! Strongly typed, validated environment configuration for Ripple.
//! Redacts all sensitive credentials in `Debug` output and supports URL-encoded
//! passwords, IPv6-compatible addresses, multiple Lavalink nodes, and graceful
//! disabling of optional integrations.

use ripple_types::{RippleError, RippleResult, SecretString};
use std::collections::HashSet;
use std::env;
use std::net::IpAddr;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Environment {
    Development,
    Staging,
    Production,
}

impl Environment {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "prod" | "production" => Self::Production,
            "stage" | "staging" => Self::Staging,
            _ => Self::Development,
        }
    }

    pub fn is_production(self) -> bool {
        matches!(self, Self::Production)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Staging => "staging",
            Self::Production => "production",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiscordConfig {
    pub token: SecretString,
    pub client_id: u64,
    pub client_secret: Option<SecretString>,
    pub public_key: Option<String>,
    pub default_prefix: String,
    pub test_guild_id: Option<u64>,
    pub developer_user_ids: HashSet<u64>,
    pub shard_count: u32,
}

#[derive(Clone, Debug)]
pub struct DatabaseConfig {
    pub url: SecretString,
    pub max_connections: u32,
    pub min_connections: u32,
    pub connect_timeout_secs: u64,
    pub query_timeout_secs: u64,
}

#[derive(Clone, Debug)]
pub struct RedisConfig {
    pub url: Option<SecretString>,
    pub host: String,
    pub port: u16,
    pub password: Option<SecretString>,
    pub db: i64,
    pub tls: bool,
    pub key_prefix: String,
    pub connect_timeout_ms: u64,
    pub operation_timeout_ms: u64,
    pub max_retries: u32,
}

impl RedisConfig {
    pub fn effective_url(&self) -> Option<String> {
        if let Some(u) = &self.url {
            if !u.is_empty() {
                return Some(u.expose_secret().to_owned());
            }
        }
        None
    }

    pub fn is_enabled(&self) -> bool {
        self.effective_url().is_some()
    }
}

#[derive(Clone, Debug)]
pub struct LavalinkNodeConfig {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub password: SecretString,
    pub secure: bool,
    pub region: String,
    pub max_players: u32,
}

impl LavalinkNodeConfig {
    /// Returns an IPv6-safe host:port string.
    pub fn socket_addr_str(&self) -> String {
        if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    pub fn rest_base_url(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        format!("{scheme}://{}", self.socket_addr_str())
    }

    pub fn ws_url(&self) -> String {
        let scheme = if self.secure { "wss" } else { "ws" };
        format!("{scheme}://{}/v4/websocket", self.socket_addr_str())
    }
}

#[derive(Clone, Debug)]
pub struct SpotifyConfig {
    pub client_id: String,
    pub client_secret: SecretString,
}

#[derive(Clone, Debug)]
pub struct LyricsConfig {
    pub api_url: String,
    pub api_key: Option<SecretString>,
}

#[derive(Clone, Debug)]
pub struct ApiConfig {
    pub host: String,
    pub port: u16,
    pub public_url: String,
    pub cors_origins: Vec<String>,
    pub max_body_bytes: usize,
    pub rate_limit_per_min: u32,
    pub metrics_auth_token: Option<SecretString>,
}

#[derive(Clone, Debug)]
pub struct AuthConfig {
    pub jwt_secret: SecretString,
    pub jwt_expiration_secs: u64,
    pub refresh_token_expiration_secs: u64,
    pub session_secret: SecretString,
    pub oauth_redirect_uri: String,
    pub dashboard_url: String,
    pub cookie_secure: bool,
    pub cookie_domain: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PremiumConfig {
    pub bot_owner_ids: HashSet<u64>,
    pub upgrade_url: Option<String>,
    pub support_url: Option<String>,
    pub admin_token: Option<SecretString>,
}

/// Only explicitly designated public team identities are displayed in bot stats embeds.
#[derive(Clone, Debug, Default)]
pub struct PublicTeamConfig {
    pub root_owner_id: Option<u64>,
    pub public_owner_ids: Vec<u64>,
    pub developer_ids: Vec<u64>,
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub environment: Environment,
    pub rust_log: String,
    pub metrics_port: u16,
    pub discord: DiscordConfig,
    pub database: DatabaseConfig,
    pub redis: RedisConfig,
    pub lavalink_nodes: Vec<LavalinkNodeConfig>,
    pub spotify: Option<SpotifyConfig>,
    pub lyrics: Option<LyricsConfig>,
    pub api: ApiConfig,
    pub auth: AuthConfig,
    pub premium: PremiumConfig,
    pub public_team: PublicTeamConfig,
}

/// Service-specific validation mode so API or Bot can fail cleanly on missing required keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadMode {
    Bot,
    Api,
    Worker,
    Migrate,
}

impl AppConfig {
    /// Load `.env` (if present) and parse strongly typed configuration for the given mode.
    pub fn load(mode: LoadMode) -> RippleResult<Self> {
        let _ = dotenvy::dotenv();
        Self::from_lookup(|k| env::var(k).ok(), mode)
    }

    /// Deterministic loader used in both production and unit tests.
    pub fn from_lookup<F>(get: F, mode: LoadMode) -> RippleResult<Self>
    where
        F: Fn(&str) -> Option<String>,
    {
        let environment = Environment::parse(&get_or(&get, "ENVIRONMENT", "development"));
        let rust_log = get_or(&get, "RUST_LOG", "info,ripple=debug,serenity=warn");
        let metrics_port = parse_u16(&get, "METRICS_PORT", 9090)?;

        // Discord
        let token = get_non_empty(&get, "DISCORD_TOKEN");
        let token = match (token, mode) {
            (Some(t), _) => SecretString::new(t),
            (None, LoadMode::Bot) => {
                return Err(RippleError::Config(
                    "DISCORD_TOKEN is required for the bot service".to_owned(),
                ))
            }
            (None, _) => SecretString::new(""),
        };

        let client_id = match get_non_empty(&get, "DISCORD_CLIENT_ID") {
            Some(v) => v.parse::<u64>().map_err(|_| {
                RippleError::Config("DISCORD_CLIENT_ID must be a valid u64 snowflake".to_owned())
            })?,
            None if matches!(mode, LoadMode::Bot | LoadMode::Api) => {
                return Err(RippleError::Config(
                    "DISCORD_CLIENT_ID is required".to_owned(),
                ))
            }
            None => 0,
        };

        let client_secret = get_non_empty(&get, "DISCORD_CLIENT_SECRET").map(SecretString::new);
        if matches!(mode, LoadMode::Api) && client_secret.is_none() && environment.is_production() {
            return Err(RippleError::Config(
                "DISCORD_CLIENT_SECRET is required in production API mode".to_owned(),
            ));
        }

        let public_key = get_non_empty(&get, "DISCORD_PUBLIC_KEY");
        let default_prefix = get_or(&get, "DISCORD_DEFAULT_PREFIX", "!");
        let test_guild_id = match get_non_empty(&get, "DISCORD_TEST_GUILD_ID") {
            Some(v) => Some(v.parse::<u64>().map_err(|_| {
                RippleError::Config(
                    "DISCORD_TEST_GUILD_ID must be a valid u64 snowflake".to_owned(),
                )
            })?),
            None => None,
        };

        let developer_user_ids = parse_u64_list(&get_or(&get, "DEVELOPER_USER_IDS", ""));
        let shard_count = parse_u32(&get, "DISCORD_SHARD_COUNT", 0)?;

        // Database
        let database_url = match get_non_empty(&get, "DATABASE_URL") {
            Some(u) => {
                validate_postgres_url(&u)?;
                SecretString::new(u)
            }
            None => {
                return Err(RippleError::Config("DATABASE_URL is required".to_owned()));
            }
        };
        let max_connections = parse_u32(&get, "DATABASE_MAX_CONNECTIONS", 20)?.clamp(1, 200);
        let min_connections = parse_u32(&get, "DATABASE_MIN_CONNECTIONS", 2)?.min(max_connections);
        let connect_timeout_secs =
            parse_u64(&get, "DATABASE_CONNECT_TIMEOUT_SECS", 10)?.clamp(1, 120);
        let query_timeout_secs = parse_u64(&get, "DATABASE_QUERY_TIMEOUT_SECS", 15)?.clamp(1, 120);

        // Redis (optional for degraded operation)
        let redis_host = get_or(&get, "REDIS_HOST", "localhost");
        let redis_port = parse_u16(&get, "REDIS_PORT", 6379)?;
        let redis_password = get_non_empty(&get, "REDIS_PASSWORD").map(SecretString::new);
        let redis_db = get_or(&get, "REDIS_DB", "0").parse::<i64>().unwrap_or(0);
        let redis_tls = parse_bool(&get, "REDIS_TLS", false);
        let redis_url = match get_non_empty(&get, "REDIS_URL") {
            Some(u) => {
                validate_redis_url(&u)?;
                Some(SecretString::new(u))
            }
            None => None,
        };
        let redis_key_prefix = get_or(&get, "REDIS_KEY_PREFIX", "ripple");
        let redis_connect_timeout_ms = parse_u64(&get, "REDIS_CONNECT_TIMEOUT_MS", 2000)?;
        let redis_operation_timeout_ms = parse_u64(&get, "REDIS_OPERATION_TIMEOUT_MS", 1500)?;
        let redis_max_retries = parse_u32(&get, "REDIS_MAX_RETRIES", 3)?.min(10);

        // Multiple Lavalink nodes
        let lavalink_nodes = parse_lavalink_nodes(&get)?;
        if matches!(mode, LoadMode::Bot) && lavalink_nodes.is_empty() {
            return Err(RippleError::Config(
                "At least one LAVALINK_NODE_1_* configuration is required for the bot".to_owned(),
            ));
        }

        // Optional Spotify metadata integration
        let spotify = match (
            get_non_empty(&get, "SPOTIFY_CLIENT_ID"),
            get_non_empty(&get, "SPOTIFY_CLIENT_SECRET"),
        ) {
            (Some(cid), Some(csec)) => Some(SpotifyConfig {
                client_id: cid,
                client_secret: SecretString::new(csec),
            }),
            _ => None,
        };

        // Optional authorized lyrics provider
        let lyrics = get_non_empty(&get, "LYRICS_API_URL").map(|api_url| LyricsConfig {
            api_url,
            api_key: get_non_empty(&get, "LYRICS_API_KEY").map(SecretString::new),
        });

        // API
        let api_host = get_or(&get, "API_HOST", "0.0.0.0");
        validate_bind_host(&api_host)?;
        let api_port = parse_u16(&get, "API_PORT", 4000)?;
        let api_public_url = get_or(&get, "API_PUBLIC_URL", "http://localhost:4000");
        let cors_origins: Vec<String> = get_or(&get, "API_CORS_ORIGINS", "http://localhost:3000")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let max_body_bytes = parse_u64(&get, "API_MAX_BODY_BYTES", 1_048_576)? as usize;
        let rate_limit_per_min = parse_u32(&get, "API_RATE_LIMIT_PER_MIN", 120)?;
        let metrics_auth_token = get_non_empty(&get, "METRICS_AUTH_TOKEN").map(SecretString::new);

        // Auth
        let jwt_secret = get_non_empty(&get, "JWT_SECRET").unwrap_or_else(|| {
            if environment.is_production() && matches!(mode, LoadMode::Api) {
                String::new()
            } else {
                "dev-only-ripple-jwt-secret-change-me-in-production-32bytes".to_owned()
            }
        });
        if matches!(mode, LoadMode::Api) && jwt_secret.len() < 32 {
            return Err(RippleError::Config(
                "JWT_SECRET must be at least 32 characters long".to_owned(),
            ));
        }
        let session_secret = get_non_empty(&get, "SESSION_SECRET").unwrap_or_else(|| {
            if environment.is_production() && matches!(mode, LoadMode::Api) {
                String::new()
            } else {
                "dev-only-ripple-session-secret-change-me-in-prod-32bytes".to_owned()
            }
        });
        if matches!(mode, LoadMode::Api) && session_secret.len() < 32 {
            return Err(RippleError::Config(
                "SESSION_SECRET must be at least 32 characters long".to_owned(),
            ));
        }

        let jwt_expiration_secs = parse_u64(&get, "JWT_EXPIRATION", 900)?.clamp(60, 86_400);
        let refresh_token_expiration_secs =
            parse_u64(&get, "REFRESH_TOKEN_EXPIRATION", 604_800)?.clamp(3600, 2_592_000);
        let oauth_redirect_uri = get_or(
            &get,
            "OAUTH_REDIRECT_URI",
            "http://localhost:4000/api/v1/auth/callback",
        );
        let dashboard_url = get_or(&get, "DASHBOARD_URL", "http://localhost:3000");
        let cookie_secure = parse_bool(&get, "COOKIE_SECURE", environment.is_production());
        let cookie_domain = get_non_empty(&get, "COOKIE_DOMAIN");

        let mut bot_owner_ids = parse_u64_list(&get_or(&get, "BOT_OWNER_IDS", ""));
        bot_owner_ids.extend(&developer_user_ids);
        let premium = PremiumConfig {
            bot_owner_ids,
            upgrade_url: get_non_empty(&get, "PREMIUM_UPGRADE_URL"),
            support_url: get_non_empty(&get, "PREMIUM_SUPPORT_URL"),
            admin_token: get_non_empty(&get, "PREMIUM_ADMIN_TOKEN").map(SecretString::new),
        };

        let public_root_owner =
            get_non_empty(&get, "PUBLIC_ROOT_OWNER_ID").and_then(|s| s.parse::<u64>().ok());
        let mut public_owners: Vec<u64> = parse_u64_list(&get_or(&get, "PUBLIC_BOT_OWNER_IDS", ""))
            .into_iter()
            .collect();
        public_owners.sort_unstable();
        let mut public_devs: Vec<u64> = parse_u64_list(&get_or(&get, "PUBLIC_DEVELOPER_IDS", ""))
            .into_iter()
            .collect();
        public_devs.sort_unstable();
        let public_team = PublicTeamConfig {
            root_owner_id: public_root_owner,
            public_owner_ids: public_owners,
            developer_ids: public_devs,
        };

        Ok(Self {
            environment,
            rust_log,
            metrics_port,
            discord: DiscordConfig {
                token,
                client_id,
                client_secret,
                public_key,
                default_prefix,
                test_guild_id,
                developer_user_ids,
                shard_count,
            },
            database: DatabaseConfig {
                url: database_url,
                max_connections,
                min_connections,
                connect_timeout_secs,
                query_timeout_secs,
            },
            redis: RedisConfig {
                url: redis_url,
                host: redis_host,
                port: redis_port,
                password: redis_password,
                db: redis_db,
                tls: redis_tls,
                key_prefix: redis_key_prefix,
                connect_timeout_ms: redis_connect_timeout_ms,
                operation_timeout_ms: redis_operation_timeout_ms,
                max_retries: redis_max_retries,
            },
            lavalink_nodes,
            spotify,
            lyrics,
            api: ApiConfig {
                host: api_host,
                port: api_port,
                public_url: api_public_url,
                cors_origins,
                max_body_bytes,
                rate_limit_per_min,
                metrics_auth_token,
            },
            auth: AuthConfig {
                jwt_secret: SecretString::new(jwt_secret),
                jwt_expiration_secs,
                refresh_token_expiration_secs,
                session_secret: SecretString::new(session_secret),
                oauth_redirect_uri,
                dashboard_url,
                cookie_secure,
                cookie_domain,
            },
            premium,
            public_team,
        })
    }

    pub fn is_developer(&self, user_id: u64) -> bool {
        self.discord.developer_user_ids.contains(&user_id)
    }

    pub fn is_root_bot_owner(&self, user_id: u64) -> bool {
        self.premium.bot_owner_ids.contains(&user_id)
    }
}

fn get_non_empty<F: Fn(&str) -> Option<String>>(get: &F, key: &str) -> Option<String> {
    get(key)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn get_or<F: Fn(&str) -> Option<String>>(get: &F, key: &str, default: &str) -> String {
    get_non_empty(get, key).unwrap_or_else(|| default.to_owned())
}

fn parse_bool<F: Fn(&str) -> Option<String>>(get: &F, key: &str, default: bool) -> bool {
    match get_non_empty(get, key) {
        Some(v) => matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"),
        None => default,
    }
}

fn parse_u16<F: Fn(&str) -> Option<String>>(get: &F, key: &str, default: u16) -> RippleResult<u16> {
    match get_non_empty(get, key) {
        Some(v) => v
            .parse::<u16>()
            .map_err(|_| RippleError::Config(format!("{key} must be a valid port (0-65535)"))),
        None => Ok(default),
    }
}

fn parse_u32<F: Fn(&str) -> Option<String>>(get: &F, key: &str, default: u32) -> RippleResult<u32> {
    match get_non_empty(get, key) {
        Some(v) => v
            .parse::<u32>()
            .map_err(|_| RippleError::Config(format!("{key} must be a valid unsigned integer"))),
        None => Ok(default),
    }
}

fn parse_u64<F: Fn(&str) -> Option<String>>(get: &F, key: &str, default: u64) -> RippleResult<u64> {
    match get_non_empty(get, key) {
        Some(v) => v
            .parse::<u64>()
            .map_err(|_| RippleError::Config(format!("{key} must be a valid unsigned integer"))),
        None => Ok(default),
    }
}

fn parse_u64_list(raw: &str) -> HashSet<u64> {
    raw.split(',')
        .map(str::trim)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect()
}

fn validate_postgres_url(raw: &str) -> RippleResult<()> {
    let parsed = Url::parse(raw)
        .map_err(|e| RippleError::Config(format!("Invalid DATABASE_URL format: {e}")))?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return Err(RippleError::Config(
            "DATABASE_URL must use postgres:// or postgresql:// scheme".to_owned(),
        ));
    }
    if parsed.host_str().is_none() {
        return Err(RippleError::Config(
            "DATABASE_URL must include a host".to_owned(),
        ));
    }
    Ok(())
}

fn validate_redis_url(raw: &str) -> RippleResult<()> {
    let parsed = Url::parse(raw)
        .map_err(|e| RippleError::Config(format!("Invalid REDIS_URL format: {e}")))?;
    if !matches!(parsed.scheme(), "redis" | "rediss") {
        return Err(RippleError::Config(
            "REDIS_URL must use redis:// or rediss:// scheme".to_owned(),
        ));
    }
    Ok(())
}

fn validate_bind_host(host: &str) -> RippleResult<()> {
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(());
    }
    let clean = host.trim_start_matches('[').trim_end_matches(']');
    if clean.parse::<IpAddr>().is_ok() {
        return Ok(());
    }
    Err(RippleError::Config(format!(
        "API_HOST must be an IP address (IPv4/IPv6) or localhost, got '{host}'"
    )))
}

fn parse_lavalink_nodes<F: Fn(&str) -> Option<String>>(
    get: &F,
) -> RippleResult<Vec<LavalinkNodeConfig>> {
    let mut nodes = Vec::new();
    for idx in 1..=32 {
        let host_key = format!("LAVALINK_NODE_{idx}_HOST");
        let Some(host) = get_non_empty(get, &host_key) else {
            continue;
        };
        let name = get_or(
            get,
            &format!("LAVALINK_NODE_{idx}_NAME"),
            &format!("node-{idx}"),
        );
        let port = parse_u16(get, &format!("LAVALINK_NODE_{idx}_PORT"), 2333)?;
        let password =
            get_non_empty(get, &format!("LAVALINK_NODE_{idx}_PASSWORD")).ok_or_else(|| {
                RippleError::Config(format!("LAVALINK_NODE_{idx}_PASSWORD is required"))
            })?;
        let secure = parse_bool(get, &format!("LAVALINK_NODE_{idx}_SECURE"), false);
        let region = get_or(get, &format!("LAVALINK_NODE_{idx}_REGION"), "default");
        let max_players = parse_u32(get, &format!("LAVALINK_NODE_{idx}_MAX_PLAYERS"), 500)?;

        nodes.push(LavalinkNodeConfig {
            name,
            host: host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned(),
            port,
            password: SecretString::new(password),
            secure,
            region,
            max_players,
        });
    }

    // Legacy single-node fallback if LAVALINK_NODE_HOST is provided
    if nodes.is_empty() {
        if let Some(host) = get_non_empty(get, "LAVALINK_NODE_HOST") {
            let password = get_non_empty(get, "LAVALINK_NODE_PASSWORD").ok_or_else(|| {
                RippleError::Config("LAVALINK_NODE_PASSWORD is required".to_owned())
            })?;
            nodes.push(LavalinkNodeConfig {
                name: get_or(get, "LAVALINK_NODE_NAME", "primary"),
                host: host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_owned(),
                port: parse_u16(get, "LAVALINK_NODE_PORT", 2333)?,
                password: SecretString::new(password),
                secure: parse_bool(get, "LAVALINK_NODE_SECURE", false),
                region: get_or(get, "LAVALINK_NODE_REGION", "default"),
                max_players: parse_u32(get, "LAVALINK_NODE_MAX_PLAYERS", 500)?,
            });
        }
    }

    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn base_env() -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("DISCORD_TOKEN".into(), "super-secret-bot-token".into());
        m.insert("DISCORD_CLIENT_ID".into(), "1234567890".into());
        m.insert(
            "DATABASE_URL".into(),
            "postgres://user:p%40ssword@[::1]:5432/ripple".into(),
        );
        m.insert("LAVALINK_NODE_1_HOST".into(), "::1".into());
        m.insert("LAVALINK_NODE_1_PORT".into(), "2333".into());
        m.insert("LAVALINK_NODE_1_PASSWORD".into(), "secret-ll-pass".into());
        m.insert("JWT_SECRET".into(), "a".repeat(40));
        m.insert("SESSION_SECRET".into(), "b".repeat(40));
        m
    }

    #[test]
    fn loads_ipv6_and_url_encoded_credentials_and_redacts_debug() {
        let env = base_env();
        let cfg = AppConfig::from_lookup(|k| env.get(k).cloned(), LoadMode::Bot).unwrap();
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("super-secret-bot-token"));
        assert!(!dbg.contains("secret-ll-pass"));
        assert!(!dbg.contains("p%40ssword"));
        assert!(dbg.contains("[REDACTED]"));
        assert_eq!(
            cfg.lavalink_nodes[0].ws_url(),
            "ws://[::1]:2333/v4/websocket"
        );
    }

    #[test]
    fn fails_when_database_url_missing() {
        let mut env = base_env();
        env.remove("DATABASE_URL");
        assert!(AppConfig::from_lookup(|k| env.get(k).cloned(), LoadMode::Bot).is_err());
    }

    #[test]
    fn optional_spotify_gracefully_disabled() {
        let env = base_env();
        let cfg = AppConfig::from_lookup(|k| env.get(k).cloned(), LoadMode::Bot).unwrap();
        assert!(cfg.spotify.is_none());
    }
}
