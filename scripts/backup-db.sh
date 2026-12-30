#!/usr/bin/env bash
set -euo pipefail
STAMP="$(date +%Y%m%d_%H%M%S)"
OUT="${1:-./backups/ripple_${STAMP}.sql.gz}"
mkdir -p "$(dirname "$OUT")"
docker compose exec -T postgres pg_dump -U "${POSTGRES_USER:-ripple}" "${POSTGRES_DB:-ripple}" | gzip > "$OUT"
echo "Backup written to $OUT"
