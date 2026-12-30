use dashmap::DashMap;
use reqwest::Client;
use ripple_core::RippleCore;
use ripple_security::JwtManager;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const ACCESS_COOKIE: &str = "ripple_access";
pub const REFRESH_COOKIE: &str = "ripple_refresh";
pub const CSRF_COOKIE: &str = "ripple_csrf";

#[derive(Clone, Debug)]
pub struct ApiState {
    pub core: RippleCore,
    pub jwt: JwtManager,
    pub http: Client,
    pub ws_active: Arc<AtomicUsize>,
    pub rate_windows: Arc<DashMap<String, (u32, Instant)>>,
}

impl ApiState {
    pub fn new(core: RippleCore, jwt: JwtManager) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(8))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            core,
            jwt,
            http,
            ws_active: Arc::new(AtomicUsize::new(0)),
            rate_windows: Arc::new(DashMap::new()),
        }
    }

    pub fn check_rate_limit(&self, key: &str) -> bool {
        let max_req = self.core.config.api.rate_limit_per_min.max(10);
        let now = Instant::now();
        let mut entry = self.rate_windows.entry(key.to_owned()).or_insert((0, now));
        if entry.1.elapsed() >= Duration::from_secs(60) {
            *entry = (1, now);
            return true;
        }
        if entry.0 >= max_req {
            return false;
        }
        entry.0 += 1;
        true
    }

    pub fn active_ws(&self) -> usize {
        self.ws_active.load(Ordering::Relaxed)
    }
}
