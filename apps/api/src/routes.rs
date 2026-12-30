use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    Json,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{Duration, Utc};
use ripple_commands::command_docs;
use ripple_ipc::IpcCommandEnvelope;
use ripple_security::{
    constant_time_eq, discord_perms, generate_opaque_token, generate_pkce_pair, sha256_hex,
    validate_prefix, AccessClaims,
};
use ripple_telemetry::{new_correlation_id, render_prometheus_metrics};
use ripple_types::{
    ActionAckResponse, ApiErrorBody, ApiErrorResponse, AuditLogDto, CommandDocDto,
    CreatePlaylistRequest, FavoriteTrackDto, GuildConfigDto, GuildSummaryDto, HealthResponse,
    ListeningHistoryDto, PaginatedResponse, PlaybackActionRequest, PlayerSnapshot, PlaylistDto,
    PublicStatusResponse, ReadinessResponse, RippleError, UpdateGuildConfigRequest, UserDto,
    UserStatsDto,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::state::{ApiState, ACCESS_COOKIE, CSRF_COOKIE, REFRESH_COOKIE};

fn json_error(err: RippleError, request_id: String) -> Response {
    let status =
        StatusCode::from_u16(err.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let retry_after_secs = match &err {
        RippleError::RateLimited { retry_after_secs } => Some(*retry_after_secs),
        _ => None,
    };
    let body = ApiErrorResponse {
        error: ApiErrorBody {
            code: err.code().to_owned(),
            message: err.public_message(),
            request_id,
            retry_after_secs,
        },
    };
    (status, Json(body)).into_response()
}

fn req_id(headers: &HeaderMap) -> String {
    headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_else(new_correlation_id)
}

fn extract_auth(
    state: &ApiState,
    headers: &HeaderMap,
    jar: &CookieJar,
) -> Result<AccessClaims, RippleError> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(tok) = auth.strip_prefix("Bearer ") {
            return state.jwt.verify_access_token(tok.trim());
        }
    }
    if let Some(cookie) = jar.get(ACCESS_COOKIE) {
        return state.jwt.verify_access_token(cookie.value());
    }
    Err(RippleError::Unauthorized(
        "Authentication required".to_owned(),
    ))
}

fn build_cookie(
    name: &'static str,
    value: String,
    max_age_secs: i64,
    http_only: bool,
    state: &ApiState,
) -> Cookie<'static> {
    let mut c = Cookie::build((name, value))
        .path("/")
        .http_only(http_only)
        .secure(state.core.config.auth.cookie_secure)
        .same_site(SameSite::Lax)
        .max_age(time_duration(max_age_secs));
    if let Some(domain) = &state.core.config.auth.cookie_domain {
        c = c.domain(domain.clone());
    }
    c.build()
}

fn time_duration(secs: i64) -> time::Duration {
    time::Duration::seconds(secs)
}

// ==================== Operational ====================

#[utoipa::path(get, path = "/health", responses((status = 200, body = HealthResponse)))]
pub async fn health(State(state): State<ApiState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".to_owned(),
        service: "ripple-api".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        uptime_secs: state.core.uptime_secs(),
        timestamp: Utc::now(),
    })
}

#[utoipa::path(get, path = "/ready", responses((status = 200, body = ReadinessResponse)))]
pub async fn ready(State(state): State<ApiState>) -> (StatusCode, Json<ReadinessResponse>) {
    let db_ok = state.core.db.health_check().await;
    let redis_ok = state.core.cache.is_redis_healthy();
    let snaps = state.core.nodes.snapshots();
    let healthy_nodes = snaps.iter().filter(|n| n.healthy).count();
    let degraded = !redis_ok || healthy_nodes == 0;
    let status = if db_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(ReadinessResponse {
            ready: db_ok,
            database: if db_ok { "healthy" } else { "unavailable" }.to_owned(),
            redis: if redis_ok { "healthy" } else { "degraded" }.to_owned(),
            audio_nodes_healthy: healthy_nodes,
            audio_nodes_total: snaps.len(),
            degraded,
            timestamp: Utc::now(),
        }),
    )
}

pub async fn metrics(State(state): State<ApiState>, headers: HeaderMap) -> Response {
    if let Some(expected) = &state.core.config.api.metrics_auth_token {
        let provided = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .unwrap_or("");
        if !constant_time_eq(provided, expected.expose_secret()) {
            return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
        }
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4")],
        render_prometheus_metrics(),
    )
        .into_response()
}

#[utoipa::path(get, path = "/api/v1/status", responses((status = 200, body = PublicStatusResponse)))]
pub async fn public_status(State(state): State<ApiState>) -> Json<PublicStatusResponse> {
    let db_ok = state.core.db.health_check().await;
    let redis_ok = state.core.cache.is_redis_healthy();
    let maint = state.core.is_maintenance();
    let nodes = state.core.nodes.snapshots();
    let status = if !db_ok {
        "outage"
    } else if maint {
        "maintenance"
    } else if !redis_ok {
        "degraded"
    } else {
        "operational"
    };
    Json(PublicStatusResponse {
        status: status.to_owned(),
        uptime_secs: state.core.uptime_secs(),
        active_guilds: 0,
        active_players: state.core.players.active_player_count() as u64,
        database_status: if db_ok { "healthy" } else { "unavailable" }.to_owned(),
        redis_status: if redis_ok { "healthy" } else { "degraded" }.to_owned(),
        maintenance_mode: maint,
        nodes,
        updated_at: Utc::now(),
    })
}

#[utoipa::path(get, path = "/api/v1/commands", responses((status = 200, body = Vec<CommandDocDto>)))]
pub async fn list_commands() -> Json<Vec<CommandDocDto>> {
    Json(command_docs())
}

// ==================== Discord OAuth2 + PKCE ====================

pub async fn oauth_login(State(state): State<ApiState>) -> Response {
    let oauth_state = generate_opaque_token(24);
    let (verifier, challenge) = generate_pkce_pair();
    state
        .core
        .cache
        .set_session_state(&format!("oauth:{oauth_state}"), &verifier, 300)
        .await;

    let mut url = match url::Url::parse("https://discord.com/api/oauth2/authorize") {
        Ok(u) => u,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, "OAuth config error").into_response(),
    };
    url.query_pairs_mut()
        .append_pair(
            "client_id",
            &state.core.config.discord.client_id.to_string(),
        )
        .append_pair("redirect_uri", &state.core.config.auth.oauth_redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", "identify guilds")
        .append_pair("state", &oauth_state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");

    Redirect::temporary(url.as_str()).into_response()
}

#[derive(Debug, Deserialize)]
pub struct OAuthCallbackQuery {
    pub code: String,
    pub state: String,
}

pub async fn oauth_callback(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Query(q): Query<OAuthCallbackQuery>,
) -> Response {
    let rid = req_id(&headers);
    let state_key = format!("oauth:{}", q.state);
    let Some(code_verifier) = state.core.cache.get_session_state(&state_key).await else {
        return json_error(
            RippleError::Security("Invalid or expired OAuth state parameter".to_owned()),
            rid,
        );
    };
    state.core.cache.delete_session_state(&state_key).await;

    let Some(client_secret) = &state.core.config.discord.client_secret else {
        return json_error(
            RippleError::ServiceUnavailable("OAuth2 client secret is not configured".to_owned()),
            rid,
        );
    };

    let token_resp = state
        .http
        .post("https://discord.com/api/v10/oauth2/token")
        .form(&[
            ("client_id", state.core.config.discord.client_id.to_string()),
            ("client_secret", client_secret.expose_secret().to_owned()),
            ("grant_type", "authorization_code".to_owned()),
            ("code", q.code),
            (
                "redirect_uri",
                state.core.config.auth.oauth_redirect_uri.clone(),
            ),
            ("code_verifier", code_verifier),
        ])
        .send()
        .await;

    let token_json: serde_json::Value = match token_resp {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
        _ => {
            return json_error(
                RippleError::Unauthorized("Discord OAuth token exchange failed".to_owned()),
                rid,
            )
        }
    };

    let Some(discord_access) = token_json.get("access_token").and_then(|v| v.as_str()) else {
        return json_error(
            RippleError::Unauthorized("Missing Discord access token".to_owned()),
            rid,
        );
    };

    let me_resp = state
        .http
        .get("https://discord.com/api/v10/users/@me")
        .bearer_auth(discord_access)
        .send()
        .await;
    let me: serde_json::Value = match me_resp {
        Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
        _ => {
            return json_error(
                RippleError::Unauthorized("Failed to fetch Discord user profile".to_owned()),
                rid,
            )
        }
    };

    let Some(uid_str) = me.get("id").and_then(|v| v.as_str()) else {
        return json_error(
            RippleError::Unauthorized("Invalid Discord user response".to_owned()),
            rid,
        );
    };
    let Ok(uid) = uid_str.parse::<u64>() else {
        return json_error(
            RippleError::Unauthorized("Invalid Discord user ID".to_owned()),
            rid,
        );
    };
    let username = me
        .get("username")
        .and_then(|v| v.as_str())
        .unwrap_or("Discord User");
    let global_name = me.get("global_name").and_then(|v| v.as_str());
    let avatar = me.get("avatar").and_then(|v| v.as_str());

    let _ = state
        .core
        .db
        .ensure_user(uid as i64, username, global_name, avatar)
        .await;

    let refresh_raw = generate_opaque_token(32);
    let refresh_hash = sha256_hex(&refresh_raw);
    let expires_at =
        Utc::now() + Duration::seconds(state.core.config.auth.refresh_token_expiration_secs as i64);
    let session = match state
        .core
        .db
        .create_session(uid as i64, &refresh_hash, None, None, expires_at)
        .await
    {
        Ok(s) => s,
        Err(e) => return json_error(e, rid),
    };

    let is_dev = state.core.config.is_developer(uid);
    let access_jwt =
        match state
            .jwt
            .issue_access_token(uid_str, username, is_dev, &session.id.to_string())
        {
            Ok(t) => t,
            Err(e) => return json_error(e, rid),
        };
    let csrf_tok = generate_opaque_token(16);

    let jar = jar
        .add(build_cookie(
            ACCESS_COOKIE,
            access_jwt,
            state.core.config.auth.jwt_expiration_secs as i64,
            true,
            &state,
        ))
        .add(build_cookie(
            REFRESH_COOKIE,
            refresh_raw,
            state.core.config.auth.refresh_token_expiration_secs as i64,
            true,
            &state,
        ))
        .add(build_cookie(
            CSRF_COOKIE,
            csrf_tok,
            state.core.config.auth.refresh_token_expiration_secs as i64,
            false,
            &state,
        ));

    let dest = format!("{}/dashboard", state.core.config.auth.dashboard_url);
    (jar, Redirect::temporary(&dest)).into_response()
}

pub async fn refresh_session(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let rid = req_id(&headers);
    let Some(refresh_cookie) = jar.get(REFRESH_COOKIE) else {
        return json_error(
            RippleError::Unauthorized("Missing refresh cookie".to_owned()),
            rid,
        );
    };
    let hash = sha256_hex(refresh_cookie.value());
    let Ok(Some(session)) = state.core.db.get_active_session_by_hash(&hash).await else {
        return json_error(
            RippleError::Unauthorized("Session expired or revoked".to_owned()),
            rid,
        );
    };
    let user = state.core.db.get_user(session.user_id).await.ok().flatten();
    let username = user.as_ref().map(|u| u.username.as_str()).unwrap_or("User");
    let is_dev = state.core.config.is_developer(session.user_id as u64);
    let jwt = match state.jwt.issue_access_token(
        &session.user_id.to_string(),
        username,
        is_dev,
        &session.id.to_string(),
    ) {
        Ok(t) => t,
        Err(e) => return json_error(e, rid),
    };
    let jar = jar.add(build_cookie(
        ACCESS_COOKIE,
        jwt,
        state.core.config.auth.jwt_expiration_secs as i64,
        true,
        &state,
    ));
    (jar, Json(serde_json::json!({ "ok": true }))).into_response()
}

pub async fn logout(State(state): State<ApiState>, jar: CookieJar) -> Response {
    if let Some(rc) = jar.get(REFRESH_COOKIE) {
        let hash = sha256_hex(rc.value());
        if let Ok(Some(s)) = state.core.db.get_active_session_by_hash(&hash).await {
            let _ = state.core.db.revoke_session(s.id).await;
        }
    }
    let jar = jar
        .remove(Cookie::from(ACCESS_COOKIE))
        .remove(Cookie::from(REFRESH_COOKIE))
        .remove(Cookie::from(CSRF_COOKIE));
    (jar, Json(serde_json::json!({ "ok": true }))).into_response()
}

#[utoipa::path(get, path = "/api/v1/auth/me", responses((status = 200, body = UserDto)))]
pub async fn get_me(State(state): State<ApiState>, headers: HeaderMap, jar: CookieJar) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(
            RippleError::Unauthorized("Invalid user claim".to_owned()),
            rid,
        );
    };
    match state.core.db.get_user(uid).await {
        Ok(Some(u)) => Json(UserDto {
            id: u.id.to_string(),
            username: u.username,
            global_name: u.global_name,
            avatar: u.avatar,
            is_developer: claims.is_dev,
            created_at: u.created_at,
        })
        .into_response(),
        Ok(None) => json_error(RippleError::NotFound("User not found".to_owned()), rid),
        Err(e) => json_error(e, rid),
    }
}

// ==================== Guilds & Settings ====================

#[utoipa::path(get, path = "/api/v1/guilds", responses((status = 200, body = Vec<GuildSummaryDto>)))]
pub async fn list_guilds(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let _ = claims;
    // Live Discord guild sync requires the stored user OAuth token; return empty vec cleanly when unavailable.
    let _ = discord_perms::can_manage_guild(0, false);
    Json(Vec::<GuildSummaryDto>::new()).into_response()
}

#[utoipa::path(get, path = "/api/v1/guilds/{guild_id}/config", responses((status = 200, body = GuildConfigDto)))]
pub async fn get_guild_config(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
) -> Response {
    let rid = req_id(&headers);
    if let Err(e) = extract_auth(&state, &headers, &jar) {
        return json_error(e, rid);
    }
    let Ok(gid) = guild_id.parse::<u64>() else {
        return json_error(RippleError::Validation("Invalid guild_id".to_owned()), rid);
    };
    Json(state.core.get_guild_config(gid).await).into_response()
}

#[utoipa::path(patch, path = "/api/v1/guilds/{guild_id}/config", request_body = UpdateGuildConfigRequest, responses((status = 200, body = GuildConfigDto)))]
pub async fn update_guild_config(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
    Json(mut payload): Json<UpdateGuildConfigRequest>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(gid) = guild_id.parse::<u64>() else {
        return json_error(RippleError::Validation("Invalid guild_id".to_owned()), rid);
    };
    if let Some(p) = &payload.prefix {
        match validate_prefix(p) {
            Ok(clean) => payload.prefix = Some(clean),
            Err(e) => return json_error(e, rid),
        }
    }
    match state
        .core
        .db
        .update_guild_settings(gid as i64, &payload)
        .await
    {
        Ok(updated) => {
            state.core.cache.invalidate_guild_config(gid).await;
            state.core.cache.set_guild_config(gid, &updated).await;
            if let Ok(uid) = claims.sub.parse::<u64>() {
                state.core.record_audit_async(
                    Some(gid),
                    uid,
                    "update_guild_config",
                    "api",
                    None,
                    serde_json::json!({ "request_id": rid }),
                );
            }
            Json(updated).into_response()
        }
        Err(e) => json_error(e, rid),
    }
}

#[utoipa::path(get, path = "/api/v1/guilds/{guild_id}/player", responses((status = 200, body = PlayerSnapshot)))]
pub async fn get_player_state(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
) -> Response {
    let rid = req_id(&headers);
    if let Err(e) = extract_auth(&state, &headers, &jar) {
        return json_error(e, rid);
    }
    let Ok(gid) = guild_id.parse::<u64>() else {
        return json_error(RippleError::Validation("Invalid guild_id".to_owned()), rid);
    };
    if let Some(snap) = state.core.cache.get_player_snapshot(gid).await {
        return Json(snap).into_response();
    }
    Json(PlayerSnapshot::empty(guild_id)).into_response()
}

#[utoipa::path(post, path = "/api/v1/guilds/{guild_id}/player/action", request_body = PlaybackActionRequest, responses((status = 200, body = ActionAckResponse)))]
pub async fn dispatch_playback_action(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
    Json(action): Json<PlaybackActionRequest>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    if !state.check_rate_limit(&format!("play:{}:{}", claims.sub, guild_id)) {
        return json_error(
            RippleError::RateLimited {
                retry_after_secs: 10,
            },
            rid,
        );
    }
    let idempotency_key = headers
        .get("x-idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let env = IpcCommandEnvelope {
        command_id: Uuid::now_v7().to_string(),
        idempotency_key,
        guild_id,
        actor_id: claims.sub,
        actor_name: claims.username,
        action,
        issued_at: Utc::now(),
    };
    if let Err(e) = state.core.ipc.dispatch_command(env).await {
        return json_error(RippleError::ServiceUnavailable(e), rid);
    }
    Json(ActionAckResponse {
        ok: true,
        message: "Playback command dispatched to authoritative guild player.".to_owned(),
        player: None,
    })
    .into_response()
}

// ==================== User Library ====================

#[utoipa::path(get, path = "/api/v1/playlists", responses((status = 200, body = Vec<PlaylistDto>)))]
pub async fn list_playlists(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    match state.core.db.list_user_playlists(uid).await {
        Ok(rows) => Json(
            rows.into_iter()
                .map(|r| PlaylistDto {
                    id: r.id.to_string(),
                    owner_id: r.owner_id.to_string(),
                    name: r.name,
                    description: r.description,
                    is_public: r.is_public,
                    share_code: r.share_code,
                    track_count: r.track_count,
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(e) => json_error(e, rid),
    }
}

#[utoipa::path(post, path = "/api/v1/playlists", request_body = CreatePlaylistRequest, responses((status = 201, body = PlaylistDto)))]
pub async fn create_playlist(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<CreatePlaylistRequest>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    match state
        .core
        .db
        .create_playlist(
            uid,
            &req.name,
            req.description.as_deref(),
            req.is_public.unwrap_or(false),
        )
        .await
    {
        Ok(r) => (
            StatusCode::CREATED,
            Json(PlaylistDto {
                id: r.id.to_string(),
                owner_id: r.owner_id.to_string(),
                name: r.name,
                description: r.description,
                is_public: r.is_public,
                share_code: r.share_code,
                track_count: r.track_count,
                created_at: r.created_at,
                updated_at: r.updated_at,
            }),
        )
            .into_response(),
        Err(e) => json_error(e, rid),
    }
}

pub async fn delete_playlist(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(playlist_id): Path<Uuid>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    match state.core.db.delete_playlist(uid, playlist_id).await {
        Ok(true) => Json(serde_json::json!({ "ok": true })).into_response(),
        Ok(false) => json_error(RippleError::NotFound("Playlist not found".to_owned()), rid),
        Err(e) => json_error(e, rid),
    }
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    pub page: Option<u32>,
    pub per_page: Option<u32>,
}

#[utoipa::path(get, path = "/api/v1/favorites", responses((status = 200, body = PaginatedResponse<FavoriteTrackDto>)))]
pub async fn list_favorites(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Query(q): Query<PageQuery>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(20).clamp(1, 100);
    let offset = ((page - 1) * per_page) as i64;
    match state
        .core
        .db
        .list_favorites(uid, per_page as i64, offset)
        .await
    {
        Ok(rows) => {
            let total = rows.len() as i64;
            let items = rows
                .into_iter()
                .map(|r| FavoriteTrackDto {
                    id: r.id.to_string(),
                    track_identifier: r.track_identifier,
                    title: r.title,
                    author: r.author,
                    length_ms: r.length_ms,
                    uri: r.uri,
                    artwork_url: r.artwork_url,
                    source: r.source,
                    created_at: r.created_at,
                })
                .collect();
            Json(PaginatedResponse::new(items, total, page, per_page)).into_response()
        }
        Err(e) => json_error(e, rid),
    }
}

pub async fn delete_favorite(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(favorite_id): Path<Uuid>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    match state.core.db.remove_favorite(uid, favorite_id).await {
        Ok(true) => Json(serde_json::json!({ "ok": true })).into_response(),
        Ok(false) => json_error(RippleError::NotFound("Favorite not found".to_owned()), rid),
        Err(e) => json_error(e, rid),
    }
}

#[utoipa::path(get, path = "/api/v1/history", responses((status = 200, body = PaginatedResponse<ListeningHistoryDto>)))]
pub async fn list_history(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Query(q): Query<PageQuery>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(20).clamp(1, 100);
    let offset = ((page - 1) * per_page) as i64;
    match state
        .core
        .db
        .list_history(uid, per_page as i64, offset)
        .await
    {
        Ok(rows) => {
            let total = rows.len() as i64;
            let items = rows
                .into_iter()
                .map(|r| ListeningHistoryDto {
                    id: r.id.to_string(),
                    guild_id: r.guild_id.to_string(),
                    track_identifier: r.track_identifier,
                    title: r.title,
                    author: r.author,
                    length_ms: r.length_ms,
                    source: r.source,
                    played_at: r.played_at,
                })
                .collect();
            Json(PaginatedResponse::new(items, total, page, per_page)).into_response()
        }
        Err(e) => json_error(e, rid),
    }
}

#[utoipa::path(get, path = "/api/v1/stats", responses((status = 200, body = UserStatsDto)))]
pub async fn get_user_stats(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(uid) = claims.sub.parse::<i64>() else {
        return json_error(RippleError::Unauthorized("Invalid user".to_owned()), rid);
    };
    match state.core.db.get_user_stats(uid).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => json_error(e, rid),
    }
}

#[utoipa::path(get, path = "/api/v1/guilds/{guild_id}/audit-logs", responses((status = 200, body = Vec<AuditLogDto>)))]
pub async fn list_guild_audit_logs(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    let Ok(gid) = guild_id.parse::<u64>() else {
        return json_error(RippleError::Validation("Invalid guild_id".to_owned()), rid);
    };
    let uid = claims.sub.parse::<u64>().unwrap_or(0);
    // Centralized feature check: 7-day retention on Free vs 90-day on Premium / Bot Owner.
    let retention_days = state
        .core
        .entitlements
        .effective_log_retention_days(uid, gid)
        .await;
    match state
        .core
        .db
        .list_audit_logs_within_days(gid as i64, retention_days, 50, 0)
        .await
    {
        Ok(rows) => Json(
            rows.into_iter()
                .map(|r| AuditLogDto {
                    id: r.id.to_string(),
                    guild_id: r.guild_id.map(|g| g.to_string()),
                    actor_id: r.actor_id.to_string(),
                    action: r.action,
                    source: r.source,
                    target: r.target,
                    metadata: r.metadata,
                    created_at: r.created_at,
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Err(e) => json_error(e, rid),
    }
}

// ==================== Developer Admin ====================

#[utoipa::path(get, path = "/api/v1/admin/overview", responses((status = 200, body = serde_json::Value)))]
pub async fn admin_overview(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    if !claims.is_dev {
        return json_error(
            RippleError::Forbidden("Developer access required".to_owned()),
            rid,
        );
    }
    Json(serde_json::json!({
        "instance_id": state.core.instance_id,
        "uptime_secs": state.core.uptime_secs(),
        "maintenance_mode": state.core.is_maintenance(),
        "redis_healthy": state.core.cache.is_redis_healthy(),
        "database_healthy": state.core.db.health_check().await,
        "active_ws_connections": state.active_ws(),
        "nodes": state.core.nodes.snapshots(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct MaintenanceReq {
    pub enabled: bool,
    pub reason: Option<String>,
}

pub async fn admin_set_maintenance(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<MaintenanceReq>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    if !claims.is_dev {
        return json_error(
            RippleError::Forbidden("Developer access required".to_owned()),
            rid,
        );
    }
    let uid = claims.sub.parse::<u64>().unwrap_or(0);
    match state
        .core
        .set_maintenance(req.enabled, req.reason.as_deref(), uid)
        .await
    {
        Ok(()) => {
            Json(serde_json::json!({ "ok": true, "maintenance_mode": req.enabled })).into_response()
        }
        Err(e) => json_error(e, rid),
    }
}

#[derive(Debug, Deserialize)]
pub struct BlacklistReq {
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub reason: Option<String>,
}

pub async fn admin_blacklist(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<BlacklistReq>,
) -> Response {
    let rid = req_id(&headers);
    let claims = match extract_auth(&state, &headers, &jar) {
        Ok(c) => c,
        Err(e) => return json_error(e, rid),
    };
    if !claims.is_dev {
        return json_error(
            RippleError::Forbidden("Developer access required".to_owned()),
            rid,
        );
    }
    let Ok(tid) = req.target_id.parse::<i64>() else {
        return json_error(RippleError::Validation("Invalid target_id".to_owned()), rid);
    };
    let uid = claims.sub.parse::<i64>().unwrap_or(0);
    let res = if req.action == "add" {
        state
            .core
            .db
            .add_blacklist(
                &req.target_type,
                tid,
                req.reason.as_deref().unwrap_or("Policy violation"),
                uid,
                None,
            )
            .await
    } else {
        state
            .core
            .db
            .remove_blacklist(&req.target_type, tid)
            .await
            .map(|_| ())
    };
    match res {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => json_error(e, rid),
    }
}
