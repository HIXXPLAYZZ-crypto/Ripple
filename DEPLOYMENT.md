# Deployment Guide

## Production Stack (Docker Compose)

Only `ripple-api` (`4000`) and `ripple-dashboard` (`3000`) expose public ports by default. PostgreSQL, Redis, and Lavalink reside strictly on the internal `ripple-internal` Docker network.

```bash
# Copy and configure environment secrets
cp .env.example .env

# Build and start core services
docker compose up -d --build

# Start with optional Prometheus + Grafana monitoring profile
docker compose --profile monitoring up -d

# Apply migrations
cargo xtask migrate

# Deploy global slash commands
cargo xtask deploy-commands --global
```

## Day-2 Operations

```bash
# Status & resources
docker compose ps
docker stats

# Logs
docker compose logs -f --tail 100 ripple-bot ripple-api

# Restart a single service
docker compose restart ripple-bot

# Update & redeploy
git pull && docker compose up -d --build

# Database backup & restore
./scripts/backup-db.sh ./backups/ripple.sql.gz
./scripts/restore-db.sh ./backups/ripple.sql.gz

# Rollback
git checkout <previous-tag> && docker compose up -d --build
```

## Reverse Proxy & TLS

Terminate TLS with Caddy or Nginx in front of `127.0.0.1:3000` (dashboard) and `127.0.0.1:4000` (API + `/ws` with WebSocket upgrade headers). Set `COOKIE_SECURE=true`, `ENVIRONMENT=production`, and exact `API_CORS_ORIGINS`.
