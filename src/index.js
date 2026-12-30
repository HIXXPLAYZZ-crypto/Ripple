/**
 * Ripple main entrypoint (pure Node.js ESM).
 * Supports `RUN_MODE=all|bot|api|worker` (default `all`).
 * Handles SIGINT, SIGTERM, unhandled rejections, and graceful shutdown.
 */

import { createDiscordClient } from './client/index.js';
import { loadConfig } from './config/index.js';
import { createLogger } from './monitoring/logger.js';
import { createApiServer } from './services/api.js';
import { RippleCore } from './services/core.js';
import { startMaintenanceWorker } from './services/worker.js';

async function main() {
  const mode = (process.env.RUN_MODE || 'all').trim().toLowerCase();
  const config = loadConfig(process.env, mode);
  const logger = createLogger(config.logLevel);
  const core = await RippleCore.create(config, logger);

  let client = null;
  let apiServer = null;
  let stopWorker = null;
  let shuttingDown = false;

  async function shutdown(signal) {
    if (shuttingDown) return;
    shuttingDown = true;
    logger.info({ signal }, 'Shutting down Ripple gracefully');
    stopWorker?.();
    if (apiServer) {
      await new Promise((resolve) => apiServer.close(() => resolve()));
    }
    if (client) {
      try { await client.destroy(); } catch { /* ignore */ }
    }
    await core.shutdown();
    logger.info('Ripple shutdown complete');
    process.exit(0);
  }

  process.on('SIGINT', () => shutdown('SIGINT'));
  process.on('SIGTERM', () => shutdown('SIGTERM'));
  process.on('unhandledRejection', (reason) => {
    logger.error({ err: reason?.message || String(reason) }, 'Unhandled promise rejection');
  });
  process.on('uncaughtException', (err) => {
    logger.fatal({ err: err?.message || String(err) }, 'Uncaught exception');
    shutdown('uncaughtException');
  });

  if ((mode === 'api' || mode === 'all') && config.api.enabled) {
    apiServer = createApiServer(core);
    await new Promise((resolve, reject) => {
      apiServer.once('error', reject);
      apiServer.listen(config.api.port, config.api.host, () => {
        logger.info({ host: config.api.host, port: config.api.port }, 'Ripple REST API & WS listening');
        resolve();
      });
    });
  }

  if (mode === 'worker' || mode === 'all') {
    stopWorker = startMaintenanceWorker(core);
    logger.info('Ripple background maintenance worker started');
  }

  if (mode === 'bot' || mode === 'all') {
    client = createDiscordClient(core);
    await client.login(config.discord.token.expose());
  }
}

main().catch((err) => {
  process.stderr.write(`[Ripple fatal] ${err?.message || err}\n`);
  process.exit(1);
});
