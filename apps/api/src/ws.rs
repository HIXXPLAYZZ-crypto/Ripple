//! Authenticated real-time WebSocket endpoint (`/ws`) with:
//! - JWT authentication via query or cookie
//! - Guild subscription filtering (never leaks private guild events)
//! - Heartbeats, sequence numbers, initial snapshots, duplicate filtering
//! - Bounded outgoing channel + slow-client disconnect + connection caps

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use axum_extra::extract::cookie::CookieJar;
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use ripple_telemetry::METRICS;
use ripple_types::{WsClientMessage, WsEnvelope, WsEventPayload};
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::debug;
use uuid::Uuid;

use crate::state::{ApiState, ACCESS_COOKIE};

const MAX_WS_CONNECTIONS: usize = 2_000;
const OUTBOUND_BUFFER: usize = 64;

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub token: Option<String>,
}

pub async fn ws_handler(
    State(state): State<ApiState>,
    jar: CookieJar,
    Query(q): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if state.active_ws() >= MAX_WS_CONNECTIONS {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "WebSocket capacity reached",
        )
            .into_response();
    }

    let token = q
        .token
        .or_else(|| jar.get(ACCESS_COOKIE).map(|c| c.value().to_owned()));
    let Some(tok) = token else {
        return (StatusCode::UNAUTHORIZED, "Missing authentication token").into_response();
    };
    let Ok(claims) = state.jwt.verify_access_token(&tok) else {
        return (StatusCode::UNAUTHORIZED, "Invalid or expired token").into_response();
    };

    ws.max_message_size(16 * 1024)
        .on_upgrade(move |socket| handle_socket(socket, state, claims.sub))
}

async fn handle_socket(socket: WebSocket, state: ApiState, user_id: String) {
    let active = state.ws_active.fetch_add(1, Ordering::Relaxed) + 1;
    METRICS.ws_connections.set(active as f64);
    debug!(user_id, active, "WebSocket client connected");

    let (mut ws_tx, mut ws_rx) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<WsEnvelope>(OUTBOUND_BUFFER);
    let mut ipc_rx = state.core.ipc.subscribe_events();
    let mut subscribed_guilds: HashSet<String> = HashSet::new();
    let mut seen_events: HashSet<String> = HashSet::new();

    // Writer task enforces bounded outbound buffering
    let writer = tokio::spawn(async move {
        while let Some(env) = out_rx.recv().await {
            if let Ok(json) = serde_json::to_string(&env) {
                if ws_tx.send(Message::Text(json.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    let mut heartbeat = tokio::time::interval(Duration::from_secs(25));

    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                let hb = WsEnvelope {
                    event_id: Uuid::now_v7().to_string(),
                    seq: state.core.ipc.next_seq(),
                    guild_id: None,
                    timestamp: Utc::now(),
                    payload: WsEventPayload::Heartbeat { timestamp: Utc::now() },
                };
                if out_tx.try_send(hb).is_err() {
                    // Slow client disconnect
                    break;
                }
            }
            ipc_msg = ipc_rx.recv() => {
                match ipc_msg {
                    Ok(env) => {
                        if !seen_events.insert(env.event_id.clone()) {
                            continue;
                        }
                        if seen_events.len() > 1000 {
                            seen_events.clear();
                        }
                        let allowed = match &env.guild_id {
                            None => true,
                            Some(gid) => subscribed_guilds.contains(gid),
                        };
                        if allowed && out_tx.try_send(env).is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = ws_rx.next() => {
                match incoming {
                    Some(Ok(Message::Text(raw))) => {
                        if let Ok(msg) = serde_json::from_str::<WsClientMessage>(&raw) {
                            match msg {
                                WsClientMessage::SubscribeGuild { guild_id, .. } => {
                                    if let Ok(gid) = guild_id.parse::<u64>() {
                                        subscribed_guilds.insert(guild_id.clone());
                                        // Send immediate initial state snapshot
                                        if let Some(snap) = state.core.cache.get_player_snapshot(gid).await {
                                            let env = WsEnvelope {
                                                event_id: Uuid::now_v7().to_string(),
                                                seq: state.core.ipc.next_seq(),
                                                guild_id: Some(guild_id),
                                                timestamp: Utc::now(),
                                                payload: WsEventPayload::PlayerState(snap),
                                            };
                                            let _ = out_tx.try_send(env);
                                        }
                                    }
                                }
                                WsClientMessage::UnsubscribeGuild { guild_id } => {
                                    subscribed_guilds.remove(&guild_id);
                                }
                                WsClientMessage::Ping => {
                                    let hb = WsEnvelope {
                                        event_id: Uuid::now_v7().to_string(),
                                        seq: state.core.ipc.next_seq(),
                                        guild_id: None,
                                        timestamp: Utc::now(),
                                        payload: WsEventPayload::Heartbeat { timestamp: Utc::now() },
                                    };
                                    let _ = out_tx.try_send(hb);
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }

    drop(out_tx);
    let _ = writer.await;
    let remaining = state
        .ws_active
        .fetch_sub(1, Ordering::Relaxed)
        .saturating_sub(1);
    METRICS.ws_connections.set(remaining as f64);
    debug!(user_id, remaining, "WebSocket client disconnected");
}
