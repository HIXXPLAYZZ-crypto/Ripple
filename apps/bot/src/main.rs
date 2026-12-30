//! Ripple Discord Bot binary (`ripple-bot`).
//! Supports automatic sharding, IPC command consumption, `/health` + `/metrics` probe server,
//! and graceful shutdown on SIGINT/SIGTERM.

use axum::{routing::get, Json, Router};
use ripple_config::{AppConfig, LoadMode};
use ripple_core::RippleCore;
use ripple_events::RippleEventHandler;
use ripple_telemetry::{init_tracing, render_prometheus_metrics};
use serenity::model::gateway::GatewayIntents;
use serenity::Client;
use tracing::{error, info, warn};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = AppConfig::load(LoadMode::Bot)?;
    init_tracing(&config.rust_log, config.environment.is_production());
    info!(
        env = config.environment.as_str(),
        lavalink_nodes = config.lavalink_nodes.len(),
        "Starting Ripple Discord Bot"
    );

    let core = RippleCore::new(config.clone(), "bot").await?;
    core.ipc.spawn_event_listener();
    core.ipc.spawn_command_listener();
    core.spawn_background_monitors();

    // Lightweight internal health + Prometheus metrics server
    let metrics_port = config.metrics_port;
    let core_for_http = core.clone();
    tokio::spawn(async move {
        let app = Router::new()
            .route(
                "/health",
                get(move || {
                    let c = core_for_http.clone();
                    async move {
                        Json(serde_json::json!({
                            "status": "ok",
                            "service": "ripple-bot",
                            "uptime_secs": c.uptime_secs(),
                            "active_players": c.players.active_player_count(),
                        }))
                    }
                }),
            )
            .route("/metrics", get(|| async { render_prometheus_metrics() }));

        let addr = format!("0.0.0.0:{metrics_port}");
        if let Ok(listener) = tokio::net::TcpListener::bind(&addr).await {
            info!(%addr, "Bot telemetry endpoint listening");
            let _ = axum::serve(listener, app).await;
        }
    });

    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT
        | GatewayIntents::GUILD_MESSAGE_REACTIONS;

    let handler = RippleEventHandler::new(core.clone());
    let mut client = Client::builder(config.discord.token.expose_secret(), intents)
        .event_handler(handler)
        .await?;

    // Wire real-time panel sync (track start/finish/skip/pause/vol/seek/filter/queue)
    // and API-triggered Play repositioning using Serenity's shared Http handle.
    spawn_panel_event_sync(core.clone(), client.http.clone());
    spawn_ipc_command_consumer_with_http(core.clone(), client.http.clone());

    let shard_manager = client.shard_manager.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        info!("Shutting down Ripple Discord Bot gracefully...");
        shard_manager.shutdown_all().await;
    });

    let start_res = if config.discord.shard_count > 1 {
        client.start_shards(config.discord.shard_count).await
    } else {
        client.start_autosharded().await
    };

    if let Err(e) = start_res {
        error!(error = %e, "Discord client terminated with error");
        return Err(e.into());
    }

    core.db.close().await;
    info!("Ripple Discord Bot stopped cleanly");
    Ok(())
}

fn spawn_ipc_command_consumer_with_http(
    core: RippleCore,
    http: std::sync::Arc<serenity::http::Http>,
) {
    let mut rx = core.ipc.subscribe_commands();
    tokio::spawn(async move {
        while let Ok(cmd) = rx.recv().await {
            if let Some(idem) = &cmd.idempotency_key {
                if !core
                    .cache
                    .claim_idempotency_key(&format!("ipc:{idem}"), 120)
                    .await
                {
                    continue;
                }
            }
            let Ok(gid) = cmd.guild_id.parse::<u64>() else {
                continue;
            };
            let is_play = matches!(cmd.action, ripple_types::PlaybackActionRequest::Play { .. });
            match core
                .execute_playback_action(gid, &cmd.actor_id, &cmd.actor_name, cmd.action)
                .await
            {
                Ok(snap) => {
                    if is_play {
                        let vc = snap
                            .voice_channel_id
                            .as_deref()
                            .and_then(|s| s.parse::<u64>().ok());
                        let tc = snap
                            .text_channel_id
                            .as_deref()
                            .and_then(|s| s.parse::<u64>().ok());
                        ripple_events::reposition_panel(&core, &http, gid, vc, tc, false).await;
                    } else {
                        ripple_events::edit_active_panel(&core, &http, gid).await;
                    }
                }
                Err(e) => {
                    warn!(guild_id = gid, error = %e, "IPC playback action failed");
                }
            }
        }
    });
}

fn spawn_panel_event_sync(core: RippleCore, http: std::sync::Arc<serenity::http::Http>) {
    let mut rx = core.ipc.subscribe_events();
    tokio::spawn(async move {
        while let Ok(env) = rx.recv().await {
            if let ripple_types::WsEventPayload::PlayerState(snap) = env.payload {
                if let Ok(gid) = snap.guild_id.parse::<u64>() {
                    ripple_events::edit_active_panel(&core, &http, gid).await;
                }
            }
        }
    });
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
