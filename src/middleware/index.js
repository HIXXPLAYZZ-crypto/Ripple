/**
 * 10-step unified command middleware pipeline shared by slash, prefix, and component execution.
 *
 * Order:
 * 1. Guild / context validation
 * 2. Blacklist & maintenance checks
 * 3. Allowed-channel validation
 * 4. Voice-channel validation
 * 5. Queue requirements
 * 6. DJ permissions
 * 7. User permissions
 * 8. Centralized premium feature gating
 * 9. Cooldown enforcement
 * 10. Command execution + async audit logging
 */

import { ExecutionContext } from '../premium/registry.js';
import { EntitlementService } from '../premium/service.js';
import { RippleError } from '../utils/errors.js';
import { PermissionLevel } from '../commands/registry.js';

export function hasUserPermission(ctx, required) {
  if (ctx.isDeveloper) return true;
  switch (required) {
    case PermissionLevel.EVERYONE: return true;
    case PermissionLevel.DJ: return ctx.isDj || ctx.canManageGuild;
    case PermissionLevel.MANAGE_GUILD: return ctx.canManageGuild;
    case PermissionLevel.ADMINISTRATOR: return ctx.isAdministrator || ctx.isGuildOwner;
    case PermissionLevel.GUILD_OWNER: return ctx.isGuildOwner;
    case PermissionLevel.DEVELOPER: return false;
    default: return false;
  }
}

export async function runMiddleware(core, spec, ctx) {
  // 1. Guild / context validation
  if (spec.guild_only && !ctx.guildId) {
    throw RippleError.validation('This command can only be used inside a Discord server.');
  }

  // 2. Blacklist & maintenance checks
  if (!ctx.isDeveloper) {
    if (!spec.bypass_maintenance && core.isMaintenance()) {
      throw RippleError.maintenance();
    }
    if (core.db) {
      const userBlocked = await core.db.isBlacklisted('user', ctx.userId).catch(() => false);
      if (userBlocked) throw RippleError.forbidden('You are currently restricted from using Ripple.');
      if (ctx.guildId) {
        const guildBlocked = await core.db.isBlacklisted('guild', ctx.guildId).catch(() => false);
        if (guildBlocked) throw RippleError.forbidden('This server is currently restricted from using Ripple.');
      }
    }
  }

  // Load guild config once for guild commands
  let guildCfg = null;
  if (ctx.guildId) {
    guildCfg = await core.getGuildConfig(ctx.guildId).catch(() => null);
    ctx.guildCfg = guildCfg;
    if (guildCfg && Array.isArray(guildCfg.dj_role_ids) && Array.isArray(ctx.memberRoleIds)) {
      ctx.isDj =
        ctx.isDj ||
        ctx.canManageGuild ||
        ctx.isDeveloper ||
        guildCfg.dj_role_ids.some((id) => ctx.memberRoleIds.includes(String(id)));
    }
  }

  // 3. Allowed-channel validation
  if (
    ctx.guildId &&
    guildCfg &&
    !spec.bypass_allowed_channels &&
    !ctx.canManageGuild &&
    !ctx.isDeveloper &&
    Array.isArray(guildCfg.allowed_channel_ids) &&
    guildCfg.allowed_channel_ids.length > 0 &&
    !guildCfg.allowed_channel_ids.includes(String(ctx.channelId))
  ) {
    throw RippleError.forbidden('Music commands are not allowed in this channel.');
  }

  // 4. Voice-channel validation
  const snap = ctx.guildId ? core.players.getSnapshot(ctx.guildId) : null;
  ctx.playerSnapshot = snap;
  if (spec.requires_voice && !ctx.userVoiceChannelId) {
    throw RippleError.validation('Join a voice channel first to use this command.');
  }
  if (
    spec.requires_same_voice &&
    snap?.connected &&
    snap.voice_channel_id &&
    ctx.userVoiceChannelId &&
    String(snap.voice_channel_id) !== String(ctx.userVoiceChannelId)
  ) {
    throw RippleError.validation('You must be in the same voice channel as Ripple.');
  }

  // 5. Queue requirement
  if (spec.requires_queue && (!snap || (!snap.current && snap.queue.length === 0))) {
    throw RippleError.conflict('Nothing is currently playing in this server.');
  }

  // 6. DJ permission check
  if (spec.requires_dj && guildCfg?.dj_mode && !ctx.isDj && !ctx.canManageGuild && !ctx.isDeveloper) {
    throw RippleError.forbidden('DJ mode is enabled. You need a DJ role or Manage Server permission.');
  }

  // 7. User permission check
  if (!hasUserPermission(ctx, spec.permission)) {
    throw RippleError.forbidden(`This command requires **${spec.permission}** permission.`);
  }

  // 8. Centralized premium feature gating (skipped only if command has no required_feature)
  if (spec.required_feature) {
    const execCtx =
      ctx.source === 'slash'
        ? ExecutionContext.SLASH
        : ctx.source === 'component'
          ? ExecutionContext.COMPONENT
          : ExecutionContext.PREFIX;
    const dec = await core.entitlements.authorizeWithContext({
      userId: ctx.userId,
      guildId: ctx.guildId,
      featureId: spec.required_feature,
      execCtx,
      mandatorySecurityOk: true,
    });
    EntitlementService.assertAllowed(dec);
  }

  // 9. Cooldown enforcement (developers bypass)
  if (!ctx.isDeveloper && spec.cooldown_secs > 0) {
    const scopeKey = `${spec.name}:${ctx.guildId || 'dm'}:${ctx.userId}`;
    const waitSecs = await core.cache.checkAndSetCooldown(scopeKey, spec.cooldown_secs);
    if (waitSecs !== null) {
      throw RippleError.rateLimited(waitSecs);
    }
  }
}
