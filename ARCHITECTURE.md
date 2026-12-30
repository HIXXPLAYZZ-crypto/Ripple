# Architecture Overview

Ripple is organized as a modular Cargo workspace paired with an independent Next.js App Router dashboard and Lavalink v4 audio service.

## Workspace Crates

| Crate | Responsibility |
| --- | --- |
| `ripple-types` | Shared domain types, IDs, redacted `SecretString`, error envelope, 3×5 panel button constants, WS protocol, OpenAPI DTOs |
| `ripple-config` | Strongly typed validated environment loader (multiple Lavalink nodes, IPv6, URL-encoded creds, optional providers) |
| `ripple-security` | JWT HS256, OAuth2 PKCE (S256), constant-time comparisons, HMAC, SSRF DNS/IP validator, prefix sanitization, log redaction |
| `ripple-telemetry` | Structured tracing (JSON/compact) and bounded-cardinality Prometheus metrics registry |
| `ripple-database` | PostgreSQL SQLx pool with bounded connections, query timeouts, backoff recovery, `ensure_guild`/`ensure_user`, 17 entities, retention cleanup |
| `ripple-cache` | Moka bounded local cache + Redis with circuit breaker, 60s guild config TTL, write-through invalidation, cooldowns, idempotency, distributed ownership leases |
| `ripple-ipc` | Redis Streams (`ripple:ipc:commands`) + Pub/Sub (`ripple:ipc:events`) with in-process broadcast fallback |
| `ripple-audio` | Lavalink v4 multi-node pool (scoring, circuit breakers, failover, session resuming), DSP filters, Spotify metadata-only matcher, authorized lyrics client, bounded Tokio `PlayerActor` |
| `ripple-components` | Signature Ripple 3×5 Control Panel builder, Filters/Voice Effects/Settings submenus & modals, panel edit coalescer |
| `ripple-commands` | 48-command declarative registry, prefix/mention/no-prefix parser, 10-step middleware pipeline, shared executor |
| `ripple-events` | Serenity `EventHandler` (sub-250ms deferred slash ack, autocomplete, component/modal routing, empty-content intent diagnostics, interaction dedup) |
| `ripple-core` | Service orchestrator combining DB, cache, IPC, audio, Spotify, lyrics, maintenance state, and background monitors |

## Applications

- `apps/bot` — Serenity Discord bot (autosharded), IPC command consumer, internal `/health` + `/metrics` server
- `apps/api` — Axum + Tower REST API (`/api/v1`), OpenAPI (`/api/v1/openapi.json`), authenticated `/ws`, `/health`, `/ready`, `/metrics`
- `apps/worker` — Background maintenance worker (hourly retention cleanup, node health & Redis recovery probes)
- `apps/dashboard` — Next.js App Router + TypeScript + Tailwind CSS v4 + Motion dashboard (10 routes)
- `xtask` — Cross-platform developer & ops CLI (`setup`, `dev`, `build`, `test`, `lint`, `migrate`, `deploy-commands`, `docker-up`, `docker-down`, `logs`, `health`)

## Concurrency & Split-Brain Prevention

Each active guild receives exactly **one** bounded Tokio `PlayerActor` task (`mpsc::channel(64)`). Queue mutations, skips, seeks, filters, and track transitions are serialized inside the actor with monotonically increasing `revision` and `fencing_token` checks. Distributed guild ownership leases are coordinated via Redis Lua atomic scripts with PostgreSQL lease fallback when Redis is degraded.
