/**
 * Discord gateway event handlers:
 * - Ready (registers bot metadata, shard metrics, starts Lavalink pool & panel recovery)
 * - GuildCreate / GuildDelete (keeps shard registry up to date)
 * - Raw VOICE_STATE_UPDATE / VOICE_SERVER_UPDATE forwarding to Lavalink v4
 * - MessageCreate (prefix / mention / no-prefix + throttled empty-content diagnostic + reply fallback)
 * - InteractionCreate (dedup, autocomplete, deferred slash ack, monotonic response timing)
 */

import { EmbedBuilder, PermissionsBitField } from 'discord.js';
import { executeCommand } from '../commands/executor.js';
import { parsePrefixMessage } from '../commands/prefix.js';
import { resolveCommand } from '../commands/registry.js';
import {
  handleComponentInteraction,
  handleModalSubmit,
  replyError,
  startLiveMonitorSession,
} from '../interactions/index.js';
import { BRAND_COLORS } from '../monitoring/embeds.js';
import { buildLockedFeatureButtons, buildLockedFeatureEmbed } from '../music/dashboard/index.js';
import { TelemetrySampler } from '../monitoring/telemetry.js';
import { RippleError } from '../utils/errors.js';

function buildPermContext(core, { user, member, guild, channelId, source, startedMs }) {
  const perms = member?.permissions;
  const isAdmin = Boolean(perms?.has?.(PermissionsBitField.Flags.Administrator));
  const canManage = isAdmin || Boolean(perms?.has?.(PermissionsBitField.Flags.ManageGuild));
  const isGuildOwner = Boolean(guild && String(guild.ownerId) === String(user.id));
  const isDeveloper = core.config.isDeveloper(user.id);

  const vcChannel = member?.voice?.channel;
  const nonBotVcIds = vcChannel?.members
    ? [...vcChannel.members.values()].filter((m) => !m.user?.bot).map((m) => String(m.id))
    : [];

  return {
    userId: String(user.id),
    username: user.username || 'unknown',
    guildId: guild ? String(guild.id) : null,
    channelId: String(channelId || ''),
    userVoiceChannelId: member?.voice?.channelId ? String(member.voice.channelId) : null,
    voiceMemberIds: nonBotVcIds,
    voiceListenerCount: Math.max(1, nonBotVcIds.length),
    memberRoleIds: member?.roles?.cache ? [...member.roles.cache.keys()].map(String) : [],
    isAdministrator: isAdmin,
    isGuildOwner,
    canManageGuild: canManage || isGuildOwner || isDeveloper,
    isDeveloper,
    isDj: false,
    source,
    guildSummary: guild
      ? {
          id: String(guild.id),
          name: guild.name,
          memberCount: guild.memberCount,
          channelCount: guild.channels?.cache?.size ?? 0,
          roleCount: guild.roles?.cache?.size ?? 0,
          premiumTier: guild.premiumTier ?? 0,
        }
      : null,
    startedMs,
    responseTimeMs: null,
  };
}

function extractSlashArgs(interaction, spec) {
  const opts = interaction.options;
  const args = [];
  const sub = opts.getSubcommand(false);
  if (sub) args.push(sub);

  if (spec.name === 'move' || spec.name === 'swap') {
    const from = opts.getInteger('index', false);
    const to = opts.getString('value', false);
    if (from !== null) args.push(String(from));
    if (to !== null) args.push(String(to));
    return args;
  }
  if (spec.name === 'playlist') {
    const name = opts.getString('name', false);
    const query = opts.getString('query', false);
    const index = opts.getInteger('index', false);
    if (name !== null) args.push(name);
    if (query !== null) args.push(query);
    if (index !== null) args.push(String(index));
    return args;
  }
  if (spec.name === 'noprefix') {
    const u = opts.getUser?.('user', false);
    const state = opts.getString('state', false);
    if (u) args.push(u.id);
    if (state !== null) args.push(state);
    return args;
  }
  if (spec.name === 'permissions') {
    const mode = opts.getString('mode', false);
    const command = opts.getString('command', false);
    const value = opts.getString('value', false);
    if (mode !== null) args.push(mode);
    if (command !== null) args.push(command);
    if (value !== null) args.push(value);
    return args;
  }

  for (const field of ['mode', 'state', 'query', 'command', 'name', 'time', 'preset', 'value', 'arg', 'reason']) {
    const val = opts.get(field, false)?.value;
    if (val !== undefined && val !== null) args.push(String(val));
  }
  const ch = opts.getChannel?.('channel', false);
  if (ch) args.push(ch.id);
  const role = opts.getRole?.('role', false);
  if (role) args.push(role.id);
  const user = opts.getUser?.('user', false);
  if (user) args.push(user.id);
  const page = opts.getInteger?.('page', false) ?? opts.getInteger?.('index', false) ?? opts.getInteger?.('volume', false);
  if (page !== null && page !== undefined) args.push(String(page));

  return args;
}

export function registerDiscordEvents(client, core) {
  const logger = core.logger;
  const voiceStateCache = new Map(); // guildId -> { sessionId, channelId, event, forwardedKey }
  const voiceWaiters = new Map(); // guildId -> Array<{ channelId, resolve, reject, timer }>
  let lastEmptyContentWarn = 0;

  function resolveVoiceWaiters(gid, channelId) {
    const waiters = voiceWaiters.get(gid);
    if (!waiters?.length) return;
    const remaining = [];
    for (const w of waiters) {
      if (!w.channelId || !channelId || String(w.channelId) === String(channelId)) {
        clearTimeout(w.timer);
        w.resolve(true);
      } else {
        remaining.push(w);
      }
    }
    if (remaining.length) voiceWaiters.set(gid, remaining);
    else voiceWaiters.delete(gid);
  }

  function rejectVoiceWaiters(gid, err) {
    const waiters = voiceWaiters.get(gid);
    if (!waiters?.length) return;
    voiceWaiters.delete(gid);
    for (const w of waiters) {
      clearTimeout(w.timer);
      w.reject(err);
    }
  }

  async function forwardVoiceIfReady(gid) {
    const cur = voiceStateCache.get(gid);
    if (!cur?.sessionId || !cur?.event?.token || !cur?.event?.endpoint) return false;
    const key = `${cur.sessionId}:${cur.channelId || ''}:${cur.event.token}:${cur.event.endpoint}`;
    if (cur.forwardedKey === key) return true;
    const voicePayload = {
      token: cur.event.token,
      endpoint: cur.event.endpoint,
      sessionId: cur.sessionId,
      ...(cur.channelId ? { channelId: String(cur.channelId) } : {}),
    };
    try {
      await core.nodes.updatePlayer(gid, { voice: voicePayload });
      cur.forwardedKey = key;
      resolveVoiceWaiters(gid, cur.channelId);
      return true;
    } catch (err) {
      logger?.warn({ guildId: gid, err: err.message }, 'Failed to forward voice state to Lavalink');
      return false;
    }
  }

  core.getVoicePayload = (guildId) => {
    const cur = voiceStateCache.get(String(guildId));
    if (!cur?.sessionId || !cur?.event?.token || !cur?.event?.endpoint) return null;
    const key = `${cur.sessionId}:${cur.channelId || ''}:${cur.event.token}:${cur.event.endpoint}`;
    // Do not resend an already-forwarded voice payload — resending resets Lavalink v4.2 DAVE handshakes!
    if (cur.forwardedKey === key) return null;
    return {
      token: cur.event.token,
      endpoint: cur.event.endpoint,
      sessionId: cur.sessionId,
      ...(cur.channelId ? { channelId: String(cur.channelId) } : {}),
    };
  };

  core.hasVoiceSession = (guildId, channelId = null) => {
    const cur = voiceStateCache.get(String(guildId));
    if (!cur?.sessionId || !cur?.event?.token || !cur?.event?.endpoint || !cur?.forwardedKey) {
      return false;
    }
    if (channelId && cur.channelId && String(cur.channelId) !== String(channelId)) {
      return false;
    }
    return true;
  };

  core.clearVoiceState = (guildId) => {
    const gid = String(guildId);
    voiceStateCache.delete(gid);
    rejectVoiceWaiters(gid, new Error('Voice state cleared'));
  };

  core.ensureVoiceReady = async (guildId, channelId, timeoutMs = 5000) => {
    const gid = String(guildId);
    const cur = voiceStateCache.get(gid);
    if (
      cur?.sessionId &&
      cur?.event?.token &&
      cur?.event?.endpoint &&
      (!channelId || !cur.channelId || String(cur.channelId) === String(channelId))
    ) {
      const ok = await forwardVoiceIfReady(gid);
      if (ok) return true;
    }
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        const list = voiceWaiters.get(gid) || [];
        const next = list.filter((w) => w.timer !== timer);
        if (next.length) voiceWaiters.set(gid, next);
        else voiceWaiters.delete(gid);
        logger?.warn({ guildId: gid, channelId }, 'Timed out waiting for Discord voice handshake');
        resolve(false);
      }, timeoutMs);
      timer.unref?.();
      const list = voiceWaiters.get(gid) || [];
      list.push({ channelId: channelId ? String(channelId) : null, resolve, reject: () => resolve(false), timer });
      voiceWaiters.set(gid, list);
    });
  };

  function syncShardMetrics() {
    const shardId = client.shard?.ids?.[0] ?? 0;
    const totalShards = client.shard?.count ?? Math.max(1, core.config.discord.shardCount || 1);
    const guildIds = [];
    let memberships = 0;
    let channelCount = 0;
    for (const g of client.guilds.cache.values()) {
      guildIds.push(g.id);
      memberships += Number(g.memberCount || 0);
      channelCount += Number(g.channels?.cache?.size || 0);
    }
    const ping = client.ws?.ping >= 0 ? Math.round(client.ws.ping) : null;
    core.telemetry.gatewayLatencyMs = ping;
    core.shardStats.updateShard({
      shardId,
      totalShards,
      healthy: true,
      gatewayPingMs: ping,
      guildIds,
      channelCount,
      memberships,
    });
  }

  client.once('ready', async () => {
    core.botId = client.user.id;
    core.botName = client.user.username;
    core.botAvatarUrl = client.user.displayAvatarURL({ size: 256 });
    core.nodes.nodes.forEach((n) => { n.clientId = client.user.id; });
    core.nodes.start();
    syncShardMetrics();
    const metricsTimer = setInterval(syncShardMetrics, 15_000);
    metricsTimer.unref?.();
    core.timers.push(metricsTimer);
    logger?.info({ bot: client.user.tag, guilds: client.guilds.cache.size }, 'Ripple Discord client ready');
    await core.panelHooks?.recoverExistingPanels?.();
  });

  client.on('guildCreate', syncShardMetrics);
  client.on('guildDelete', syncShardMetrics);

  // Raw voice forwarding to Lavalink v4 (includes channelId required by Lavalink v4.1+)
  client.on('raw', (packet) => {
    if (!packet?.t || !packet?.d) return;
    if (packet.t === 'VOICE_STATE_UPDATE' && String(packet.d.user_id) === String(core.botId)) {
      const gid = String(packet.d.guild_id);
      if (!packet.d.channel_id) {
        voiceStateCache.delete(gid);
        rejectVoiceWaiters(gid, new Error('Disconnected from voice channel'));
        const curSnap = core.players.getSnapshot(gid);
        if (curSnap.connected || curSnap.current) {
          core.players
            .send(gid, { type: 'disconnect' })
            .then(async (r) => {
              await core.nodes.destroyPlayer(gid).catch(() => {});
              await core.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_END').catch(() => {});
              await core.panelHooks?.removeActive?.(gid).catch(() => {});
            })
            .catch(() => {});
        }
        return;
      }
      const cur = voiceStateCache.get(gid) || {};
      cur.sessionId = packet.d.session_id || null;
      cur.channelId = String(packet.d.channel_id);
      cur.forwardedKey = null;
      voiceStateCache.set(gid, cur);
      forwardVoiceIfReady(gid).catch(() => {});
    } else if (packet.t === 'VOICE_SERVER_UPDATE') {
      const gid = String(packet.d.guild_id);
      if (!packet.d.endpoint || !packet.d.token) {
        logger?.warn({ guildId: gid }, 'Received incomplete VOICE_SERVER_UPDATE from Discord');
        return;
      }
      const cur = voiceStateCache.get(gid) || {};
      cur.event = { token: packet.d.token, endpoint: packet.d.endpoint };
      cur.forwardedKey = null;
      voiceStateCache.set(gid, cur);
      forwardVoiceIfReady(gid).catch(() => {});
    }
  });

  // Prefix / Mention / No-Prefix dispatch
  client.on('messageCreate', async (message) => {
    if (!message || message.author?.bot) return;
    if (message.guild && !message.content) {
      const now = Date.now();
      if (now - lastEmptyContentWarn > 60_000) {
        lastEmptyContentWarn = now;
        logger?.warn('Received empty guild message content — ensure Message Content Intent is enabled.');
      }
      return;
    }

    const gid = message.guildId;
    const cfg = gid ? await core.getGuildConfig(gid).catch(() => null) : null;
    let userNoPrefix = false;
    if (core.db) {
      const cachedNp = core.cache.sessions.get(`noprefix:${message.author.id}`);
      if (cachedNp !== undefined) {
        userNoPrefix = cachedNp === '1';
      } else {
        userNoPrefix = await core.db.isUserNoPrefixAuthorized(message.author.id).catch(() => false);
        core.cache.sessions.set(`noprefix:${message.author.id}`, userNoPrefix ? '1' : '0', 60_000);
      }
    }

    const parsed = parsePrefixMessage({
      content: message.content,
      botId: client.user?.id || core.botId,
      guildPrefix: cfg?.prefix ?? null,
      defaultPrefix: core.config.discord.defaultPrefix,
      guildNoPrefix: Boolean(cfg?.no_prefix_enabled),
      userNoPrefix,
      isBotAuthor: message.author.bot,
    });
    if (!parsed) return;

    const startedMs = TelemetrySampler.nowMs();
    logger?.info({ source: 'Prefix', command: parsed.spec.name, guildId: gid, userId: message.author.id }, '[Prefix] dispatch');

    const ctx = buildPermContext(core, {
      user: message.author,
      member: message.member,
      guild: message.guild,
      channelId: message.channelId,
      source: 'prefix',
      startedMs,
    });

    async function sendFallback(payload) {
      try {
        return await message.reply(payload);
      } catch {
        return await message.channel.send(payload);
      }
    }

    try {
      const res = await executeCommand(core, parsed.spec, ctx, parsed.args);
      ctx.responseTimeMs = Math.round(TelemetrySampler.nowMs() - startedMs);
      core.telemetry.recordResponseTimeMs(ctx.responseTimeMs);
      const sent = await sendFallback({
        embeds: res.embed ? [res.embed] : [],
        components: res.components || [],
      });
      if (res.startLiveMonitor && sent) {
        startLiveMonitorSession(core, sent, message.author.id);
      }
    } catch (err) {
      core.telemetry.commandErrors += 1;
      if (err instanceof RippleError && err.code === 'PREMIUM_REQUIRED') {
        await sendFallback({
          embeds: [buildLockedFeatureEmbed(err.featureName, err.requiredPlan, err.currentPlan)],
          components: buildLockedFeatureButtons(core.entitlements.upgradeUrl(), core.entitlements.supportUrl()),
        }).catch(() => {});
        return;
      }
      const msg = err instanceof RippleError ? err.publicMessage() : 'Command failed. Please try again.';
      await sendFallback({
        embeds: [new EmbedBuilder().setTitle('Notice').setDescription(msg).setColor(BRAND_COLORS.ERROR)],
      }).catch(() => {});
    }
  });

  // Slash, Autocomplete, Component, and Modal interactions
  client.on('interactionCreate', async (interaction) => {
    const startedMs = TelemetrySampler.nowMs();
    const dedupOk = await core.cache.claimIdempotencyKey(`ix:${interaction.id}`, 60);
    if (!dedupOk) return;

    try {
      if (interaction.isAutocomplete()) {
        // Never defer autocomplete
        await interaction.respond([]).catch(() => {});
        return;
      }

      if (interaction.isButton() || interaction.isStringSelectMenu()) {
        const permCtx = buildPermContext(core, {
          user: interaction.user,
          member: interaction.member,
          guild: interaction.guild,
          channelId: interaction.channelId,
          source: 'component',
          startedMs,
        });
        logger?.info({ source: 'Component', customId: interaction.customId, guildId: interaction.guildId }, '[Component] dispatch');
        await handleComponentInteraction(core, interaction, permCtx);
        return;
      }

      if (interaction.isModalSubmit()) {
        await handleModalSubmit(core, interaction);
        return;
      }

      if (interaction.isChatInputCommand()) {
        const spec = resolveCommand(interaction.commandName);
        if (!spec) return;
        logger?.info({ source: 'Slash', command: spec.name, guildId: interaction.guildId, userId: interaction.user.id }, '[Slash] dispatch');

        // Immediately defer within Discord's 3s deadline
        await interaction.deferReply({ ephemeral: Boolean(spec.ephemeral) });
        const ackMs = Math.round(TelemetrySampler.nowMs() - startedMs);
        core.telemetry.recordResponseTimeMs(ackMs);

        const ctx = buildPermContext(core, {
          user: interaction.user,
          member: interaction.member,
          guild: interaction.guild,
          channelId: interaction.channelId,
          source: 'slash',
          startedMs,
        });
        ctx.responseTimeMs = ackMs;

        const args = extractSlashArgs(interaction, spec);
        const res = await executeCommand(core, spec, ctx, args);
        const sent = await interaction.editReply({
          embeds: res.embed ? [res.embed] : [],
          components: res.components || [],
        });
        if (res.startLiveMonitor && sent) {
          startLiveMonitorSession(core, sent, interaction.user.id);
        }
      }
    } catch (err) {
      core.telemetry.commandErrors += 1;
      await replyError(interaction, err);
    }
  });
}
