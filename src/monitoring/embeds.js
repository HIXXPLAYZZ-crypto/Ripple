/**
 * Branded Ripple Bot Statistics embeds and interactive action buttons.
 * Compact dark-navy telemetry cards using real measured values and `N/A`
 * when a metric cannot be reliably collected. Zero leaked IPs/secrets/paths.
 */

import {
  ActionRowBuilder,
  ButtonBuilder,
  ButtonStyle,
  EmbedBuilder,
} from 'discord.js';
import { formatMiB, formatUptimeHuman, formatWithCommas } from '../utils/format.js';
import { effectiveMemoryLimitBytes } from './telemetry.js';

export const BRAND_COLORS = Object.freeze({
  ELECTRIC_BLUE: 0x0ea5e9,
  CYAN_ACCENT: 0x22d3ee,
  DEEP_NAVY: 0x0f172a,
  SUCCESS: 0x10b981,
  WARNING: 0xf59e0b,
  ERROR: 0xef4444,
});

export const BOTSTATS_REFRESH_BTN_ID = 'ripple:v1:stats:refresh';
export const BOTSTATS_DETAILS_BTN_ID = 'ripple:v1:stats:details';
export const BOTSTATS_SHARDS_BTN_ID = 'ripple:v1:stats:shards';
export const BOTSTATS_LIVE_BTN_ID = 'ripple:v1:stats:live';
export const BOTSTATS_STOP_BTN_ID = 'ripple:v1:stats:stop';

function optMs(val) {
  return typeof val === 'number' && Number.isFinite(val) ? `${Math.round(val)} ms` : 'N/A';
}

function optCpu(val) {
  return typeof val === 'number' && Number.isFinite(val) ? `${val.toFixed(1)}%` : 'N/A';
}

function formatRamSummary(system) {
  const rss = system?.processRssBytes;
  const lim = effectiveMemoryLimitBytes(system);
  if (typeof rss === 'number' && typeof lim === 'number' && lim > 0) {
    const pct = (rss / lim) * 100;
    return `${formatMiB(rss)} / ${formatMiB(lim)} MiB (${pct.toFixed(1)}%)`;
  }
  if (typeof rss === 'number') return `${formatMiB(rss)} MiB`;
  return 'N/A';
}

function formatTeamSection(team) {
  const lines = [];
  if (team?.rootOwnerId) lines.push(`\`Owner      \` <@${team.rootOwnerId}>`);
  if (team?.publicOwnerIds?.length) {
    lines.push(`\`Bot Owners \` ${team.publicOwnerIds.map((id) => `<@${id}>`).join(', ')}`);
  }
  if (team?.developerIds?.length) {
    lines.push(`\`Developers \` ${team.developerIds.map((id) => `<@${id}>`).join(', ')}`);
  }
  return lines.length > 0 ? lines.join('\n') : '`Team       ` Not publicly designated';
}

function applyHeaderFooter(embed, report) {
  if (report.botAvatarUrl) embed.setThumbnail(report.botAvatarUrl);
  embed
    .setFooter({ text: `Bot ID: ${report.botId || 'N/A'}` })
    .setTimestamp(report.sampledAt ? new Date(report.sampledAt) : new Date());
  return embed;
}

export function buildBotstatsOverviewEmbed(report) {
  const totalInvocable =
    (report.commands?.top_level || 0) +
    (report.commands?.subcommands || 0) +
    (report.commands?.aliases || 0);

  const botInfo = [
    `\`Uptime     \` \`${formatUptimeHuman(report.system?.uptimeSecs ?? 0)}\``,
    `\`CPU Usage  \` \`${optCpu(report.system?.cpuUsagePercent)}\``,
    `\`RAM Usage  \` \`${formatRamSummary(report.system)}\``,
    `\`Version    \` \`${report.version || 'v1.0.0'}\``,
  ].join('\n');

  const discordStats = [
    `\`Total Guilds   \` \`${formatWithCommas(report.totalGuilds)}\``,
    `\`Memberships    \` \`${formatWithCommas(report.memberships)}\``,
    `\`Total Channels \` \`${formatWithCommas(report.totalChannels)}\``,
    `\`Total Commands \` \`${formatWithCommas(totalInvocable)}\``,
  ].join('\n');

  const infra = [
    `\`Cluster       \` \`${report.clusterTopology || 'Standalone'}\``,
    `\`Shard         \` \`${report.activeShards ?? 0}/${report.totalShards ?? 1}\``,
    `\`Gateway Ping  \` \`${optMs(report.gatewayPingMs)}\``,
    `\`REST Latency  \` \`${optMs(report.restLatencyMs)}\``,
    `\`Response Time \` \`${optMs(report.responseTimeMs)}\``,
    `\`Database      \` \`${report.databaseStatus || 'Unknown'}\``,
    `\`Cache         \` \`${report.cacheStatus || 'Unknown'}\``,
  ].join('\n');

  const embed = new EmbedBuilder()
    .setTitle('RIPPLE | BOT STATISTICS')
    .setColor(BRAND_COLORS.ELECTRIC_BLUE)
    .addFields(
      { name: 'BOT INFORMATION', value: botInfo, inline: false },
      { name: 'DISCORD STATISTICS', value: discordStats, inline: false },
      { name: 'INFRASTRUCTURE', value: infra, inline: false },
      { name: 'DEVELOPMENT TEAM', value: formatTeamSection(report.team), inline: false },
    );

  return applyHeaderFooter(embed, report);
}

function renderTrendSummary(cpu = [], rssMb = []) {
  if (!cpu.length && !rssMb.length) return '*Collecting initial telemetry samples…*';
  const cpuLine = cpu.length
    ? `\`CPU (${String(cpu.length).padStart(2)} pts)\` min \`${Math.min(...cpu).toFixed(1)}%\` • avg \`${(cpu.reduce((a, b) => a + b, 0) / cpu.length).toFixed(1)}%\` • max \`${Math.max(...cpu).toFixed(1)}%\``
    : '`CPU Samples ` `N/A`';
  const rssLine = rssMb.length
    ? `\`RAM (${String(rssMb.length).padStart(2)} pts)\` min \`${Math.min(...rssMb).toFixed(1)}\` • avg \`${(rssMb.reduce((a, b) => a + b, 0) / rssMb.length).toFixed(1)}\` • max \`${Math.max(...rssMb).toFixed(1)} MiB\``
    : '`RAM Samples ` `N/A`';
  return `${cpuLine}\n${rssLine}`;
}

export function buildBotstatsDetailedEmbed(report) {
  const c = report.commands || { top_level: 0, subcommands: 0, aliases: 0 };
  const totalInvocable = c.top_level + c.subcommands + c.aliases;
  const cmds = [
    `\`Top-Level   \` \`${c.top_level}\``,
    `\`Subcommands \` \`${c.subcommands}\``,
    `\`Aliases     \` \`${c.aliases}\``,
    `\`Invocable   \` \`${totalInvocable}\``,
  ].join('\n');

  const peakRam =
    typeof report.system?.peakRssBytes === 'number'
      ? `${formatMiB(report.system.peakRssBytes)} MiB`
      : 'N/A';
  const cacheRate =
    typeof report.cacheHitRatePercent === 'number'
      ? `${report.cacheHitRatePercent.toFixed(1)}%`
      : 'N/A';
  const memScope = report.system?.containerMemoryLimitBytes
    ? 'Container (cgroup)'
    : report.system?.inContainer
      ? 'Container (no limit)'
      : 'Host';
  const elp =
    typeof report.system?.eventLoopDelayP99Ms === 'number'
      ? `${report.system.eventLoopDelayP99Ms} ms`
      : 'N/A';

  const perf = [
    `\`Peak Process RSS  \` \`${peakRam}\``,
    `\`Memory Limit Type \` \`${memScope}\``,
    `\`Event Loop p99    \` \`${elp}\``,
    `\`CPU Logical Cores \` \`${report.system?.cpuLogicalCores ?? 'N/A'}\``,
    `\`Active Players    \` \`${report.activePlayers ?? 0}\``,
    `\`Active Workloads  \` \`${report.activeWorkloads ?? 0}\``,
    `\`Cache Hit Rate    \` \`${cacheRate}\``,
    `\`Audio Nodes       \` \`${report.lavalinkHealthy ?? 0}/${report.lavalinkTotal ?? 0}\``,
  ].join('\n');

  const embed = new EmbedBuilder()
    .setTitle('RIPPLE | DETAILED STATISTICS')
    .setColor(BRAND_COLORS.CYAN_ACCENT)
    .addFields(
      { name: 'COMMAND BREAKDOWN', value: cmds, inline: false },
      { name: 'PERFORMANCE & WORKLOADS', value: perf, inline: false },
      {
        name: 'RECENT RESOURCE TREND',
        value: renderTrendSummary(report.historyCpuSamples, report.historyRssMbSamples),
        inline: false,
      },
    );

  return applyHeaderFooter(embed, report);
}

export function buildBotstatsShardsEmbed(report) {
  const shards = Array.isArray(report.shards) ? report.shards : [];
  const body =
    shards.length === 0
      ? `\`Cluster \` \`${report.clusterTopology || 'Standalone'}\`\n\`Active  \` \`${report.activeShards ?? 0}/${report.totalShards ?? 1}\`\n\`Ping    \` \`${optMs(report.gatewayPingMs)}\`\n*Shard metrics awaiting initial gateway heartbeat.*`
      : shards
          .slice(0, 15)
          .map(
            (s) =>
              `\`#${String(s.shard_id).padEnd(2)}\` • \`${s.healthy ? 'Healthy' : 'Degraded'}\` • Guilds \`${formatWithCommas(s.guild_count)}\` • Ch \`${formatWithCommas(s.channel_count)}\` • Memberships \`${formatWithCommas(s.memberships)}\` • Ping \`${optMs(s.gateway_ping_ms)}\``,
          )
          .join('\n');

  const embed = new EmbedBuilder()
    .setTitle('RIPPLE | SHARD INFORMATION')
    .setColor(BRAND_COLORS.ELECTRIC_BLUE)
    .setDescription(body)
    .addFields({
      name: 'AGGREGATE (DEDUPLICATED)',
      value: `\`Guilds ${formatWithCommas(report.totalGuilds)}\` • \`Memberships ${formatWithCommas(report.memberships)}\` • \`Channels ${formatWithCommas(report.totalChannels)}\``,
      inline: false,
    });

  return applyHeaderFooter(embed, report);
}

export function buildBotstatsSystemEmbed(report, isBotOwner = false) {
  const sys = report.system || {};
  const procRss = typeof sys.processRssBytes === 'number' ? `${formatMiB(sys.processRssBytes)} MiB` : 'N/A';
  const peakRss = typeof sys.peakRssBytes === 'number' ? `${formatMiB(sys.peakRssBytes)} MiB` : 'N/A';
  const threads = typeof sys.processThreadCount === 'number' ? String(sys.processThreadCount) : 'N/A';
  const elp = typeof sys.eventLoopDelayP99Ms === 'number' ? `${sys.eventLoopDelayP99Ms} ms` : 'N/A';

  const procBlock = [
    `\`Uptime         \` \`${formatUptimeHuman(sys.uptimeSecs ?? 0)}\``,
    `\`CPU            \` \`${optCpu(sys.cpuUsagePercent)}\``,
    `\`RSS            \` \`${procRss}\``,
    `\`Peak RSS       \` \`${peakRss}\``,
    `\`Event Loop p99 \` \`${elp}\``,
    `\`Threads        \` \`${threads}\``,
  ].join('\n');

  const embed = new EmbedBuilder()
    .setTitle('RIPPLE | SYSTEM DIAGNOSTICS')
    .setColor(BRAND_COLORS.CYAN_ACCENT)
    .addFields({ name: 'BOT PROCESS', value: procBlock, inline: false });

  if (isBotOwner) {
    const containerLim =
      typeof sys.containerMemoryLimitBytes === 'number'
        ? `${formatMiB(sys.containerMemoryLimitBytes)} MiB`
        : 'N/A';
    const hostMem =
      typeof sys.hostMemoryUsedBytes === 'number' && typeof sys.hostMemoryTotalBytes === 'number'
        ? `${formatMiB(sys.hostMemoryUsedBytes)} / ${formatMiB(sys.hostMemoryTotalBytes)} MiB`
        : 'N/A';
    const envBlock = [
      `\`Containerized   \` \`${Boolean(sys.inContainer)}\``,
      `\`Container Limit \` \`${containerLim}\``,
      `\`Host Memory     \` \`${hostMem}\``,
      `\`Logical Cores   \` \`${sys.cpuLogicalCores ?? 'N/A'}\``,
      `\`Active Players  \` \`${report.activePlayers ?? 0}\``,
      `\`Live Monitors   \` \`${report.activeWorkloads ?? 0}\``,
    ].join('\n');
    embed.addFields({ name: 'HOST / CONTAINER (BOT OWNER VIEW)', value: envBlock, inline: false });
  }

  return applyHeaderFooter(embed, report);
}

export function buildBotstatsButtons(liveActive = false) {
  const liveBtn = liveActive
    ? new ButtonBuilder()
        .setCustomId(BOTSTATS_STOP_BTN_ID)
        .setLabel('Stop')
        .setStyle(ButtonStyle.Danger)
    : new ButtonBuilder()
        .setCustomId(BOTSTATS_LIVE_BTN_ID)
        .setLabel('Live Monitor')
        .setStyle(ButtonStyle.Success);

  return [
    new ActionRowBuilder().addComponents(
      new ButtonBuilder()
        .setCustomId(BOTSTATS_REFRESH_BTN_ID)
        .setLabel('Refresh')
        .setStyle(ButtonStyle.Secondary),
      new ButtonBuilder()
        .setCustomId(BOTSTATS_DETAILS_BTN_ID)
        .setLabel('Detailed Statistics')
        .setStyle(ButtonStyle.Primary),
      new ButtonBuilder()
        .setCustomId(BOTSTATS_SHARDS_BTN_ID)
        .setLabel('Shard Information')
        .setStyle(ButtonStyle.Secondary),
      liveBtn,
    ),
  ];
}
