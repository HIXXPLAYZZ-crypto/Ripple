//! Authenticated internal entitlement-management service interface prepared for
//! a future independent premium-management bot.
//!
//! Security:
//! - NEVER exposes unauthenticated endpoints.
//! - Requires `Authorization: Bearer <PREMIUM_ADMIN_TOKEN>` (constant-time verified)
//!   OR an authenticated root bot-owner JWT.
//! - Fails closed (503) if `PREMIUM_ADMIN_TOKEN` is unset and no root owner JWT is provided.
//! - Does NOT implement payments or a separate management bot.

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::CookieJar;
use chrono::{Duration, Utc};
use ripple_security::constant_time_eq;
use ripple_telemetry::new_correlation_id;
use ripple_types::{
    ApiErrorBody, ApiErrorResponse, EntitlementMutationRequest, EntitlementStatus,
    ExtendEntitlementRequest, FeatureDefinitionDto, FeatureId, GrantEntitlementRequest,
    ManageBotOwnerRequest, RippleError, SyncFeatureOverrideRequest, FEATURE_REGISTRY,
};

use crate::state::{ApiState, ACCESS_COOKIE};

fn err_resp(err: RippleError, headers: &HeaderMap) -> Response {
    let rid = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_else(new_correlation_id);
    let status =
        StatusCode::from_u16(err.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (
        status,
        Json(ApiErrorResponse {
            error: ApiErrorBody {
                code: err.code().to_owned(),
                message: err.public_message(),
                request_id: rid,
                retry_after_secs: None,
            },
        }),
    )
        .into_response()
}

/// Authorizes internal management calls using either:
/// 1. `Authorization: Bearer <PREMIUM_ADMIN_TOKEN>` (constant-time check), OR
/// 2. Root bot-owner JWT (checked strictly against trusted root config, never guild owner).
async fn authorize_internal_service(
    state: &ApiState,
    headers: &HeaderMap,
    jar: &CookieJar,
) -> Result<i64, RippleError> {
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(tok) = auth.strip_prefix("Bearer ").map(str::trim) {
            if let Some(expected) = &state.core.config.premium.admin_token {
                if !expected.is_empty() && constant_time_eq(tok, expected.expose_secret()) {
                    return Ok(0); // authenticated internal service identity
                }
            }
            if let Ok(claims) = state.jwt.verify_access_token(tok) {
                if let Ok(uid) = claims.sub.parse::<u64>() {
                    if state.core.config.is_root_bot_owner(uid) {
                        return Ok(uid as i64);
                    }
                    return Err(RippleError::Forbidden(
                        "Root bot-owner or service token required.".to_owned(),
                    ));
                }
            }
        }
    }

    if let Some(cookie) = jar.get(ACCESS_COOKIE) {
        if let Ok(claims) = state.jwt.verify_access_token(cookie.value()) {
            if let Ok(uid) = claims.sub.parse::<u64>() {
                if state.core.config.is_root_bot_owner(uid) {
                    return Ok(uid as i64);
                }
            }
        }
    }

    if state.core.config.premium.admin_token.is_none() {
        return Err(RippleError::ServiceUnavailable(
            "Internal entitlement management token is not configured.".to_owned(),
        ));
    }
    Err(RippleError::Unauthorized(
        "Valid internal service token or root bot-owner session required.".to_owned(),
    ))
}

/// Public (authenticated user) endpoint listing the centralized feature registry.
pub async fn list_feature_registry() -> Json<Vec<FeatureDefinitionDto>> {
    let items = FEATURE_REGISTRY.iter().map(|f| f.to_dto()).collect();
    Json(items)
}

/// Authenticated endpoint returning a guild's current entitlement status.
pub async fn get_guild_entitlement_public(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
) -> Response {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));
    let tok = auth_header
        .map(str::to_owned)
        .or_else(|| jar.get(ACCESS_COOKIE).map(|c| c.value().to_owned()));
    let Some(t) = tok else {
        return err_resp(
            RippleError::Unauthorized("Authentication required".to_owned()),
            &headers,
        );
    };
    if state.jwt.verify_access_token(&t).is_err() {
        return err_resp(
            RippleError::Unauthorized("Invalid token".to_owned()),
            &headers,
        );
    }
    let Ok(gid) = guild_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid guild_id".to_owned()),
            &headers,
        );
    };
    match state
        .core
        .entitlements
        .get_guild_entitlement_safe(gid)
        .await
    {
        Ok(dto) => Json(dto).into_response(),
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_get_guild_entitlement(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(guild_id): Path<String>,
) -> Response {
    if let Err(e) = authorize_internal_service(&state, &headers, &jar).await {
        return err_resp(e, &headers);
    }
    let Ok(gid) = guild_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid guild_id".to_owned()),
            &headers,
        );
    };
    match state
        .core
        .entitlements
        .get_guild_entitlement_safe(gid)
        .await
    {
        Ok(dto) => Json(dto).into_response(),
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_grant_entitlement(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<GrantEntitlementRequest>,
) -> Response {
    let actor = match authorize_internal_service(&state, &headers, &jar).await {
        Ok(a) => a,
        Err(e) => return err_resp(e, &headers),
    };
    let Ok(gid) = req.guild_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid guild_id".to_owned()),
            &headers,
        );
    };
    let granted_by = req.granted_by.parse::<i64>().unwrap_or(actor);
    let (status, expires_at) = if req.lifetime == Some(true) {
        (EntitlementStatus::Lifetime, None)
    } else {
        let secs = req.duration_secs.unwrap_or(30 * 86_400).max(60);
        (
            EntitlementStatus::Active,
            Some(Utc::now() + Duration::seconds(secs)),
        )
    };

    match state
        .core
        .db
        .grant_guild_entitlement(
            gid as i64,
            req.tier,
            status,
            expires_at,
            &req.source,
            granted_by,
            req.reason.as_deref(),
        )
        .await
    {
        Ok(dto) => {
            state.core.entitlements.invalidate_guild(gid).await;
            Json(dto).into_response()
        }
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_extend_entitlement(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<ExtendEntitlementRequest>,
) -> Response {
    let actor = match authorize_internal_service(&state, &headers, &jar).await {
        Ok(a) => a,
        Err(e) => return err_resp(e, &headers),
    };
    let Ok(gid) = req.guild_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid guild_id".to_owned()),
            &headers,
        );
    };
    let actor_id = req.actor_id.parse::<i64>().unwrap_or(actor);
    match state
        .core
        .db
        .extend_guild_entitlement(
            gid as i64,
            req.additional_secs,
            actor_id,
            req.reason.as_deref(),
        )
        .await
    {
        Ok(dto) => {
            state.core.entitlements.invalidate_guild(gid).await;
            Json(dto).into_response()
        }
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_revoke_entitlement(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<EntitlementMutationRequest>,
) -> Response {
    mutate_status(
        state,
        headers,
        jar,
        req,
        EntitlementStatus::Revoked,
        "revoke_entitlement",
    )
    .await
}

pub async fn internal_suspend_entitlement(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<EntitlementMutationRequest>,
) -> Response {
    mutate_status(
        state,
        headers,
        jar,
        req,
        EntitlementStatus::Suspended,
        "suspend_entitlement",
    )
    .await
}

pub async fn internal_resume_entitlement(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<EntitlementMutationRequest>,
) -> Response {
    mutate_status(
        state,
        headers,
        jar,
        req,
        EntitlementStatus::Active,
        "resume_entitlement",
    )
    .await
}

async fn mutate_status(
    state: ApiState,
    headers: HeaderMap,
    jar: CookieJar,
    req: EntitlementMutationRequest,
    status: EntitlementStatus,
    action: &str,
) -> Response {
    let actor = match authorize_internal_service(&state, &headers, &jar).await {
        Ok(a) => a,
        Err(e) => return err_resp(e, &headers),
    };
    let Ok(gid) = req.guild_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid guild_id".to_owned()),
            &headers,
        );
    };
    let actor_id = req.actor_id.parse::<i64>().unwrap_or(actor);
    match state
        .core
        .db
        .set_guild_entitlement_status(gid as i64, status, action, actor_id, req.reason.as_deref())
        .await
    {
        Ok(dto) => {
            state.core.entitlements.invalidate_guild(gid).await;
            Json(dto).into_response()
        }
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_grant_bot_owner(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<ManageBotOwnerRequest>,
) -> Response {
    let actor = match authorize_internal_service(&state, &headers, &jar).await {
        Ok(a) => a,
        Err(e) => return err_resp(e, &headers),
    };
    let Ok(uid) = req.user_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid user_id".to_owned()),
            &headers,
        );
    };
    let role = req.role.as_deref().unwrap_or("delegated");
    // Only root service/owner can assign `root` role.
    let actor_id = req.actor_id.parse::<i64>().unwrap_or(actor);
    match state
        .core
        .db
        .upsert_authorized_bot_owner(uid as i64, role, actor_id, req.reason.as_deref())
        .await
    {
        Ok(dto) => {
            state.core.entitlements.invalidate_owner(uid).await;
            Json(dto).into_response()
        }
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_revoke_bot_owner(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Path(user_id): Path<String>,
) -> Response {
    let actor = match authorize_internal_service(&state, &headers, &jar).await {
        Ok(a) => a,
        Err(e) => return err_resp(e, &headers),
    };
    let Ok(uid) = user_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid user_id".to_owned()),
            &headers,
        );
    };
    match state
        .core
        .db
        .revoke_authorized_bot_owner(uid as i64, actor, Some("Revoked via internal service"))
        .await
    {
        Ok(removed) => {
            state.core.entitlements.invalidate_owner(uid).await;
            Json(serde_json::json!({ "ok": true, "revoked": removed })).into_response()
        }
        Err(e) => err_resp(e, &headers),
    }
}

pub async fn internal_sync_feature_override(
    State(state): State<ApiState>,
    headers: HeaderMap,
    jar: CookieJar,
    Json(req): Json<SyncFeatureOverrideRequest>,
) -> Response {
    let actor = match authorize_internal_service(&state, &headers, &jar).await {
        Ok(a) => a,
        Err(e) => return err_resp(e, &headers),
    };
    let Ok(gid) = req.guild_id.parse::<u64>() else {
        return err_resp(
            RippleError::Validation("Invalid guild_id".to_owned()),
            &headers,
        );
    };
    if FeatureId::from_key(&req.feature_id).is_none() {
        return err_resp(
            RippleError::Validation(format!("Unknown feature_id '{}'", req.feature_id)),
            &headers,
        );
    }
    let actor_id = req.actor_id.parse::<i64>().unwrap_or(actor);
    match state
        .core
        .db
        .upsert_feature_override(
            gid as i64,
            &req.feature_id,
            req.enabled,
            req.custom_limit,
            req.reason.as_deref(),
            actor_id,
            req.expires_at,
        )
        .await
    {
        Ok(dto) => {
            state
                .core
                .entitlements
                .invalidate_override(gid, &req.feature_id)
                .await;
            Json(dto).into_response()
        }
        Err(e) => err_resp(e, &headers),
    }
}
