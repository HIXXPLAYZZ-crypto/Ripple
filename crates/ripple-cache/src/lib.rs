//! Tiered caching (Moka bounded local + optional Redis distributed) with:
//! - Guild config caching (60s TTL) + immediate write-through + invalidation
//! - Cooldowns, session state, player snapshots, panel message IDs, idempotency keys
//! - Distributed guild ownership leases with fencing tokens
//! - Circuit breaker, capped retries, exponential backoff, timeouts, and recovery probes
//! - Graceful degradation to safe local memory mode when Redis is unavailable

use moka::future::Cache;
use parking_lot::Mutex;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use ripple_config::RedisConfig;
use ripple_telemetry::METRICS;
use ripple_types::{
    GuildConfigDto, GuildPremiumEntitlementDto, PlayerSnapshot, PremiumFeatureOverrideDto,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

pub const GUILD_CONFIG_TTL_SECS: u64 = 60;
pub const CACHE_INVALIDATION_CHANNEL: &str = "ripple:cache:invalidate";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PanelRef {
    pub channel_id: u64,
    pub message_id: u64,
    #[serde(default = "default_panel_revision")]
    pub revision: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub auto_reposition: bool,
}

fn default_panel_revision() -> u64 {
    1
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CacheInvalidationMessage {
    pub key_type: String,
    pub id: String,
    pub origin_instance: String,
}

#[derive(Debug)]
struct CircuitBreaker {
    failures: u32,
    threshold: u32,
    opened_at: Option<Instant>,
    cooldown: Duration,
}

impl CircuitBreaker {
    fn new(threshold: u32, cooldown: Duration) -> Self {
        Self {
            failures: 0,
            threshold,
            opened_at: None,
            cooldown,
        }
    }

    fn is_open(&self) -> bool {
        if let Some(at) = self.opened_at {
            if at.elapsed() < self.cooldown {
                return true;
            }
        }
        false
    }

    fn record_success(&mut self) {
        self.failures = 0;
        self.opened_at = None;
    }

    fn record_failure(&mut self) {
        self.failures = self.failures.saturating_add(1);
        if self.failures >= self.threshold {
            self.opened_at = Some(Instant::now());
        }
    }
}

#[derive(Clone)]
pub struct RippleCache {
    instance_id: String,
    prefix: String,
    op_timeout: Duration,
    max_retries: u32,
    redis_url: Option<String>,
    redis: Arc<tokio::sync::RwLock<Option<ConnectionManager>>>,
    redis_healthy: Arc<AtomicBool>,
    breaker: Arc<Mutex<CircuitBreaker>>,
    fencing_seq: Arc<AtomicU64>,
    // Bounded Moka local caches
    guild_configs: Cache<u64, GuildConfigDto>,
    player_snapshots: Cache<u64, PlayerSnapshot>,
    panel_refs: Cache<u64, PanelRef>,
    cooldowns: Cache<String, i64>,
    idempotency: Cache<String, bool>,
    sessions: Cache<String, String>,
    local_ownership: Cache<u64, (String, u64)>,
    entitlements: Cache<u64, GuildPremiumEntitlementDto>,
    bot_owners: Cache<u64, bool>,
    feature_overrides: Cache<String, Option<PremiumFeatureOverrideDto>>,
}

impl std::fmt::Debug for RippleCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RippleCache")
            .field("instance_id", &self.instance_id)
            .field("redis_healthy", &self.is_redis_healthy())
            .finish()
    }
}

impl RippleCache {
    pub async fn new(cfg: &RedisConfig, instance_id: impl Into<String>) -> Self {
        let instance_id = instance_id.into();
        let redis_url = cfg.effective_url();

        let cache = Self {
            instance_id,
            prefix: cfg.key_prefix.clone(),
            op_timeout: Duration::from_millis(cfg.operation_timeout_ms.max(200)),
            max_retries: cfg.max_retries.min(5),
            redis_url: redis_url.clone(),
            redis: Arc::new(tokio::sync::RwLock::new(None)),
            redis_healthy: Arc::new(AtomicBool::new(false)),
            breaker: Arc::new(Mutex::new(CircuitBreaker::new(3, Duration::from_secs(15)))),
            fencing_seq: Arc::new(AtomicU64::new(1)),
            guild_configs: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_secs(GUILD_CONFIG_TTL_SECS))
                .build(),
            player_snapshots: Cache::builder()
                .max_capacity(5_000)
                .time_to_live(Duration::from_secs(120))
                .build(),
            panel_refs: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_secs(3600))
                .build(),
            cooldowns: Cache::builder()
                .max_capacity(50_000)
                .time_to_live(Duration::from_secs(300))
                .build(),
            idempotency: Cache::builder()
                .max_capacity(50_000)
                .time_to_live(Duration::from_secs(600))
                .build(),
            sessions: Cache::builder()
                .max_capacity(20_000)
                .time_to_live(Duration::from_secs(900))
                .build(),
            local_ownership: Cache::builder()
                .max_capacity(10_000)
                .time_to_live(Duration::from_secs(45))
                .build(),
            entitlements: Cache::builder()
                .max_capacity(20_000)
                .time_to_live(Duration::from_secs(60))
                .build(),
            bot_owners: Cache::builder()
                .max_capacity(5_000)
                .time_to_live(Duration::from_secs(60))
                .build(),
            feature_overrides: Cache::builder()
                .max_capacity(20_000)
                .time_to_live(Duration::from_secs(60))
                .build(),
        };

        if redis_url.is_some() {
            let _ = cache.try_connect_redis().await;
        } else {
            warn!("REDIS_URL not configured; running in local-only degraded cache mode");
            METRICS.redis_available.set(0.0);
        }

        cache
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn is_redis_healthy(&self) -> bool {
        self.redis_healthy.load(Ordering::Relaxed)
    }

    pub async fn try_connect_redis(&self) -> bool {
        let Some(url) = &self.redis_url else {
            return false;
        };
        let Ok(client) = redis::Client::open(url.as_str()) else {
            warn!("Invalid Redis client URL; continuing in degraded local mode");
            METRICS.redis_available.set(0.0);
            return false;
        };

        let mut attempt = 0u32;
        while attempt <= self.max_retries {
            attempt += 1;
            match tokio::time::timeout(self.op_timeout, ConnectionManager::new(client.clone()))
                .await
            {
                Ok(Ok(conn)) => {
                    *self.redis.write().await = Some(conn);
                    self.redis_healthy.store(true, Ordering::Relaxed);
                    self.breaker.lock().record_success();
                    METRICS.redis_available.set(1.0);
                    info!("Connected to Redis distributed cache");
                    return true;
                }
                Ok(Err(e)) => {
                    warn!(attempt, error = %e, "Redis connection failed");
                }
                Err(_) => {
                    warn!(attempt, "Redis connection timed out");
                }
            }
            if attempt <= self.max_retries {
                let backoff = Duration::from_millis(150u64.saturating_mul(1 << attempt).min(2000));
                tokio::time::sleep(backoff).await;
            }
        }

        self.redis_healthy.store(false, Ordering::Relaxed);
        METRICS.redis_available.set(0.0);
        warn!("Redis unavailable; degraded to bounded Moka local cache");
        false
    }

    /// Background probe to reconnect Redis automatically once the circuit breaker cools down.
    pub async fn probe_recovery(&self) {
        if self.redis_url.is_none() || self.is_redis_healthy() {
            return;
        }
        if self.breaker.lock().is_open() {
            return;
        }
        let _ = self.try_connect_redis().await;
    }

    async fn get_conn(&self) -> Option<ConnectionManager> {
        if self.breaker.lock().is_open() {
            return None;
        }
        self.redis.read().await.clone()
    }

    fn record_redis_ok(&self) {
        self.breaker.lock().record_success();
        self.redis_healthy.store(true, Ordering::Relaxed);
        METRICS.redis_available.set(1.0);
    }

    fn record_redis_err(&self, context: &str) {
        self.breaker.lock().record_failure();
        if self.breaker.lock().is_open() {
            self.redis_healthy.store(false, Ordering::Relaxed);
            METRICS.redis_available.set(0.0);
            warn!(
                context,
                "Redis circuit breaker opened; operating in degraded mode"
            );
        } else {
            debug!(context, "Redis operation failed");
        }
    }

    fn key(&self, namespace: &str, id: impl std::fmt::Display) -> String {
        format!("{}:{namespace}:{id}", self.prefix)
    }

    // --- Guild Config (60s TTL + write-through + distributed invalidation) ---

    pub async fn get_guild_config(&self, guild_id: u64) -> Option<GuildConfigDto> {
        if let Some(cfg) = self.guild_configs.get(&guild_id).await {
            METRICS.cache_hits_total.with_label_values(&["local"]).inc();
            return Some(cfg);
        }
        METRICS
            .cache_misses_total
            .with_label_values(&["local"])
            .inc();

        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("guild_cfg", guild_id);
            match tokio::time::timeout(self.op_timeout, conn.get::<_, Option<String>>(&k)).await {
                Ok(Ok(Some(raw))) => {
                    self.record_redis_ok();
                    if let Ok(cfg) = serde_json::from_str::<GuildConfigDto>(&raw) {
                        self.guild_configs.insert(guild_id, cfg.clone()).await;
                        METRICS.cache_hits_total.with_label_values(&["redis"]).inc();
                        return Some(cfg);
                    }
                }
                Ok(Ok(None)) => {
                    self.record_redis_ok();
                    METRICS
                        .cache_misses_total
                        .with_label_values(&["redis"])
                        .inc();
                }
                _ => self.record_redis_err("get_guild_config"),
            }
        }
        None
    }

    pub async fn set_guild_config(&self, guild_id: u64, cfg: &GuildConfigDto) {
        self.guild_configs.insert(guild_id, cfg.clone()).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("guild_cfg", guild_id);
            if let Ok(raw) = serde_json::to_string(cfg) {
                match tokio::time::timeout(
                    self.op_timeout,
                    conn.set_ex::<_, _, ()>(&k, raw, GUILD_CONFIG_TTL_SECS),
                )
                .await
                {
                    Ok(Ok(())) => self.record_redis_ok(),
                    _ => self.record_redis_err("set_guild_config"),
                }
            }
        }
    }

    pub async fn invalidate_guild_config(&self, guild_id: u64) {
        self.guild_configs.invalidate(&guild_id).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("guild_cfg", guild_id);
            let _ = tokio::time::timeout(self.op_timeout, conn.del::<_, ()>(&k)).await;
            let msg = CacheInvalidationMessage {
                key_type: "guild_cfg".to_owned(),
                id: guild_id.to_string(),
                origin_instance: self.instance_id.clone(),
            };
            if let Ok(raw) = serde_json::to_string(&msg) {
                let _ = tokio::time::timeout(
                    self.op_timeout,
                    conn.publish::<_, _, ()>(CACHE_INVALIDATION_CHANNEL, raw),
                )
                .await;
            }
        }
    }

    pub async fn apply_remote_invalidation(&self, msg: &CacheInvalidationMessage) {
        if msg.origin_instance == self.instance_id {
            return;
        }
        match msg.key_type.as_str() {
            "guild_cfg" => {
                if let Ok(gid) = msg.id.parse::<u64>() {
                    self.guild_configs.invalidate(&gid).await;
                }
            }
            "panel" => {
                if let Ok(gid) = msg.id.parse::<u64>() {
                    self.panel_refs.invalidate(&gid).await;
                }
            }
            "entitlement" => {
                if let Ok(gid) = msg.id.parse::<u64>() {
                    self.entitlements.invalidate(&gid).await;
                }
            }
            "bot_owner" => {
                if let Ok(uid) = msg.id.parse::<u64>() {
                    self.bot_owners.invalidate(&uid).await;
                }
            }
            "feature_override" => {
                self.feature_overrides.invalidate(&msg.id).await;
            }
            _ => {}
        }
    }

    // --- Premium Entitlements, Bot Owners & Feature Overrides ---

    /// Reads cached guild entitlement. Entries whose `expires_at` has passed are immediately
    /// rejected and evicted so stale cache entries never grant expired Premium access.
    pub async fn get_entitlement(&self, guild_id: u64) -> Option<GuildPremiumEntitlementDto> {
        let now = chrono::Utc::now();
        if let Some(ent) = self.entitlements.get(&guild_id).await {
            if let Some(exp) = ent.expires_at {
                if exp <= now {
                    self.entitlements.invalidate(&guild_id).await;
                    return None;
                }
            }
            METRICS.cache_hits_total.with_label_values(&["local"]).inc();
            return Some(ent);
        }

        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("ent", guild_id);
            match tokio::time::timeout(self.op_timeout, conn.get::<_, Option<String>>(&k)).await {
                Ok(Ok(Some(raw))) => {
                    self.record_redis_ok();
                    if let Ok(ent) = serde_json::from_str::<GuildPremiumEntitlementDto>(&raw) {
                        if let Some(exp) = ent.expires_at {
                            if exp <= now {
                                let _ = conn.del::<_, ()>(&k).await;
                                return None;
                            }
                        }
                        self.entitlements.insert(guild_id, ent.clone()).await;
                        METRICS.cache_hits_total.with_label_values(&["redis"]).inc();
                        return Some(ent);
                    }
                }
                Ok(Ok(None)) => self.record_redis_ok(),
                _ => self.record_redis_err("get_entitlement"),
            }
        }
        None
    }

    /// Writes guild entitlement to Moka and Redis with TTL bounded by `expires_at`.
    pub async fn set_entitlement(&self, guild_id: u64, ent: &GuildPremiumEntitlementDto) {
        let ttl_secs = match ent.expires_at {
            Some(exp) => {
                let rem = (exp - chrono::Utc::now()).num_seconds();
                if rem <= 0 {
                    self.invalidate_entitlement(guild_id).await;
                    return;
                }
                (rem as u64).min(60)
            }
            None => 60,
        };
        self.entitlements.insert(guild_id, ent.clone()).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("ent", guild_id);
            if let Ok(raw) = serde_json::to_string(ent) {
                match tokio::time::timeout(
                    self.op_timeout,
                    conn.set_ex::<_, _, ()>(&k, raw, ttl_secs.max(1)),
                )
                .await
                {
                    Ok(Ok(())) => self.record_redis_ok(),
                    _ => self.record_redis_err("set_entitlement"),
                }
            }
        }
    }

    pub async fn invalidate_entitlement(&self, guild_id: u64) {
        self.entitlements.invalidate(&guild_id).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("ent", guild_id);
            let _ = tokio::time::timeout(self.op_timeout, conn.del::<_, ()>(&k)).await;
            self.publish_invalidation(&mut conn, "entitlement", &guild_id.to_string())
                .await;
        }
    }

    pub async fn get_bot_owner_status(&self, user_id: u64) -> Option<bool> {
        if let Some(val) = self.bot_owners.get(&user_id).await {
            return Some(val);
        }
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("owner_auth", user_id);
            match tokio::time::timeout(self.op_timeout, conn.get::<_, Option<String>>(&k)).await {
                Ok(Ok(Some(raw))) => {
                    self.record_redis_ok();
                    let is_owner = raw == "1";
                    self.bot_owners.insert(user_id, is_owner).await;
                    return Some(is_owner);
                }
                Ok(Ok(None)) => self.record_redis_ok(),
                _ => self.record_redis_err("get_bot_owner_status"),
            }
        }
        None
    }

    pub async fn set_bot_owner_status(&self, user_id: u64, is_owner: bool) {
        self.bot_owners.insert(user_id, is_owner).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("owner_auth", user_id);
            let val = if is_owner { "1" } else { "0" };
            let _ =
                tokio::time::timeout(self.op_timeout, conn.set_ex::<_, _, ()>(&k, val, 60)).await;
        }
    }

    pub async fn invalidate_bot_owner(&self, user_id: u64) {
        self.bot_owners.invalidate(&user_id).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("owner_auth", user_id);
            let _ = tokio::time::timeout(self.op_timeout, conn.del::<_, ()>(&k)).await;
            self.publish_invalidation(&mut conn, "bot_owner", &user_id.to_string())
                .await;
        }
    }

    pub async fn get_feature_override(
        &self,
        guild_id: u64,
        feature_id: &str,
    ) -> Option<Option<PremiumFeatureOverrideDto>> {
        let key = format!("{guild_id}:{feature_id}");
        let val = self.feature_overrides.get(&key).await?;
        if let Some(ref ov) = val {
            if let Some(exp) = ov.expires_at {
                if exp <= chrono::Utc::now() {
                    self.feature_overrides.invalidate(&key).await;
                    return None;
                }
            }
        }
        Some(val)
    }

    pub async fn set_feature_override(
        &self,
        guild_id: u64,
        feature_id: &str,
        ov: Option<PremiumFeatureOverrideDto>,
    ) {
        let key = format!("{guild_id}:{feature_id}");
        self.feature_overrides.insert(key, ov).await;
    }

    pub async fn invalidate_feature_override(&self, guild_id: u64, feature_id: &str) {
        let key = format!("{guild_id}:{feature_id}");
        self.feature_overrides.invalidate(&key).await;
        if let Some(mut conn) = self.get_conn().await {
            self.publish_invalidation(&mut conn, "feature_override", &key)
                .await;
        }
    }

    async fn publish_invalidation(&self, conn: &mut ConnectionManager, key_type: &str, id: &str) {
        let msg = CacheInvalidationMessage {
            key_type: key_type.to_owned(),
            id: id.to_owned(),
            origin_instance: self.instance_id.clone(),
        };
        if let Ok(raw) = serde_json::to_string(&msg) {
            let _ = tokio::time::timeout(
                self.op_timeout,
                conn.publish::<_, _, ()>(CACHE_INVALIDATION_CHANNEL, raw),
            )
            .await;
        }
    }

    // --- Player Snapshots ---

    pub async fn set_player_snapshot(&self, guild_id: u64, snap: &PlayerSnapshot) {
        self.player_snapshots.insert(guild_id, snap.clone()).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("player", guild_id);
            if let Ok(raw) = serde_json::to_string(snap) {
                match tokio::time::timeout(self.op_timeout, conn.set_ex::<_, _, ()>(&k, raw, 120))
                    .await
                {
                    Ok(Ok(())) => self.record_redis_ok(),
                    _ => self.record_redis_err("set_player_snapshot"),
                }
            }
        }
    }

    pub async fn get_player_snapshot(&self, guild_id: u64) -> Option<PlayerSnapshot> {
        if let Some(snap) = self.player_snapshots.get(&guild_id).await {
            return Some(snap);
        }
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("player", guild_id);
            if let Ok(Ok(Some(raw))) =
                tokio::time::timeout(self.op_timeout, conn.get::<_, Option<String>>(&k)).await
            {
                self.record_redis_ok();
                if let Ok(snap) = serde_json::from_str::<PlayerSnapshot>(&raw) {
                    self.player_snapshots.insert(guild_id, snap.clone()).await;
                    return Some(snap);
                }
            }
        }
        None
    }

    // --- Panel References ---

    pub async fn set_panel_ref(&self, guild_id: u64, pref: PanelRef) {
        self.panel_refs.insert(guild_id, pref.clone()).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("panel", guild_id);
            if let Ok(raw) = serde_json::to_string(&pref) {
                let _ =
                    tokio::time::timeout(self.op_timeout, conn.set_ex::<_, _, ()>(&k, raw, 3600))
                        .await;
            }
        }
    }

    pub async fn get_panel_ref(&self, guild_id: u64) -> Option<PanelRef> {
        if let Some(p) = self.panel_refs.get(&guild_id).await {
            return Some(p);
        }
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("panel", guild_id);
            if let Ok(Ok(Some(raw))) =
                tokio::time::timeout(self.op_timeout, conn.get::<_, Option<String>>(&k)).await
            {
                if let Ok(p) = serde_json::from_str::<PanelRef>(&raw) {
                    self.panel_refs.insert(guild_id, p.clone()).await;
                    return Some(p);
                }
            }
        }
        None
    }

    pub async fn invalidate_panel_ref(&self, guild_id: u64) {
        self.panel_refs.invalidate(&guild_id).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("panel", guild_id);
            let _ = tokio::time::timeout(self.op_timeout, conn.del::<_, ()>(&k)).await;
        }
    }

    // --- Cooldowns ---

    /// Returns `None` if allowed (and sets cooldown), or `Some(remaining_secs)` if on cooldown.
    pub async fn check_and_set_cooldown(&self, scope_key: &str, cooldown_secs: u64) -> Option<u64> {
        if cooldown_secs == 0 {
            return None;
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        let expires_ms = now_ms + (cooldown_secs as i64 * 1000);

        if let Some(until) = self.cooldowns.get(scope_key).await {
            if until > now_ms {
                let rem = ((until - now_ms) as u64).div_ceil(1000);
                return Some(rem.max(1));
            }
        }

        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("cd", scope_key);
            let res: Result<Result<Option<String>, _>, _> = tokio::time::timeout(
                self.op_timeout,
                redis::cmd("SET")
                    .arg(&k)
                    .arg(expires_ms)
                    .arg("NX")
                    .arg("EX")
                    .arg(cooldown_secs)
                    .query_async(&mut conn),
            )
            .await;
            match res {
                Ok(Ok(Some(_))) => {
                    self.record_redis_ok();
                    self.cooldowns
                        .insert(scope_key.to_owned(), expires_ms)
                        .await;
                    return None;
                }
                Ok(Ok(None)) => {
                    self.record_redis_ok();
                    let ttl: i64 = conn.ttl(&k).await.unwrap_or(cooldown_secs as i64);
                    return Some(ttl.max(1) as u64);
                }
                _ => self.record_redis_err("cooldown"),
            }
        }

        self.cooldowns
            .insert(scope_key.to_owned(), expires_ms)
            .await;
        None
    }

    // --- Idempotency Keys (interaction & API dedup) ---

    /// Returns `true` if this key was newly claimed (not a duplicate), `false` if already seen.
    pub async fn claim_idempotency_key(&self, key: &str, ttl_secs: u64) -> bool {
        if self.idempotency.get(key).await.is_some() {
            return false;
        }

        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("idem", key);
            let res: Result<Result<Option<String>, _>, _> = tokio::time::timeout(
                self.op_timeout,
                redis::cmd("SET")
                    .arg(&k)
                    .arg("1")
                    .arg("NX")
                    .arg("EX")
                    .arg(ttl_secs)
                    .query_async(&mut conn),
            )
            .await;
            match res {
                Ok(Ok(Some(_))) => {
                    self.record_redis_ok();
                    self.idempotency.insert(key.to_owned(), true).await;
                    return true;
                }
                Ok(Ok(None)) => {
                    self.record_redis_ok();
                    self.idempotency.insert(key.to_owned(), true).await;
                    return false;
                }
                _ => self.record_redis_err("idempotency"),
            }
        }

        self.idempotency.insert(key.to_owned(), true).await;
        true
    }

    // --- Session State ---

    pub async fn set_session_state(&self, key: &str, value: &str, ttl_secs: u64) {
        self.sessions.insert(key.to_owned(), value.to_owned()).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("sess", key);
            let _ = tokio::time::timeout(
                self.op_timeout,
                conn.set_ex::<_, _, ()>(&k, value, ttl_secs),
            )
            .await;
        }
    }

    pub async fn get_session_state(&self, key: &str) -> Option<String> {
        if let Some(v) = self.sessions.get(key).await {
            return Some(v);
        }
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("sess", key);
            if let Ok(Ok(Some(v))) =
                tokio::time::timeout(self.op_timeout, conn.get::<_, Option<String>>(&k)).await
            {
                self.sessions.insert(key.to_owned(), v.clone()).await;
                return Some(v);
            }
        }
        None
    }

    pub async fn delete_session_state(&self, key: &str) {
        self.sessions.invalidate(key).await;
        if let Some(mut conn) = self.get_conn().await {
            let k = self.key("sess", key);
            let _ = tokio::time::timeout(self.op_timeout, conn.del::<_, ()>(&k)).await;
        }
    }

    // --- Distributed Guild Ownership Lease with Fencing ---

    /// Attempts to acquire or renew ownership for `guild_id`.
    /// Returns `Some(fencing_token)` if this instance owns the guild, `None` if another instance holds it.
    pub async fn try_acquire_guild_lease(&self, guild_id: u64, lease_secs: u64) -> Option<u64> {
        if let Some(mut conn) = self.get_conn().await {
            let owner_key = self.key("owner", guild_id);
            let fence_key = self.key("owner_fence", guild_id);
            let script = redis::Script::new(
                r#"
                local cur = redis.call('GET', KEYS[1])
                if not cur or cur == ARGV[1] then
                    redis.call('SET', KEYS[1], ARGV[1], 'EX', tonumber(ARGV[2]))
                    if cur == ARGV[1] then
                        return tonumber(redis.call('GET', KEYS[2]) or '1')
                    else
                        return redis.call('INCR', KEYS[2])
                    end
                end
                return 0
                "#,
            );
            let res: Result<Result<i64, _>, _> = tokio::time::timeout(
                self.op_timeout,
                script
                    .key(&owner_key)
                    .key(&fence_key)
                    .arg(&self.instance_id)
                    .arg(lease_secs)
                    .invoke_async(&mut conn),
            )
            .await;

            match res {
                Ok(Ok(token)) if token > 0 => {
                    self.record_redis_ok();
                    self.local_ownership
                        .insert(guild_id, (self.instance_id.clone(), token as u64))
                        .await;
                    return Some(token as u64);
                }
                Ok(Ok(_)) => {
                    self.record_redis_ok();
                    return None;
                }
                _ => self.record_redis_err("try_acquire_guild_lease"),
            }
        }

        // Degraded single-instance local fallback: preserve existing owner if owned by self
        if let Some((owner, tok)) = self.local_ownership.get(&guild_id).await {
            if owner == self.instance_id {
                return Some(tok);
            }
            return None;
        }
        let tok = self.fencing_seq.fetch_add(1, Ordering::Relaxed);
        self.local_ownership
            .insert(guild_id, (self.instance_id.clone(), tok))
            .await;
        Some(tok)
    }

    pub async fn release_guild_lease(&self, guild_id: u64) {
        if let Some((owner, _)) = self.local_ownership.get(&guild_id).await {
            if owner == self.instance_id {
                self.local_ownership.invalidate(&guild_id).await;
            }
        }
        if let Some(mut conn) = self.get_conn().await {
            let owner_key = self.key("owner", guild_id);
            let script = redis::Script::new(
                r#"
                if redis.call('GET', KEYS[1]) == ARGV[1] then
                    return redis.call('DEL', KEYS[1])
                end
                return 0
                "#,
            );
            let _ = tokio::time::timeout(
                self.op_timeout,
                script
                    .key(&owner_key)
                    .arg(&self.instance_id)
                    .invoke_async::<i64>(&mut conn),
            )
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offline_redis_cfg() -> RedisConfig {
        RedisConfig {
            url: None,
            host: "localhost".into(),
            port: 6379,
            password: None,
            db: 0,
            tls: false,
            key_prefix: "test".into(),
            connect_timeout_ms: 200,
            operation_timeout_ms: 200,
            max_retries: 0,
        }
    }

    #[tokio::test]
    async fn local_degraded_idempotency_and_cooldowns() {
        let cache = RippleCache::new(&offline_redis_cfg(), "inst-1").await;
        assert!(!cache.is_redis_healthy());
        assert!(cache.claim_idempotency_key("evt-1", 60).await);
        assert!(!cache.claim_idempotency_key("evt-1", 60).await);
        assert!(cache.check_and_set_cooldown("u1:play", 5).await.is_none());
        assert!(cache.check_and_set_cooldown("u1:play", 5).await.is_some());
    }

    #[tokio::test]
    async fn local_ownership_fencing() {
        let cache = RippleCache::new(&offline_redis_cfg(), "inst-1").await;
        let t1 = cache.try_acquire_guild_lease(42, 30).await.unwrap();
        let t2 = cache.try_acquire_guild_lease(42, 30).await.unwrap();
        assert_eq!(t1, t2);
        cache.release_guild_lease(42).await;
        let t3 = cache.try_acquire_guild_lease(42, 30).await.unwrap();
        assert!(t3 > t1);
    }
}
