# Security Policy

## Controls Implemented

- **Authentication**: Discord OAuth2 Authorization Code Flow with `state` validation and PKCE (`S256`), short-lived HS256 JWT access tokens (`HttpOnly`, `SameSite=Lax`, `Secure` in prod), opaque SHA-256 hashed refresh sessions stored in PostgreSQL.
- **Authorization**: Server-side role/permission checks on all guild mutations, DJ-gated playback controls, developer-only maintenance/blacklist/admin endpoints.
- **SSRF Mitigation**: All user-supplied direct audio URLs are parsed, restricted to `http`/`https`, rejected if containing credentials or internal hostnames, DNS-resolved, and blocked if matching private, loopback, link-local, CGNAT, documentation, multicast, unspecified, or cloud metadata IPs. HTTP redirects are disabled on the Lavalink client.
- **Secret Redaction**: `SecretString` redacts credentials in `Debug`, `Display`, and `Serialize`. `redact_sensitive_text` scrubs tokens/passwords from error/log text.
- **API Hardening**: Body size limits, 30s timeouts, per-route rate limiting, strict CORS allow-list, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy`, `X-Request-Id` propagation, and optional Bearer token protection on `/metrics`.
- **Unsafe Rust**: `#![forbid(unsafe_code)]` enforced workspace-wide via Cargo lints.

## Reporting Vulnerabilities

Do not open public issues for security vulnerabilities. Report privately to the Ripple maintainers with reproduction steps and affected versions.
