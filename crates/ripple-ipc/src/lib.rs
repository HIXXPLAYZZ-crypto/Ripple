//! Distributed messaging bus (Redis Pub/Sub + Streams with in-process broadcast fallback)
//! connecting `ripple-api`, `ripple-bot`, and `ripple-worker`.

use chrono::Utc;
use futures_util::StreamExt;
use redis::aio::ConnectionManager;
use redis::AsyncCommands;
use ripple_config::RedisConfig;
use ripple_types::{PlaybackActionRequest, WsEnvelope, WsEventPayload};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, RwLock};
use tracing::{debug, warn};
use uuid::Uuid;

pub const COMMANDS_STREAM: &str = "ripple:ipc:commands";
pub const EVENTS_CHANNEL: &str = "ripple:ipc:events";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcCommandEnvelope {
    pub command_id: String,
    pub idempotency_key: Option<String>,
    pub guild_id: String,
    pub actor_id: String,
    pub actor_name: String,
    pub action: PlaybackActionRequest,
    pub issued_at: chrono::DateTime<Utc>,
}

#[derive(Clone)]
pub struct IpcBus {
    redis_url: Option<String>,
    conn: Arc<RwLock<Option<ConnectionManager>>>,
    op_timeout: Duration,
    seq: Arc<AtomicU64>,
    local_events_tx: broadcast::Sender<WsEnvelope>,
    local_commands_tx: broadcast::Sender<IpcCommandEnvelope>,
}

impl std::fmt::Debug for IpcBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IpcBus")
            .field("has_redis", &self.redis_url.is_some())
            .field("seq", &self.seq.load(Ordering::Relaxed))
            .finish()
    }
}

impl IpcBus {
    pub async fn new(cfg: &RedisConfig) -> Self {
        let (local_events_tx, _) = broadcast::channel(512);
        let (local_commands_tx, _) = broadcast::channel(256);
        let redis_url = cfg.effective_url();

        let bus = Self {
            redis_url: redis_url.clone(),
            conn: Arc::new(RwLock::new(None)),
            op_timeout: Duration::from_millis(cfg.operation_timeout_ms.max(200)),
            seq: Arc::new(AtomicU64::new(1)),
            local_events_tx,
            local_commands_tx,
        };

        if let Some(url) = redis_url {
            if let Ok(client) = redis::Client::open(url.as_str()) {
                if let Ok(Ok(c)) =
                    tokio::time::timeout(bus.op_timeout, ConnectionManager::new(client)).await
                {
                    *bus.conn.write().await = Some(c);
                }
            }
        }

        bus
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<WsEnvelope> {
        self.local_events_tx.subscribe()
    }

    pub fn subscribe_commands(&self) -> broadcast::Receiver<IpcCommandEnvelope> {
        self.local_commands_tx.subscribe()
    }

    pub fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    /// Publish a real-time event locally and to Redis Pub/Sub (if available).
    pub async fn publish_event(&self, guild_id: Option<String>, payload: WsEventPayload) {
        let env = WsEnvelope {
            event_id: Uuid::now_v7().to_string(),
            seq: self.next_seq(),
            guild_id,
            timestamp: Utc::now(),
            payload,
        };
        let _ = self.local_events_tx.send(env.clone());

        if let Some(mut c) = self.conn.read().await.clone() {
            if let Ok(raw) = serde_json::to_string(&env) {
                let res = tokio::time::timeout(
                    self.op_timeout,
                    c.publish::<_, _, ()>(EVENTS_CHANNEL, raw),
                )
                .await;
                if res.is_err() || matches!(res, Ok(Err(_))) {
                    debug!("IPC Redis event publish failed; local subscribers still notified");
                }
            }
        }
    }

    /// Send a playback/control command from API to the authoritative bot player via Redis Stream.
    pub async fn dispatch_command(&self, cmd: IpcCommandEnvelope) -> Result<(), String> {
        let _ = self.local_commands_tx.send(cmd.clone());

        if let Some(mut c) = self.conn.read().await.clone() {
            let raw = serde_json::to_string(&cmd).map_err(|e| e.to_string())?;
            let res: Result<Result<String, redis::RedisError>, _> = tokio::time::timeout(
                self.op_timeout,
                redis::cmd("XADD")
                    .arg(COMMANDS_STREAM)
                    .arg("MAXLEN")
                    .arg("~")
                    .arg(10_000)
                    .arg("*")
                    .arg("payload")
                    .arg(raw)
                    .query_async(&mut c),
            )
            .await;
            match res {
                Ok(Ok(_)) => return Ok(()),
                Ok(Err(e)) => {
                    warn!(error = %e, "Redis XADD command dispatch failed");
                    return Err(format!("Distributed command bus unavailable: {e}"));
                }
                Err(_) => {
                    return Err("Distributed command bus timed out".to_owned());
                }
            }
        }
        Ok(())
    }

    /// Spawns a background listener forwarding Redis Pub/Sub events into the local broadcast channel.
    pub fn spawn_event_listener(&self) {
        let Some(url) = self.redis_url.clone() else {
            return;
        };
        let tx = self.local_events_tx.clone();
        tokio::spawn(async move {
            let mut backoff_ms = 500u64;
            loop {
                let Ok(client) = redis::Client::open(url.as_str()) else {
                    break;
                };
                match client.get_async_pubsub().await {
                    Ok(mut pubsub) => {
                        if pubsub.subscribe(EVENTS_CHANNEL).await.is_ok() {
                            backoff_ms = 500;
                            let mut stream = pubsub.on_message();
                            while let Some(msg) = stream.next().await {
                                if let Ok(payload) = msg.get_payload::<String>() {
                                    if let Ok(env) = serde_json::from_str::<WsEnvelope>(&payload) {
                                        let _ = tx.send(env);
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        debug!(error = %e, "IPC Pub/Sub listener reconnecting");
                    }
                }
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(15_000);
            }
        });
    }

    /// Spawns a background listener consuming commands from the Redis Stream.
    pub fn spawn_command_listener(&self) {
        let Some(url) = self.redis_url.clone() else {
            return;
        };
        let tx = self.local_commands_tx.clone();
        tokio::spawn(async move {
            let mut last_id = "$".to_owned();
            let mut backoff_ms = 500u64;
            loop {
                let Ok(client) = redis::Client::open(url.as_str()) else {
                    break;
                };
                match ConnectionManager::new(client).await {
                    Ok(mut conn) => {
                        backoff_ms = 500;
                        loop {
                            let res: Result<redis::streams::StreamReadReply, redis::RedisError> =
                                redis::cmd("XREAD")
                                    .arg("BLOCK")
                                    .arg(5000)
                                    .arg("COUNT")
                                    .arg(32)
                                    .arg("STREAMS")
                                    .arg(COMMANDS_STREAM)
                                    .arg(&last_id)
                                    .query_async(&mut conn)
                                    .await;

                            match res {
                                Ok(reply) => {
                                    for stream_key in reply.keys {
                                        for entry in stream_key.ids {
                                            last_id = entry.id.clone();
                                            if let Some(raw) = entry.get::<String>("payload") {
                                                if let Ok(cmd) =
                                                    serde_json::from_str::<IpcCommandEnvelope>(&raw)
                                                {
                                                    let _ = tx.send(cmd);
                                                }
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    warn!(error = %e, "Redis stream read error; reconnecting");
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        debug!(error = %e, "IPC command listener waiting for Redis");
                    }
                }
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(15_000);
            }
        });
    }
}
