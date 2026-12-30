use serde::{Deserialize, Serialize};
use thiserror::Error;
use utoipa::ToSchema;

#[derive(Debug, Error)]
pub enum RippleError {
    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Authentication required: {0}")]
    Unauthorized(String),

    #[error("Permission denied: {0}")]
    Forbidden(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Conflict: {0}")]
    Conflict(String),

    #[error("Rate limited. Retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },

    #[error("Service temporarily unavailable: {0}")]
    ServiceUnavailable(String),

    #[error("Database error: {0}")]
    Database(String),

    #[error("Cache error: {0}")]
    Cache(String),

    #[error("Audio engine error: {0}")]
    Audio(String),

    #[error("Discord error: {0}")]
    Discord(String),

    #[error("Security violation: {0}")]
    Security(String),

    #[error("Timeout: {0}")]
    Timeout(String),

    #[error("Maintenance mode is currently active")]
    Maintenance,

    #[error("Premium feature '{feature_name}' requires the {required_plan} plan (current: {current_plan})")]
    PremiumRequired {
        feature_id: String,
        feature_name: String,
        required_plan: String,
        current_plan: String,
    },

    #[error("Internal error: {0}")]
    Internal(String),
}

impl RippleError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "CONFIG_ERROR",
            Self::Validation(_) => "VALIDATION_ERROR",
            Self::Unauthorized(_) => "UNAUTHORIZED",
            Self::Forbidden(_) => "FORBIDDEN",
            Self::NotFound(_) => "NOT_FOUND",
            Self::Conflict(_) => "CONFLICT",
            Self::RateLimited { .. } => "RATE_LIMITED",
            Self::ServiceUnavailable(_) => "SERVICE_UNAVAILABLE",
            Self::Database(_) => "DATABASE_ERROR",
            Self::Cache(_) => "CACHE_ERROR",
            Self::Audio(_) => "AUDIO_ERROR",
            Self::Discord(_) => "DISCORD_ERROR",
            Self::Security(_) => "SECURITY_ERROR",
            Self::Timeout(_) => "TIMEOUT",
            Self::Maintenance => "MAINTENANCE",
            Self::PremiumRequired { .. } => "PREMIUM_REQUIRED",
            Self::Internal(_) => "INTERNAL_ERROR",
        }
    }

    pub fn http_status(&self) -> u16 {
        match self {
            Self::Validation(_) => 400,
            Self::Unauthorized(_) => 401,
            Self::PremiumRequired { .. } => 403,
            Self::Forbidden(_) | Self::Security(_) => 403,
            Self::NotFound(_) => 404,
            Self::Conflict(_) => 409,
            Self::RateLimited { .. } => 429,
            Self::Timeout(_) => 504,
            Self::ServiceUnavailable(_) | Self::Maintenance => 503,
            Self::Config(_)
            | Self::Database(_)
            | Self::Cache(_)
            | Self::Audio(_)
            | Self::Discord(_)
            | Self::Internal(_) => 500,
        }
    }

    /// Returns a safe client-facing message without internal stack traces or secrets.
    pub fn public_message(&self) -> String {
        match self {
            Self::Database(_) | Self::Cache(_) | Self::Internal(_) | Self::Config(_) => {
                "An internal service error occurred. Please try again later.".to_owned()
            }
            Self::Security(_) => "Request blocked by security policy.".to_owned(),
            other => other.to_string(),
        }
    }
}

/// Consistent JSON error envelope returned by the REST API.
#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ApiErrorResponse {
    pub error: ApiErrorBody,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
pub struct ApiErrorBody {
    pub code: String,
    pub message: String,
    pub request_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_secs: Option<u64>,
}

pub type RippleResult<T> = Result<T, RippleError>;
