# Ripple

Production-grade Discord music ecosystem written in **pure Node.js ES modules** (`.js`, zero TypeScript, zero Rust, zero compilation step).

## Features

- **49 top-level commands** (28 Music, 10 Configuration including `panel`, 1 Playlist with 7 subcommands, 4 User including personal `stats`, 6 Administration including `botstats` with `detailed`, `live`, `shards`, `system`).
- **Prefix, mention, empty-prefix & no-prefix parsing** with strict precedence and guild persistence.
- **Persistent interactive Discord VC music dashboard** (`RIPPLE • MUSIC PLAYER`, `"Select a suggested song"` select menu, exact **3×5 button grid** = 15 unique versioned IDs, Filters/Voice Effects/Settings submenus & modals, 8-step atomic repositioning, 6s active-only progress worker, restart recovery).
- **Centralized premium feature gating** (53 registered features, `Available` vs `Planned`, 7-step `evaluateAuthorization`, bot-owner bypass excluding mandatory security & persistent guild automation, locked-feature embed, `/api/v1/internal/entitlements/*`).
- **Real system & shard telemetry** (`/botstats`, `botinfo`, `bi`, `status`) measuring process CPU%, RSS, peak RSS, cgroup v2/v1 limits, event-loop p99 delay, deduplicated shard stats, and Prometheus metrics at `/metrics`.
- **Native `node:http` REST API & `ws` WebSocket server** with Discord OAuth2 + PKCE, HS256 JWT cookies, rate limiting, SSRF validation, and security headers.
- **PostgreSQL + Redis/Moka-style bounded cache** preserving all existing SQL migrations (`migrations/0001..0003.sql`) with safe Redis degradation.

## Quick Start

```bash
cp .env.example .env
npm ci
npm run migrate
npm run deploy-commands
npm start
```

Direct start: `node src/index.js` (supports `RUN_MODE=all|bot|api|worker`).

## Scripts

- `npm start` — Run Ripple (`RUN_MODE=all` by default)
- `npm run dev` — Native `node --watch src/index.js`
- `npm test` — Native `node --test tests/*.test.js`
- `npm run lint` — Static syntax & safety checks
- `npm run check` — Command, panel, filter & feature-registry integrity checks
- `npm run migrate` — Apply SQL migrations idempotently
- `npm run deploy-commands` — Deploy slash commands (`--global` for global)
- `npm run bench` — Run honest local micro-benchmark

## Docker Deployment

```bash
docker compose up -d --build
# Optional Prometheus + Grafana monitoring profile:
docker compose --profile monitoring up -d
```

## Rollback to Original Rust Implementation

The original Rust workspace (and Next.js dashboard) is preserved untouched at Git tag `backup/rust-original`:

```bash
git checkout backup/rust-original
```
