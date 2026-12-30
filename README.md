# Ripple — Distributed Discord Music Ecosystem

Ripple is a production-grade, distributed Discord music ecosystem built with **Rust** (`tokio`, `serenity`, `axum`, `sqlx`, `redis`, `moka`), **Lavalink v4**, **PostgreSQL**, **Redis**, and a **Next.js App Router** dashboard.

## Highlights

- **48 Top-Level Commands** (28 Music, 9 Configuration, 1 Playlist w/ 7 subcommands, 4 User, 6 Administration) sharing a single `CommandContext`, 10-step middleware pipeline, and executor across Slash, Prefix, Mention, and No-Prefix invocations.
- **Signature 3×5 Control Panel** with Now Playing embed, `"Select a suggested song"` menu, 15 stable unique versioned button IDs, DSP filters, Voice Effects modal, Settings submenu, and debounced (~6s) coalesced updates.
- **Bounded Tokio Player Actors** — one serialized actor per guild with fencing tokens, revisioned state, duplicate detection, atomic queue ops, stuck-track recovery, and idle cleanup.
- **Multi-Node Lavalink v4 Pool** with latency/load scoring, circuit breakers, session resumption, SSRF-safe URL resolution, and failover.
- **Tiered Caching & Degradation** — Moka bounded local cache + Redis with circuit breaker and safe local fallback.
- **Versioned Axum REST API (`/api/v1`) & WebSocket (`/ws`)** with OpenAPI schema (`/api/v1/openapi.json`), Discord OAuth2 + PKCE, short-lived JWT HttpOnly cookies, CSRF, CORS, rate limits, and security headers.
- **Next.js App Router Dashboard** with TypeScript, Tailwind CSS v4, Motion, interactive simulator, searchable live command docs, real-time WS player with drag-and-drop queue reordering, library, and developer admin console.

## Quick Start

```bash
# 1. Check toolchain, copy .env, and install dashboard dependencies
cargo xtask setup

# 2. Fill in .env (Discord token, client ID/secret, PostgreSQL, Redis, Lavalink, JWT/session secrets)

# 3. Launch infrastructure & run database migrations
docker compose up -d postgres redis lavalink
cargo xtask migrate

# 4. Deploy slash commands (guild-scoped in dev)
cargo xtask deploy-commands

# 5. Start Bot + API (:4000) + Dashboard (:3000)
cargo xtask dev
```

## Documentation

- [ARCHITECTURE.md](./ARCHITECTURE.md) — Crate boundaries, actor model, IPC, caching, and security architecture
- [DEPLOYMENT.md](./DEPLOYMENT.md) — Docker Compose, VPS ops, backups, restore, rollback, and monitoring
- [SECURITY.md](./SECURITY.md) — Threat model, SSRF/OAuth/JWT controls, secret redaction, reporting
- [CONTRIBUTING.md](./CONTRIBUTING.md) — Workflow, linting, testing, and PR guidelines
