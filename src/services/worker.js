/**
 * Background maintenance worker:
 * - Expires due guild Premium entitlements and invalidates caches immediately
 * - Enforces tier-aware audit log retention (7d Free vs 90d Premium)
 * - Cleans expired sessions and listening history (>180d)
 */

export function startMaintenanceWorker(core, intervalMs = 60 * 60 * 1000) {
  const logger = core.logger;

  async function runCycle() {
    if (!core.db) return;
    try {
      const expiredGuilds = await core.db.expireDueEntitlements();
      for (const gid of expiredGuilds) {
        await core.entitlements.invalidateGuild(gid);
        logger?.info({ guildId: gid }, 'Expired guild Premium entitlement');
      }
      const auditRes = await core.db.runTierAwareAuditRetention();
      const genRes = await core.db.runRetentionCleanup();
      logger?.info({ ...auditRes, ...genRes, expiredCount: expiredGuilds.length }, 'Completed worker retention cycle');
    } catch (err) {
      logger?.warn({ err: err.message }, 'Maintenance worker cycle encountered an error');
    }
  }

  const timer = setInterval(runCycle, intervalMs);
  timer.unref?.();
  runCycle().catch(() => {});
  return () => clearInterval(timer);
}
