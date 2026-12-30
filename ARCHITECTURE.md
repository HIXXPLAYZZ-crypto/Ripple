# Architecture

Ripple runs as a single pure Node.js ESM codebase (`src/`) supporting `RUN_MODE=all|bot|api|worker`:

```
src/
  index.js                 # Entrypoint, graceful SIGINT/SIGTERM shutdown
  config/index.js          # Validated env config & RedactedValue
  security/index.js        # HS256 JWT, PKCE, constant-time compare, SSRF, prefix validation
  utils/                   # Formatting, duration parsing, redaction, RippleError
  monitoring/              # Pino logger, TelemetrySampler, ShardStatsRegistry, botstats embeds
  cache/index.js           # BoundedCache (LRU+TTL) + Redis circuit breaker/PubSub/Streams/Lua leases
  database/index.js        # pg.Pool repository covering all 17 core + 5 premium tables + migrations
  premium/                 # 53-feature registry + 7-step EntitlementService
  music/
    filters/index.js       # 10 Lavalink v4 DSP presets + voice effects builder
    sources/               # LavalinkNodePool (REST+WS failover) + Spotify/Lyrics clients
    player/index.js        # Per-guild serialized actor (bounded mailbox, revisioned state)
    dashboard/index.js     # Exact 3x5 button grid, embeds, submenus, modals, PanelCoordinator
  commands/                # Registry (49 commands), prefix parser, executor, music/utility/owner
  middleware/index.js      # 10-step shared middleware pipeline
  interactions/index.js    # Component, select menu, and modal handlers
  events/index.js          # Gateway events, raw voice forwarding, message & interaction dispatch
  services/                # RippleCore, panelSync (8-step reposition), REST API + WS, worker
  client/index.js          # discord.js Client with bounded cache limits & sweepers
```

External infrastructure services: PostgreSQL 16, Redis 7 (optional), Lavalink v4, optional Prometheus/Grafana.
