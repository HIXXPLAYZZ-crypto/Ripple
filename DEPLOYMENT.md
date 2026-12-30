# Deployment Guide

## Prerequisites
- Node.js `>=22.0.0` (or Docker Engine + Docker Compose v2)
- PostgreSQL 16+, Lavalink v4, Redis 7+ (optional)

## VPS / Docker Compose Deployment
```bash
cp .env.example .env
# Edit .env with production secrets (JWT_SECRET, SESSION_SECRET, DISCORD_TOKEN, etc.)
docker compose up -d --build
docker compose --profile monitoring up -d   # Optional Prometheus + Grafana
docker compose logs -f ripple-bot ripple-api
```

## Database Backup & Restore
```bash
# Backup
docker exec ripple-postgres pg_dump -U ripple ripple > ripple_backup.sql
# Restore
cat ripple_backup.sql | docker exec -i ripple-postgres psql -U ripple ripple
```

## Important Safety Note
Never run the original Rust bot and the Node.js bot simultaneously using the same `DISCORD_TOKEN`.
