/**
 * Configuration (10 commands incl. `panel`) and User (4 commands incl. `stats`) handlers.
 */

import { EmbedBuilder } from 'discord.js';
import { BRAND_COLORS } from '../../monitoring/embeds.js';
import { buildSettingsMenu } from '../../music/dashboard/index.js';
import { ALL_COMMANDS, resolveCommand } from '../registry.js';
import { validatePrefix } from '../../security/index.js';
import { RippleError } from '../../utils/errors.js';
import { formatDurationMs, truncate } from '../../utils/format.js';

function okEmbed(title, description) {
  return new EmbedBuilder().setTitle(title).setDescription(description).setColor(BRAND_COLORS.ELECTRIC_BLUE);
}

function cleanSnowflake(raw) {
  const m = String(raw || '').match(/(\d{5,25})/);
  return m ? m[1] : null;
}

export async function handleUtilityCommand(core, name, ctx, args) {
  const gid = ctx.guildId;

  switch (name) {
    case 'prefix': {
      const sub = (args[0] || 'view').toLowerCase();
      if (sub === 'view') {
        const cfg = await core.getGuildConfig(gid);
        const eff =
          cfg.prefix !== null && cfg.prefix !== undefined
            ? cfg.prefix === ''
              ? '(empty / no-prefix mode)'
              : `\`${cfg.prefix}\``
            : `\`${core.config.discord.defaultPrefix}\` (default)`;
        return {
          embed: okEmbed(
            'Server Prefix',
            `Current prefix: ${eff}\nNo-prefix mode: **${cfg.no_prefix_enabled ? 'On' : 'Off'}**\nMention prefix: <@${core.botId || '0'}>`,
          ),
        };
      }
      if (sub === 'reset') {
        if (!ctx.canManageGuild && !ctx.isDeveloper) {
          throw RippleError.forbidden('You need Manage Server permission to reset the prefix.');
        }
        if (!core.db) throw RippleError.serviceUnavailable('Database unavailable; update was not saved.');
        const updated = await core.db.setGuildPrefix(gid, null);
        await core.updateGuildConfigCache(gid, updated);
        return {
          embed: okEmbed(
            'Prefix Reset',
            `Prefix reset to default: \`${core.config.discord.defaultPrefix}\`. Previous prefix is now disabled.`,
          ),
        };
      }
      const nextRaw = sub === 'set' ? args.slice(1).join(' ') : args.join(' ');
      if (!nextRaw) throw RippleError.validation('Usage: `prefix [view|set <new>|reset]`');
      return updatePrefix(core, gid, ctx, nextRaw);
    }

    case 'setprefix': {
      const raw = args.join(' ');
      if (!raw) throw RippleError.validation('Usage: `setprefix <new_prefix>` (max 5 chars, or `none`)');
      return updatePrefix(core, gid, ctx, raw);
    }

    case 'noprefix': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const first = (args[0] || '').toLowerCase();
      if (first === 'list') {
        if (!ctx.isDeveloper) {
          throw RippleError.forbidden('Listing global no-prefix users requires developer permission.');
        }
        const rows = await core.db.listNoPrefixUsers();
        const body = rows.length
          ? rows.map((r) => `• <@${r.id}> (\`${r.id}\`)`).join('\n')
          : '*No users currently have global no-prefix enabled.*';
        return { embed: okEmbed('Authorized No-Prefix Users', body), ephemeral: true };
      }
      if (first === 'user' || first === 'add' || first === 'remove') {
        if (!ctx.isDeveloper) {
          throw RippleError.forbidden('Authorizing global per-user no-prefix requires developer permission.');
        }
        const uid = cleanSnowflake(args[1]);
        if (!uid) throw RippleError.validation('Usage: `noprefix user <@user|user_id> [on|off]`');
        const state =
          first === 'remove'
            ? false
            : first === 'add'
              ? true
              : (args[2] || 'on').toLowerCase() !== 'off';
        await core.db.setUserNoPrefix(uid, state);
        core.cache.sessions.set(`noprefix:${uid}`, state ? '1' : '0', 60_000);
        return { embed: okEmbed('User No-Prefix', `Per-user no-prefix for <@${uid}> is now **${state ? 'enabled' : 'disabled'}**.`) };
      }
      if (first === 'guild') {
        const cfg = await core.getGuildConfig(gid);
        const s = (args[1] || '').toLowerCase();
        const next = s === 'on' ? true : s === 'off' ? false : !cfg.no_prefix_enabled;
        const updated = await core.db.updateGuildSettings(gid, { no_prefix_enabled: next });
        await core.updateGuildConfigCache(gid, updated);
        return { embed: okEmbed('No-Prefix Mode', `Guild-wide no-prefix mode is now **${next ? 'enabled' : 'disabled'}**.`) };
      }
      const cfg = await core.getGuildConfig(gid);
      const next = first === 'on' ? true : first === 'off' ? false : !cfg.no_prefix_enabled;
      const updated = await core.db.updateGuildSettings(gid, { no_prefix_enabled: next });
      await core.updateGuildConfigCache(gid, updated);
      return { embed: okEmbed('No-Prefix Mode', `Guild-wide no-prefix mode is now **${next ? 'enabled' : 'disabled'}**.`) };
    }

    case 'help': {
      if (args[0]) {
        const spec = resolveCommand(args[0]);
        if (!spec) throw RippleError.notFound(`Command \`${args[0]}\` not found.`);
        return {
          embed: okEmbed(
            `/${spec.name}`,
            `${spec.description}\n\n**Category:** ${spec.category}\n**Usage:** \`${spec.usage}\`\n**Aliases:** ${spec.aliases.length ? spec.aliases.map((a) => `\`${a}\``).join(', ') : 'None'}\n**Permission:** ${spec.permission}\n**Cooldown:** ${spec.cooldown_secs}s\n**Examples:** ${spec.examples.map((e) => `\`${e}\``).join(', ')}`,
          ),
          ephemeral: true,
        };
      }
      const groups = {};
      for (const c of ALL_COMMANDS) {
        if (!groups[c.category]) groups[c.category] = [];
        groups[c.category].push(`\`${c.name}\``);
      }
      const embed = okEmbed('Ripple Commands', `**${ALL_COMMANDS.length}** top-level commands available. Use \`help <command>\` for details.`);
      for (const [cat, list] of Object.entries(groups)) {
        embed.addFields({ name: `${cat} (${list.length})`, value: list.join(' '), inline: false });
      }
      return { embed, ephemeral: true };
    }

    case 'settings': {
      const cfg = await core.getGuildConfig(gid);
      const snap = core.players.getSnapshot(gid);
      const panelRow = core.db ? await core.db.getControlPanel(gid).catch(() => null) : null;
      return {
        embed: okEmbed(
          'Server Settings',
          `Prefix: \`${cfg.prefix ?? core.config.discord.defaultPrefix}\` • No-Prefix: **${cfg.no_prefix_enabled ? 'On' : 'Off'}**\nDefault Volume: **${cfg.default_volume}%** • Autoplay: **${cfg.autoplay_enabled ? 'On' : 'Off'}**\nDJ Mode: **${cfg.dj_mode ? 'On' : 'Off'}** • Vote Skip: **${cfg.vote_skip_enabled ? 'On' : 'Off'}**\n24/7 Mode: **${cfg.stay_247 ? 'On' : 'Off'}**\nMusic Channel: ${cfg.music_channel_id ? `<#${cfg.music_channel_id}>` : 'Auto (Active VC chat)'}`,
        ),
        components: [buildSettingsMenu(cfg, snap.loop_mode, panelRow ? Boolean(panelRow.auto_reposition) : true)],
        ephemeral: true,
      };
    }

    case 'djrole': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const sub = (args[0] || 'list').toLowerCase();
      if (sub === 'list') {
        const cfg = await core.getGuildConfig(gid);
        const body = cfg.dj_role_ids.length
          ? cfg.dj_role_ids.map((id) => `<@&${id}>`).join(', ')
          : '*No DJ roles configured.*';
        return { embed: okEmbed('DJ Roles', body) };
      }
      const roleId = cleanSnowflake(args[1]);
      if (!roleId) throw RippleError.validation('Usage: `djrole <add|remove|list> [@role]`');
      if (sub === 'add') {
        await core.db.addDjRole(gid, roleId, ctx.userId);
      } else if (sub === 'remove') {
        await core.db.removeDjRole(gid, roleId);
      } else {
        throw RippleError.validation('Usage: `djrole <add|remove|list> [@role]`');
      }
      const updated = await core.db.getGuildConfigDto(gid);
      await core.updateGuildConfigCache(gid, updated);
      return { embed: okEmbed('DJ Roles Updated', `${sub === 'add' ? 'Added' : 'Removed'} <@&${roleId}>.`) };
    }

    case 'allowedchannels': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const sub = (args[0] || 'list').toLowerCase();
      const cfg = await core.getGuildConfig(gid);
      if (sub === 'list') {
        const body = cfg.allowed_channel_ids.length
          ? cfg.allowed_channel_ids.map((id) => `<#${id}>`).join(', ')
          : '*All channels are currently allowed.*';
        return { embed: okEmbed('Allowed Channels', body) };
      }
      if (sub === 'clear') {
        const updated = await core.db.updateGuildSettings(gid, { allowed_channel_ids: [] });
        await core.updateGuildConfigCache(gid, updated);
        return { embed: okEmbed('Allowed Channels Cleared', 'Commands are now allowed in all channels.') };
      }
      const chId = cleanSnowflake(args[1]) || ctx.channelId;
      const set = new Set(cfg.allowed_channel_ids);
      if (sub === 'add') set.add(String(chId));
      else if (sub === 'remove') set.delete(String(chId));
      else throw RippleError.validation('Usage: `allowedchannels <add|remove|clear|list> [#channel]`');
      const updated = await core.db.updateGuildSettings(gid, { allowed_channel_ids: [...set] });
      await core.updateGuildConfigCache(gid, updated);
      return { embed: okEmbed('Allowed Channels Updated', `${sub === 'add' ? 'Added' : 'Removed'} <#${chId}>.`) };
    }

    case 'defaultvolume': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const vol = Number(args[0]);
      if (!Number.isFinite(vol) || vol < 0 || vol > 150) {
        throw RippleError.validation('Usage: `defaultvolume <0-150>`');
      }
      const updated = await core.db.updateGuildSettings(gid, { default_volume: Math.round(vol) });
      await core.updateGuildConfigCache(gid, updated);
      return { embed: okEmbed('Default Volume Updated', `New sessions will start at **${updated.default_volume}%**.`) };
    }

    case 'permissions': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const sub = (args[0] || 'list').toLowerCase();
      if (sub === 'list') {
        const rows = await core.db.listGuildPermissions(gid);
        const body = rows.length
          ? rows.slice(0, 20).map((r) => `• \`${r.command_name}\` → **${r.effect}** (${r.target_type} \`${r.target_id}\`)`).join('\n')
          : '*No custom permission overrides configured.*';
        return { embed: okEmbed('Permission Overrides', body), ephemeral: true };
      }
      const cmdName = (args[1] || '').toLowerCase();
      const targetId = cleanSnowflake(args[2]);
      if (!['allow', 'deny'].includes(sub) || !cmdName || !targetId) {
        throw RippleError.validation('Usage: `permissions <list|allow|deny> <command> <target_id>`');
      }
      await core.db.upsertGuildPermission(gid, 'role', targetId, cmdName, sub, ctx.userId);
      return { embed: okEmbed('Permission Saved', `Set **${sub}** for \`${cmdName}\` on \`${targetId}\`.`), ephemeral: true };
    }

    case 'panel': {
      const sub = (args[0] || 'refresh').toLowerCase();
      if (sub === 'refresh') {
        await core.panelHooks?.reposition?.(gid, ctx.channelId, true);
        return { embed: okEmbed('Panel Refreshed', 'Recreated the active Ripple music dashboard.'), ephemeral: true };
      }
      if (sub === 'move') {
        const chId = cleanSnowflake(args[1]);
        if (!chId) throw RippleError.validation('Usage: `panel move <#channel>`');
        if (core.db) {
          const updated = await core.db.updateGuildSettings(gid, { music_channel_id: chId });
          await core.updateGuildConfigCache(gid, updated);
        }
        await core.panelHooks?.reposition?.(gid, chId, true);
        return { embed: okEmbed('Panel Moved', `Moved the active music dashboard to <#${chId}>.`), ephemeral: true };
      }
      if (sub === 'reset') {
        if (core.db) {
          await core.db.deleteControlPanel(gid);
          const updated = await core.db.updateGuildSettings(gid, { music_channel_id: '' });
          await core.updateGuildConfigCache(gid, updated);
        }
        core.panelCoord.clearActivePanel(gid);
        await core.cache.invalidatePanelRef(gid);
        return { embed: okEmbed('Panel Reset', 'Cleared persisted panel bindings.'), ephemeral: true };
      }
      if (sub === 'enable' || sub === 'disable') {
        const enabled = sub === 'enable';
        if (core.db) await core.db.setControlPanelEnabled(gid, enabled);
        return { embed: okEmbed('Panel Status', `Persistent music dashboard is now **${enabled ? 'enabled' : 'disabled'}**.`), ephemeral: true };
      }
      if (sub === 'settings') {
        const cfg = await core.getGuildConfig(gid);
        const snap = core.players.getSnapshot(gid);
        const panelRow = core.db ? await core.db.getControlPanel(gid).catch(() => null) : null;
        return {
          embed: okEmbed('Panel Settings', 'Configure music dashboard options below.'),
          components: [buildSettingsMenu(cfg, snap.loop_mode, panelRow ? Boolean(panelRow.auto_reposition) : true)],
          ephemeral: true,
        };
      }
      throw RippleError.validation('Usage: `panel [refresh|move <channel>|reset|enable|disable|settings]`');
    }

    // ==================== USER (4) ====================
    case 'favorites': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const page = Math.max(1, parseInt(args[0] || '1', 10) || 1);
      const rows = await core.db.listFavorites(ctx.userId, 10, (page - 1) * 10);
      const body = rows.length
        ? rows.map((r, i) => `\`${(page - 1) * 10 + i + 1}.\` ${truncate(r.title, 48)} — *${truncate(r.author, 24)}*`).join('\n')
        : '*You have no saved favorites yet. Use `grab` or the Favorite button.*';
      return { embed: okEmbed('Your Favorites', body).setFooter({ text: `Page ${page}` }), ephemeral: true };
    }

    case 'history': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const page = Math.max(1, parseInt(args[0] || '1', 10) || 1);
      const rows = await core.db.listHistory(ctx.userId, 10, (page - 1) * 10);
      const body = rows.length
        ? rows.map((r, i) => `\`${(page - 1) * 10 + i + 1}.\` ${truncate(r.title, 48)} — *${truncate(r.author, 24)}*`).join('\n')
        : '*No recent listening history yet.*';
      return { embed: okEmbed('Listening History', body).setFooter({ text: `Page ${page}` }), ephemeral: true };
    }

    case 'profile': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const stats = await core.db.getUserStats(ctx.userId);
      const noPref = await core.db.isUserNoPrefixAuthorized(ctx.userId);
      return {
        embed: okEmbed(
          `Ripple Profile — ${ctx.username}`,
          `Tracks Played: **${stats.total_tracks_played}**\nListening Time: **${formatDurationMs(stats.total_listen_time_ms)}**\nFavorites: **${stats.favorite_count}**\nPlaylists: **${stats.playlist_count}**\nNo-Prefix Authorized: **${noPref ? 'Yes' : 'No'}**`,
        ),
        ephemeral: true,
      };
    }

    case 'stats': {
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const stats = await core.db.getUserStats(ctx.userId);
      const topArtists = stats.top_artists.length
        ? stats.top_artists.map((a, i) => `\`${i + 1}.\` **${truncate(a.artist, 40)}** — ${a.play_count} plays`).join('\n')
        : '*Listen to a few tracks to build your top artists list.*';
      return {
        embed: okEmbed(
          'Personal Listening Stats',
          `Total Plays: **${stats.total_tracks_played}**\nTotal Time: **${formatDurationMs(stats.total_listen_time_ms)}**\nFavorites: **${stats.favorite_count}** • Playlists: **${stats.playlist_count}**\n\n**Top Artists**\n${topArtists}`,
        ),
        ephemeral: true,
      };
    }

    default:
      throw RippleError.notFound(`Unknown utility command: ${name}`);
  }
}

async function updatePrefix(core, gid, ctx, raw) {
  if (!ctx.canManageGuild && !ctx.isDeveloper) {
    throw RippleError.forbidden('You need Manage Server permission to change the prefix.');
  }
  const validated = validatePrefix(raw);
  if (!core.db) throw RippleError.serviceUnavailable('Database unavailable; update was not saved.');
  const updated = await core.db.setGuildPrefix(gid, validated);
  await core.updateGuildConfigCache(gid, updated);
  return {
    embed: okEmbed(
      'Prefix Updated',
      validated === ''
        ? 'Server prefix cleared — **no-prefix mode** is now active for recognized commands.'
        : `Server prefix set to \`${validated}\`. Previous prefix is now disabled.`,
    ),
  };
}
