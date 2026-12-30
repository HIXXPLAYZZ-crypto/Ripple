#!/usr/bin/env bash
set -euo pipefail
IN="${1:?Usage: ./scripts/restore-db.sh <backup.sql.gz>}"
gunzip -c "$IN" | docker compose exec -T postgres psql -U "${POSTGRES_USER:-ripple}" -d "${POSTGRES_DB:-ripple}"
echo "Restored database from $IN"
