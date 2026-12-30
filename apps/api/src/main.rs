//! Ripple REST API (`/api/v1`) and authenticated real-time WebSocket (`/ws`).

pub mod entitlement_admin;
pub mod routes;
pub mod state;
pub mod ws;

use axum::{
    extract::DefaultBodyLimit,
    http::{header, HeaderValue, Method},
    routing::{delete, get, patch, post},
    Router,
};
use ripple_config::{AppConfig, LoadMode};
use ripple_core::RippleCore;
use ripple_security::JwtManager;
use ripple_telemetry::init_tracing;
use state::ApiState;
use std::net::SocketAddr;
use std::time::Duration;
use tower_http::{
    compression::CompressionLayer,
    cors::CorsLayer,
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    set_header::SetResponseHeaderLayer,
    timeout::TimeoutLayer,
    trace::TraceLayer,
};
use tracing::info;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Ripple Music API",
        version = "1.0.0",
        description = "Versioned REST API powering the Ripple Discord Music Ecosystem dashboard."
    ),
    paths(
        routes::health,
        routes::ready,
        routes::public_status,
        routes::list_commands,
        routes::get_me,
        routes::list_guilds,
        routes::get_guild_config,
        routes::update_guild_config,
        routes::get_player_state,
        routes::dispatch_playback_action,
        routes::list_playlists,
        routes::create_playlist,
        routes::list_favorites,
        routes::list_history,
        routes::get_user_stats,
        routes::list_guild_audit_logs,
        routes::admin_overview,
    ),
    components(schemas(
        ripple_types::HealthResponse,
        ripple_types::ReadinessResponse,
        ripple_types::PublicStatusResponse,
        ripple_types::CommandDocDto,
        ripple_types::UserDto,
        ripple_types::GuildSummaryDto,
        ripple_types::GuildConfigDto,
        ripple_types::UpdateGuildConfigRequest,
        ripple_types::PlayerSnapshot,
        ripple_types::PlaybackActionRequest,
        ripple_types::ActionAckResponse,
        ripple_types::PlaylistDto,
        ripple_types::CreatePlaylistRequest,
        ripple_types::FavoriteTrackDto,
        ripple_types::ListeningHistoryDto,
        ripple_types::UserStatsDto,
        ripple_types::ArtistStatDto,
        ripple_types::AuditLogDto,
        ripple_types::NodeStatusSnapshot,
        ripple_types::ApiErrorResponse,
        ripple_types::ApiErrorBody,
    ))
)]
struct ApiDoc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = AppConfig::load(LoadMode::Api)?;
    init_tracing(&config.rust_log, config.environment.is_production());

    let core = RippleCore::new(config.clone(), "api").await?;
    core.ipc.spawn_event_listener();
    core.spawn_background_monitors();

    let jwt = JwtManager::new(
        config.auth.jwt_secret.expose_secret(),
        config.auth.jwt_expiration_secs,
    )?;

    let state = ApiState::new(core, jwt);

    let origins: Vec<HeaderValue> = config
        .api
        .cors_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();

    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::HeaderName::from_static("x-idempotency-key"),
            header::HeaderName::from_static("x-csrf-token"),
        ])
        .allow_credentials(true);

    let api_v1 = Router::new()
        .route(
            "/openapi.json",
            get(|| async { axum::Json(ApiDoc::openapi()) }),
        )
        .route("/status", get(routes::public_status))
        .route("/commands", get(routes::list_commands))
        // Auth (Discord OAuth2 + JWT refresh/logout)
        .route("/auth/login", get(routes::oauth_login))
        .route("/auth/callback", get(routes::oauth_callback))
        .route("/auth/refresh", post(routes::refresh_session))
        .route("/auth/logout", post(routes::logout))
        .route("/auth/me", get(routes::get_me))
        // Guilds & Settings
        .route("/guilds", get(routes::list_guilds))
        .route("/guilds/{guild_id}/config", get(routes::get_guild_config))
        .route(
            "/guilds/{guild_id}/config",
            patch(routes::update_guild_config),
        )
        .route("/guilds/{guild_id}/player", get(routes::get_player_state))
        .route(
            "/guilds/{guild_id}/player/action",
            post(routes::dispatch_playback_action),
        )
        .route(
            "/guilds/{guild_id}/audit-logs",
            get(routes::list_guild_audit_logs),
        )
        // User Library
        .route("/playlists", get(routes::list_playlists))
        .route("/playlists", post(routes::create_playlist))
        .route("/playlists/{playlist_id}", delete(routes::delete_playlist))
        .route("/favorites", get(routes::list_favorites))
        .route("/favorites/{favorite_id}", delete(routes::delete_favorite))
        .route("/history", get(routes::list_history))
        .route("/stats", get(routes::get_user_stats))
        // Developer Admin
        .route("/admin/overview", get(routes::admin_overview))
        .route("/admin/maintenance", post(routes::admin_set_maintenance))
        .route("/admin/blacklist", post(routes::admin_blacklist))
        // Feature Registry & Guild Entitlements
        .route("/features", get(entitlement_admin::list_feature_registry))
        .route(
            "/guilds/{guild_id}/entitlement",
            get(entitlement_admin::get_guild_entitlement_public),
        )
        // Authenticated Internal Management Service (for future independent management bot)
        .route(
            "/internal/entitlements/features",
            get(entitlement_admin::list_feature_registry),
        )
        .route(
            "/internal/entitlements/guilds/{guild_id}",
            get(entitlement_admin::internal_get_guild_entitlement),
        )
        .route(
            "/internal/entitlements/grant",
            post(entitlement_admin::internal_grant_entitlement),
        )
        .route(
            "/internal/entitlements/extend",
            post(entitlement_admin::internal_extend_entitlement),
        )
        .route(
            "/internal/entitlements/revoke",
            post(entitlement_admin::internal_revoke_entitlement),
        )
        .route(
            "/internal/entitlements/suspend",
            post(entitlement_admin::internal_suspend_entitlement),
        )
        .route(
            "/internal/entitlements/resume",
            post(entitlement_admin::internal_resume_entitlement),
        )
        .route(
            "/internal/entitlements/owners",
            post(entitlement_admin::internal_grant_bot_owner),
        )
        .route(
            "/internal/entitlements/owners/{user_id}",
            delete(entitlement_admin::internal_revoke_bot_owner),
        )
        .route(
            "/internal/entitlements/features/sync",
            post(entitlement_admin::internal_sync_feature_override),
        );

    let app = Router::new()
        .route("/health", get(routes::health))
        .route("/ready", get(routes::ready))
        .route("/metrics", get(routes::metrics))
        .route("/ws", get(ws::ws_handler))
        .nest("/api/v1", api_v1)
        .layer(DefaultBodyLimit::max(config.api.max_body_bytes))
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(30),
        ))
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::HeaderName::from_static("x-xss-protection"),
            HeaderValue::from_static("1; mode=block"),
        ))
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let host: std::net::IpAddr = config
        .api
        .host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse()
        .unwrap_or_else(|_| std::net::IpAddr::from([0, 0, 0, 0]));
    let addr = SocketAddr::new(host, config.api.port);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    info!(%addr, "Ripple REST API & WebSocket server listening");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    info!("Ripple REST API shut down cleanly");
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
