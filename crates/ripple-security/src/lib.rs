//! Security primitives for Ripple:
//! - Short-lived JWT access tokens + opaque refresh token hashing
//! - OAuth2 state & PKCE (S256) generation and verification
//! - SSRF protection (blocking loopback, private, link-local, cloud metadata IPs)
//! - Prefix validation & sanitization
//! - Constant-time comparisons & secret redaction helpers

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use hmac::{Hmac, Mac};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore;
use ripple_types::{RippleError, RippleResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use subtle::ConstantTimeEq;
use url::Url;

pub mod discord_perms {
    pub const ADMINISTRATOR: u64 = 1 << 3;
    pub const MANAGE_GUILD: u64 = 1 << 5;

    pub fn can_manage_guild(permissions_bits: u64, is_owner: bool) -> bool {
        is_owner
            || (permissions_bits & ADMINISTRATOR) == ADMINISTRATOR
            || (permissions_bits & MANAGE_GUILD) == MANAGE_GUILD
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccessClaims {
    pub sub: String,
    pub username: String,
    pub is_dev: bool,
    pub sid: String,
    pub iat: usize,
    pub exp: usize,
    pub iss: String,
    pub aud: String,
}

#[derive(Clone)]
pub struct JwtManager {
    encoding_key: EncodingKey,
    decoding_key: DecodingKey,
    expiration_secs: u64,
    issuer: String,
    audience: String,
}

impl std::fmt::Debug for JwtManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtManager")
            .field("expiration_secs", &self.expiration_secs)
            .field("issuer", &self.issuer)
            .field("audience", &self.audience)
            .field("keys", &"[REDACTED]")
            .finish()
    }
}

impl JwtManager {
    pub fn new(secret: &str, expiration_secs: u64) -> RippleResult<Self> {
        if secret.len() < 32 {
            return Err(RippleError::Config(
                "JWT secret must be at least 32 bytes".to_owned(),
            ));
        }
        Ok(Self {
            encoding_key: EncodingKey::from_secret(secret.as_bytes()),
            decoding_key: DecodingKey::from_secret(secret.as_bytes()),
            expiration_secs,
            issuer: "ripple-api".to_owned(),
            audience: "ripple-dashboard".to_owned(),
        })
    }

    pub fn issue_access_token(
        &self,
        user_id: &str,
        username: &str,
        is_dev: bool,
        session_id: &str,
    ) -> RippleResult<String> {
        let now = Utc::now().timestamp() as usize;
        let claims = AccessClaims {
            sub: user_id.to_owned(),
            username: username.to_owned(),
            is_dev,
            sid: session_id.to_owned(),
            iat: now,
            exp: now + self.expiration_secs as usize,
            iss: self.issuer.clone(),
            aud: self.audience.clone(),
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding_key)
            .map_err(|e| RippleError::Internal(format!("JWT encode failed: {e}")))
    }

    pub fn verify_access_token(&self, token: &str) -> RippleResult<AccessClaims> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.audience]);
        validation.validate_exp = true;
        decode::<AccessClaims>(token, &self.decoding_key, &validation)
            .map(|data| data.claims)
            .map_err(|_| RippleError::Unauthorized("Invalid or expired session token".to_owned()))
    }
}

/// Cryptographically secure random URL-safe token generator.
pub fn generate_opaque_token(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

/// SHA-256 hex digest for hashing refresh tokens / session tokens before storing in DB.
pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(digest)
}

/// Constant-time string equality check (for CSRF tokens, state params, bearer tokens).
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

/// HMAC-SHA256 signing helper for OAuth state / CSRF verification.
pub fn hmac_sign_hex(secret: &str, payload: &str) -> RippleResult<String> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| RippleError::Internal("Invalid HMAC key".to_owned()))?;
    mac.update(payload.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Generate a PKCE `(code_verifier, code_challenge_s256)` pair for OAuth2 Authorization Code Flow.
pub fn generate_pkce_pair() -> (String, String) {
    let verifier = generate_opaque_token(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// Check if an IP address is private, loopback, link-local, multicast, unspecified, or metadata.
pub fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => is_disallowed_ipv6(v6),
    }
}

fn is_disallowed_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_unspecified()
        || ip.is_documentation()
        // CGNAT 100.64.0.0/10
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        // Benchmarking 198.18.0.0/15
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        // Cloud metadata explicit check (169.254.169.254 already covered by link_local)
        || o[0] == 0
}

fn is_disallowed_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_disallowed_ipv4(mapped);
    }
    let segs = ip.segments();
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Unique Local fc00::/7
        || (segs[0] & 0xfe00) == 0xfc00
        // Link-local fe80::/10
        || (segs[0] & 0xffc0) == 0xfe80
}

/// Validates a user-supplied URL against SSRF rules:
/// - Only allows `http` and `https`
/// - Rejects embedded userinfo credentials
/// - Blocks localhost, internal hostnames, and non-public IP literals
/// - Resolves DNS and rejects any record pointing to a private/loopback/link-local/metadata IP
pub async fn validate_external_url_ssrf(raw: &str) -> RippleResult<Url> {
    let url =
        Url::parse(raw.trim()).map_err(|e| RippleError::Validation(format!("Invalid URL: {e}")))?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err(RippleError::Security(
            "Only http and https URLs are permitted".to_owned(),
        ));
    }

    if !url.username().is_empty() || url.password().is_some() {
        return Err(RippleError::Security(
            "URLs with embedded credentials are not permitted".to_owned(),
        ));
    }

    let host_str = url
        .host_str()
        .ok_or_else(|| RippleError::Validation("URL is missing host".to_owned()))?;
    let lower_host = host_str.to_ascii_lowercase();

    if lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".internal")
        || lower_host == "metadata.google.internal"
    {
        return Err(RippleError::Security(
            "Internal hostnames are not permitted".to_owned(),
        ));
    }

    // Literal IP check
    let bare = host_str.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err(RippleError::Security(
                "Target IP address is blocked by SSRF policy".to_owned(),
            ));
        }
        return Ok(url);
    }

    // DNS resolution check
    let port = url.port_or_known_default().unwrap_or(443);
    let addrs = tokio::net::lookup_host((host_str, port))
        .await
        .map_err(|_| RippleError::Validation("Could not resolve host".to_owned()))?;

    let mut resolved_any = false;
    for sock in addrs {
        resolved_any = true;
        if is_disallowed_ip(sock.ip()) {
            return Err(RippleError::Security(
                "Resolved host IP is blocked by SSRF policy".to_owned(),
            ));
        }
    }

    if !resolved_any {
        return Err(RippleError::Validation(
            "Host did not resolve to any address".to_owned(),
        ));
    }

    Ok(url)
}

/// Validates a Discord guild prefix according to Ripple's rules:
/// - Trims surrounding whitespace
/// - Rejects internal whitespace
/// - Maximum 5 characters
/// - Supports explicit `"none"` or empty string (representing intentionally empty/no-prefix)
/// - Rejects unsafe control chars, `@everyone`, `@here`, or mention syntax
pub fn validate_prefix(raw: &str) -> RippleResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(String::new());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(RippleError::Validation(
            "Prefix cannot contain internal whitespace.".to_owned(),
        ));
    }
    if trimmed.chars().count() > 5 {
        return Err(RippleError::Validation(
            "Prefix cannot be longer than 5 characters.".to_owned(),
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(RippleError::Validation(
            "Prefix cannot contain control characters.".to_owned(),
        ));
    }
    if trimmed.contains("@everyone")
        || trimmed.contains("@here")
        || trimmed.contains("<@")
        || trimmed.contains("<#")
        || trimmed.contains("`")
    {
        return Err(RippleError::Validation(
            "Prefix contains disallowed Discord formatting or mention characters.".to_owned(),
        ));
    }
    Ok(trimmed.to_owned())
}

/// Redacts common secret patterns from log strings before emission.
pub fn redact_sensitive_text(input: &str) -> String {
    let mut out = input.to_owned();
    for needle in [
        "authorization:",
        "bearer ",
        "token=",
        "password=",
        "secret=",
    ] {
        let lower = out.to_ascii_lowercase();
        if let Some(pos) = lower.find(needle) {
            let start = pos + needle.len();
            let end = out[start..]
                .find(|c: char| c.is_whitespace() || c == '&' || c == ';' || c == ',')
                .map(|i| start + i)
                .unwrap_or(out.len());
            out.replace_range(start..end, "[REDACTED]");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_roundtrip() {
        let mgr = JwtManager::new(&"x".repeat(40), 900).unwrap();
        let tok = mgr
            .issue_access_token("123", "ripple", false, "sid-1")
            .unwrap();
        let claims = mgr.verify_access_token(&tok).unwrap();
        assert_eq!(claims.sub, "123");
        assert_eq!(claims.sid, "sid-1");
    }

    #[test]
    fn ssrf_blocks_private_and_metadata_ips() {
        assert!(is_disallowed_ip("127.0.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("10.0.0.5".parse().unwrap()));
        assert!(is_disallowed_ip("169.254.169.254".parse().unwrap()));
        assert!(is_disallowed_ip("192.168.1.1".parse().unwrap()));
        assert!(is_disallowed_ip("::1".parse().unwrap()));
        assert!(is_disallowed_ip("fe80::1".parse().unwrap()));
        assert!(is_disallowed_ip("fc00::1".parse().unwrap()));
        assert!(!is_disallowed_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_disallowed_ip("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn prefix_validation_rules() {
        assert_eq!(validate_prefix(" ! ").unwrap(), "!");
        assert_eq!(validate_prefix("none").unwrap(), "");
        assert_eq!(validate_prefix("").unwrap(), "");
        assert_eq!(validate_prefix("r!").unwrap(), "r!");
        assert!(validate_prefix("a b").is_err());
        assert!(validate_prefix("123456").is_err());
        assert!(validate_prefix("<@123").is_err());
    }

    #[test]
    fn redact_secrets() {
        let s = "GET /api?token=abc123&ok=1";
        let r = redact_sensitive_text(s);
        assert!(!r.contains("abc123"));
        assert!(r.contains("[REDACTED]"));
    }
}
