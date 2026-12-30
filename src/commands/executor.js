/**
 * Unified command dispatcher executing the 10-step middleware pipeline
 * and routing to Music, Utility/User, or Administration handlers.
 */

import { runMiddleware } from '../middleware/index.js';
import { handleMusicCommand } from './music/index.js';
import { handleAdminCommand } from './owner/index.js';
import { handleUtilityCommand } from './utility/index.js';
import { CommandCategory } from './registry.js';

export async function executeCommand(core, spec, ctx, args = []) {
  await runMiddleware(core, spec, ctx);

  let result;
  if (spec.category === CommandCategory.MUSIC || spec.category === CommandCategory.PLAYLISTS) {
    result = await handleMusicCommand(core, spec.name, ctx, args);
  } else if (
    spec.category === CommandCategory.CONFIGURATION ||
    spec.category === CommandCategory.USER
  ) {
    result = await handleUtilityCommand(core, spec.name, ctx, args);
  } else {
    result = await handleAdminCommand(core, spec.name, ctx, args);
  }

  core.telemetry.commandExecutions += 1;

  if (spec.audit_logged) {
    core.recordAuditAsync({
      guildId: ctx.guildId,
      actorId: ctx.userId,
      action: spec.name,
      source: ctx.source || 'slash',
      target: args[0] || null,
      metadata: { arg_count: args.length },
      requestId: ctx.requestId || null,
    });
  }

  return result;
}
