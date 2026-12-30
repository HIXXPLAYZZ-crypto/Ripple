/**
 * Idempotent PostgreSQL migration runner (`npm run migrate`).
 */

import { loadConfig } from '../src/config/index.js';
import { Database } from '../src/database/index.js';
import { createLogger } from '../src/monitoring/logger.js';

const config = loadConfig(process.env, 'migrate');
const logger = createLogger(config.logLevel);
const db = await Database.connect(config.database, null, logger);
try {
  await db.runMigrations();
  logger.info('Database migrations complete');
} finally {
  await db.close();
}
