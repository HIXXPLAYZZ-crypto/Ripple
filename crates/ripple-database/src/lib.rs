//! PostgreSQL repository layer powered by SQLx with bounded pools, query timeouts,
//! connection recovery with exponential backoff, `ensure_guild()`/`ensure_user()` upserts,
//! transactional updates, and retention cleanup.

pub mod entitlements;
pub mod models;
pub mod repository;

pub use entitlements::*;
pub use models::*;

use ripple_config::DatabaseConfig;
use ripple_types::{RippleError, RippleResult};
use sqlx::postgres::{PgPool, PgPoolOptions};
use std::time::Duration;
use tracing::{info, warn};

#[derive(Clone, Debug)]
pub struct Database {
    pool: PgPool,
    query_timeout: Duration,
}

impl Database {
    /// Connects to PostgreSQL using bounded pool settings and exponential backoff retries.
    pub async fn connect(cfg: &DatabaseConfig) -> RippleResult<Self> {
        let mut attempt: u32 = 0;
        let max_attempts: u32 = 5;
        let connect_timeout = Duration::from_secs(cfg.connect_timeout_secs);
        let query_timeout = Duration::from_secs(cfg.query_timeout_secs);

        loop {
            attempt += 1;
            let res = PgPoolOptions::new()
                .max_connections(cfg.max_connections)
                .min_connections(cfg.min_connections)
                .acquire_timeout(connect_timeout)
                .idle_timeout(Duration::from_secs(300))
                .max_lifetime(Duration::from_secs(1800))
                .connect(cfg.url.expose_secret())
                .await;

            match res {
                Ok(pool) => {
                    info!(
                        max_connections = cfg.max_connections,
                        min_connections = cfg.min_connections,
                        "Connected to PostgreSQL"
                    );
                    return Ok(Self {
                        pool,
                        query_timeout,
                    });
                }
                Err(e) if attempt < max_attempts => {
                    let backoff_ms = 250u64.saturating_mul(1u64 << (attempt - 1)).min(5_000);
                    warn!(
                        attempt,
                        max_attempts,
                        backoff_ms,
                        error = %e,
                        "PostgreSQL connection attempt failed; retrying"
                    );
                    tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                }
                Err(e) => {
                    return Err(RippleError::Database(format!(
                        "Failed to connect to PostgreSQL after {max_attempts} attempts: {e}"
                    )));
                }
            }
        }
    }

    pub fn from_pool(pool: PgPool, query_timeout: Duration) -> Self {
        Self {
            pool,
            query_timeout,
        }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub fn query_timeout(&self) -> Duration {
        self.query_timeout
    }

    /// Runs embedded migrations from `../../migrations`.
    pub async fn run_migrations(&self) -> RippleResult<()> {
        sqlx::migrate!("../../migrations")
            .run(&self.pool)
            .await
            .map_err(|e| RippleError::Database(format!("Migration failed: {e}")))?;
        info!("PostgreSQL migrations applied successfully");
        Ok(())
    }

    /// Lightweight connectivity check for `/ready` and health monitors.
    pub async fn health_check(&self) -> bool {
        let fut = sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&self.pool);
        matches!(
            tokio::time::timeout(Duration::from_secs(3), fut).await,
            Ok(Ok(1))
        )
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}
