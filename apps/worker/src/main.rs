//! Ripple Background Worker (`ripple-worker`).
//! Runs periodic retention cleanup, Lavalink node health monitoring, Redis recovery probes,
//! and graceful shutdown handling.

use ripple_config::{AppConfig, LoadMode};
use ripple_core::RippleCore;
use ripple_telemetry::init_tracing;
use std::time::Duration;
use tracing::{info, warn};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = AppConfig::load(LoadMode::Worker)?;
    init_tracing(&config.rust_log, config.environment.is_production());

    let core = RippleCore::new(config, "worker").await?;
    core.spawn_background_monitors();
    info!(instance = %core.instance_id, "Ripple background worker started");

    let mut retention_ticker = tokio::time::interval(Duration::from_secs(3600));
    retention_ticker.tick().await; // skip immediate first tick

    loop {
        tokio::select! {
            _ = shutdown_signal() => {
                info!("Shutting down Ripple worker gracefully...");
                break;
            }
            _ = retention_ticker.tick() => {
                // Transition overdue Premium entitlements to `expired` without deleting user data.
                match core.db.expire_due_entitlements().await {
                    Ok(expired_guilds) => {
                        for gid in &expired_guilds {
                            core.entitlements.invalidate_guild(*gid as u64).await;
                        }
                        if !expired_guilds.is_empty() {
                            info!(count = expired_guilds.len(), "Expired overdue guild entitlements");
                        }
                    }
                    Err(e) => {
                        warn!(error = %e, "Entitlement expiration sweep failed");
                    }
                }
                // Tier-aware audit log retention (7 days Free, 90 days active Premium).
                match core.db.run_tier_aware_audit_retention().await {
                    Ok((free_del, prem_del)) => {
                        info!(free_del, prem_del, "Completed tier-aware audit log retention cleanup");
                    }
                    Err(e) => {
                        warn!(error = %e, "Tier-aware audit log retention cleanup failed");
                    }
                }
                match core.db.run_retention_cleanup().await {
                    Ok((history, audits, sessions)) => {
                        info!(history, audits, sessions, "Completed periodic retention cleanup");
                    }
                    Err(e) => {
                        warn!(error = %e, "Retention cleanup failed; will retry next cycle");
                    }
                }
            }
        }
    }

    core.db.close().await;
    info!("Ripple worker stopped cleanly");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
