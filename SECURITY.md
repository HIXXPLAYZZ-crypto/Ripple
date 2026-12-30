# Security Policy

- All credentials (`DISCORD_TOKEN`, `DATABASE_URL`, `REDIS_URL`, `JWT_SECRET`, `LAVALINK_NODE_*_PASSWORD`, `PREMIUM_ADMIN_TOKEN`) use `RedactedValue` and Pino field redaction.
- External audio URLs pass strict SSRF checks blocking private, loopback, link-local, CGNAT, cloud metadata, and IPv6 local addresses.
- Internal entitlement endpoints (`/api/v1/internal/entitlements/*`) fail closed (HTTP 503) when `PREMIUM_ADMIN_TOKEN` is unset and compare bearer tokens in constant time.
- Public `/botstats` responses never expose server IPs, internal hostnames, credentials, env vars, or filesystem paths.
- Report vulnerabilities privately to the repository maintainers.
