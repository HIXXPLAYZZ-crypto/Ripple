/**
 * Administration commands (6): ping, invite, maintenance, blacklist, serverinfo, botstats.
 */

import { EmbedBuilder } from 'discord.js';
import {
  BRAND_COLORS,
  buildBotstatsButtons,
  buildBotstatsDetailedEmbed,
  buildBotstatsOverviewEmbed,
  buildBotstatsShardsEmbed,
  buildBotstatsSystemEmbed,
} from '../../monitoring/embeds.js';
import { formatUptimeHuman } from '../../utils/format.js';
import { buildAvailableFeaturesEmbed } from '../../music/dashboard/index.js';
import { ExecutionContext, FeatureId } from '../../premium/registry.js';
import { EntitlementService } from '../../premium/service.js';
import { RippleError } from '../../utils/errors.js';

function okEmbed(title, description) {
  return new EmbedBuilder().setTitle(title).setDescription(description).setColor(BRAND_COLORS.ELECTRIC_BLUE);
}

function cleanSnowflake(raw) {
  const m = String(raw || '').match(/(\d{5,25})/);
  return m ? m[1] : null;
}

export async function handleAdminCommand(core, name, ctx, args) {
  switch (name) {
    case 'ping': {
      const dbOk = core.db ? await core.db.healthCheck() : false;
      const redisOk = core.cache.isRedisHealthy();
      const gw = core.telemetry.gatewayLatencyMs;
      const rest = core.telemetry.lastRestLatencyMs;
      const bestNode = core.nodes.selectBestNode();
      return {
        embed: okEmbed(
          'Ripple Latency',
          `\`Gateway   \` \`${gw !== null ? `${gw} ms` : 'N/A'}\`\n\`REST API  \` \`${rest !== null ? `${rest} ms` : 'N/A'}\`\n\`Database  \` \`${dbOk ? `${core.telemetry.lastDbLatencyMs ?? 0} ms` : 'Unavailable'}\`\n\`Redis     \` \`${redisOk ? `${core.telemetry.lastRedisLatencyMs ?? 0} ms` : 'Degraded (Local)'}\`\n\`Lavalink  \` \`${bestNode?.healthy ? `${bestNode.latencyMs} ms` : 'Unavailable'}\``,
        ),
        ephemeral: true,
      };
    }

    case 'invite': {
      const clientId = core.botId || core.config.discord.clientId;
      const inviteUrl = `https://discord.com/api/oauth2/authorize?client_id=${clientId}&permissions=36700160&scope=bot%20applications.commands`;
      const dashUrl = core.config.auth.dashboardUrl;
      return {
        embed: okEmbed(
          'Invite Ripple',
          `[Add Ripple to your server](${inviteUrl})\n[Open Dashboard](${dashUrl})`,
        ),
        ephemeral: true,
      };
    }

    case 'maintenance': {
      const state = (args[0] || '').toLowerCase();
      if (state !== 'on' && state !== 'off') {
        throw RippleError.validation('Usage: `maintenance <on|off> [reason]`');
      }
      const reason = args.slice(1).join(' ').trim() || 'Scheduled maintenance';
      await core.setMaintenance(state === 'on', reason, ctx.userId);
      return {
        embed: okEmbed(
          'Maintenance Mode',
          `Maintenance mode is now **${state === 'on' ? 'enabled' : 'disabled'}**.\nReason: ${reason}`,
        ),
        ephemeral: true,
      };
    }

    case 'blacklist': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const action = (args[0] || '').toLowerCase();
      const targetType = (args[1] || '').toLowerCase();
      const targetId = cleanSnowflake(args[2]);
      if (!['add', 'remove'].includes(action) || !['user', 'guild'].includes(targetType) || !targetId) {
        throw RippleError.validation('Usage: `blacklist <add|remove> <user|guild> <id> [reason]`');
      }
      if (action === 'add') {
        const reason = args.slice(3).join(' ').trim() || 'No reason provided';
        await core.db.addBlacklist(targetType, targetId, reason, ctx.userId, null);
        return { embed: okEmbed('Blacklist Updated', `Blacklisted ${targetType} \`${targetId}\`.`), ephemeral: true };
      }
      await core.db.removeBlacklist(targetType, targetId);
      return { embed: okEmbed('Blacklist Updated', `Removed ${targetType} \`${targetId}\` from blacklist.`), ephemeral: true };
    }

    case 'serverinfo': {
      if (!ctx.guildSummary) {
        throw RippleError.notFound('Server information is unavailable.');
      }
      const g = ctx.guildSummary;
      return {
        embed: okEmbed(
          g.name,
          `\`Server ID    \` \`${g.id}\`\n\`Memberships  \` \`${g.memberCount ?? 'N/A'}\`\n\`Channels     \` \`${g.channelCount ?? 'N/A'}\`\n\`Roles        \` \`${g.roleCount ?? 'N/A'}\`\n\`Boost Tier   \` \`${g.premiumTier ?? 0}\``,
        ),
        ephemeral: true,
      };
    }

    case 'botstats': {
      const sub = (args[0] || 'overview').toLowerCase();
      const isOwner = await core.entitlements.isAuthorizedBotOwner(ctx.userId);
      const execCtx = ctx.source === 'slash' ? ExecutionContext.SLASH : ExecutionContext.PREFIX;

      if (sub === 'detailed' || sub === 'live') {
        const featureId =
          sub === 'detailed'
            ? FeatureId.DETAILED_PERFORMANCE_STATS
            : FeatureId.ADVANCED_LIVE_PING_MONITORING;
        const dec = await core.entitlements.authorizeFeature(
          ctx.userId,
          ctx.guildId,
          featureId,
          execCtx,
        );
        EntitlementService.assertAllowed(dec);
      }

      const report = await core.buildBotstatsReport(ctx.responseTimeMs);
      if (sub === 'detailed') {
        return { embed: buildBotstatsDetailedEmbed(report), components: buildBotstatsButtons(false) };
      }
      if (sub === 'shards') {
        return { embed: buildBotstatsShardsEmbed(report), components: buildBotstatsButtons(false) };
      }
      if (sub === 'system') {
        return { embed: buildBotstatsSystemEmbed(report, isOwner), components: buildBotstatsButtons(false) };
      }
      if (sub === 'live') {
        return {
          embed: buildBotstatsOverviewEmbed(report),
          components: buildBotstatsButtons(true),
          startLiveMonitor: true,
        };
      }
      return { embed: buildBotstatsOverviewEmbed(report), components: buildBotstatsButtons(false) };
    }

    case 'premium': {
      const isOwner = await core.entitlements.isAuthorizedBotOwner(ctx.userId);
      const ent = ctx.guildId
        ? await core.entitlements.getGuildEntitlementSafe(ctx.guildId).catch(() => null)
        : null;
      const plan = isOwner
        ? 'Bot Owner (Permanent Bypass)'
        : ent?.is_actively_entitled
          ? ent.status === 'lifetime'
            ? 'Premium (Lifetime)'
            : `Premium (until ${ent.expires_at ? ent.expires_at.slice(0, 10) : 'active'})`
          : 'Free';
      const embed = buildAvailableFeaturesEmbed().setTitle(`Ripple Plan — ${plan}`);
      return { embed, ephemeral: true };
    }

    case 'uptime': {
      const upSecs = core.telemetry.uptimeSecs();
      const startedUnix = Math.floor(Date.now() / 1000) - upSecs;
      return {
        embed: okEmbed(
          'Ripple Uptime',
          `Uptime: **${formatUptimeHuman(upSecs)}**\nStarted: <t:${startedUnix}:R>\nActive Players: **${core.players.activeCount()}**`,
        ),
        ephemeral: true,
      };
    }

    case 'support': {
      const lines = [`[Dashboard](${core.config.auth.dashboardUrl})`];
      const sup = core.entitlements.supportUrl();
      const upg = core.entitlements.upgradeUrl();
      if (sup) lines.push(`[Support Server](${sup})`);
      if (upg) lines.push(`[Explore Premium](${upg})`);
      return {
        embed: okEmbed('Ripple Support & Links', lines.join('\n')),
        ephemeral: true,
      };
    }

    default:
      throw RippleError.notFound(`Unknown administration command: ${name}`);
  }
}
