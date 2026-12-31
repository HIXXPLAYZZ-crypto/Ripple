import test from 'node:test';
import assert from 'node:assert/strict';
import { loadConfig } from '../src/config/index.js';
import {
  buildBotstatsButtons,
  buildBotstatsOverviewEmbed,
  buildBotstatsSystemEmbed,
  BOTSTATS_LIVE_BTN_ID,
  BOTSTATS_STOP_BTN_ID,
} from '../src/monitoring/embeds.js';
import { LiveMonitorRegistry, ShardStatsRegistry } from '../src/monitoring/shards.js';
import { TelemetrySampler } from '../src/monitoring/telemetry.js';
import { createApiServer } from '../src/services/api.js';
import { RippleCore } from '../src/services/core.js';

test('TelemetrySampler collects real RSS/CPU/event-loop metrics and renders Prometheus output', () => {
  const sampler = new TelemetrySampler();
  const snap = sampler.sampleNow();
  assert.ok(snap.processRssBytes > 0);
  assert.ok(snap.peakRssBytes >= snap.processRssBytes);
  assert.ok(snap.cpuLogicalCores >= 1);
  const prom = sampler.renderPrometheusMetrics();
  assert.ok(prom.includes('ripple_process_rss_bytes'));
  assert.ok(prom.includes('ripple_event_loop_delay_p99_ms'));
  sampler.stop();
});

test('ShardStatsRegistry deduplicates guilds across shards and LiveMonitorRegistry cancels cleanly', () => {
  const reg = new ShardStatsRegistry(2, 'Sharded');
  reg.updateShard({ shardId: 0, totalShards: 2, guildIds: ['1', '2'], channelCount: 10, memberships: 100, gatewayPingMs: 20 });
  reg.updateShard({ shardId: 1, totalShards: 2, guildIds: ['2', '3'], channelCount: 20, memberships: 200, gatewayPingMs: 40 });
  const agg = reg.aggregate();
  assert.equal(agg.total_guilds, 3); // '2' deduplicated
  assert.equal(agg.total_channels, 30);
  assert.equal(agg.memberships, 300);
  assert.equal(agg.avg_gateway_ping_ms, 30);

  let stopped = false;
  const lm = new LiveMonitorRegistry(2);
  assert.equal(lm.register('m1', { channelId: 'c1', userId: 'u1', stopFn: () => { stopped = true; } }), true);
  assert.equal(lm.register('m1', { channelId: 'c1', userId: 'u1' }), false); // dedup
  lm.stop('m1');
  assert.equal(stopped, true);
  assert.equal(lm.activeCount, 0);
});

test('botstats embeds show N/A for missing metrics and restrict host info to bot owners with zero leaks', () => {
  const report = {
    botId: '123456',
    botAvatarUrl: null,
    version: 'v1.0.0',
    clusterTopology: 'Standalone',
    activeShards: 1,
    totalShards: 1,
    totalGuilds: 12,
    memberships: 4500,
    totalChannels: 300,
    commands: { top_level: 49, subcommands: 17, aliases: 21 },
    gatewayPingMs: null,
    restLatencyMs: null,
    responseTimeMs: null,
    databaseStatus: 'Operational',
    cacheStatus: 'Degraded (Local)',
    system: {
      uptimeSecs: 125,
      cpuUsagePercent: null,
      processRssBytes: 42_000_000,
      peakRssBytes: 45_000_000,
      containerMemoryLimitBytes: 512 * 1024 * 1024,
      hostMemoryTotalBytes: 4096 * 1024 * 1024,
      hostMemoryUsedBytes: 1024 * 1024 * 1024,
      cpuLogicalCores: 4,
      processThreadCount: null,
      eventLoopDelayP99Ms: 1.2,
      inContainer: true,
    },
    team: { rootOwnerId: '111', publicOwnerIds: [], developerIds: [] },
    sampledAt: new Date().toISOString(),
  };

  const overview = JSON.stringify(buildBotstatsOverviewEmbed(report).toJSON());
  assert.ok(overview.includes('R I P P L E'));
  assert.ok(overview.includes('N/A'));
  assert.ok(overview.includes('MEMBERSHIPS'));
  assert.ok(overview.includes('RIPPLE TEAM'));
  assert.ok(overview.includes('BOT ID 123456'));

  const pubSys = JSON.stringify(buildBotstatsSystemEmbed(report, false).toJSON());
  const ownSys = JSON.stringify(buildBotstatsSystemEmbed(report, true).toJSON());
  assert.ok(!pubSys.includes('HOST / CONTAINER'));
  assert.ok(ownSys.includes('HOST / CONTAINER (BOT OWNER VIEW)'));
  for (const forbidden of ['DATABASE_URL', 'DISCORD_TOKEN', '/sys/fs/cgroup', '127.0.0.1']) {
    assert.ok(!ownSys.includes(forbidden));
    assert.ok(!pubSys.includes(forbidden));
  }

  assert.ok(JSON.stringify(buildBotstatsButtons(false)[0].toJSON()).includes(BOTSTATS_LIVE_BTN_ID));
  assert.ok(JSON.stringify(buildBotstatsButtons(true)[0].toJSON()).includes(BOTSTATS_STOP_BTN_ID));
});

test('HTTP REST API serves health, commands, features, status, and fails closed on internal entitlements', async () => {
  const cfg = loadConfig(
    {
      DISCORD_TOKEN: 'dummy',
      DISCORD_CLIENT_ID: '123456789012345678',
      DATABASE_URL: 'postgres://ripple:pass@localhost:5432/ripple',
      LAVALINK_NODE_1_HOST: 'localhost',
      LAVALINK_NODE_1_PASSWORD: 'pw',
      ENVIRONMENT: 'development',
    },
    'all',
  );
  const core = await RippleCore.create(cfg, null, { skipDb: true, skipRedis: true });
  const server = createApiServer(core);
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;

  try {
    const h = await fetch(`${base}/health`);
    assert.equal(h.status, 200);
    assert.equal((await h.json()).status, 'ok');

    const cmds = await fetch(`${base}/api/v1/commands`);
    assert.equal(cmds.status, 200);
    assert.equal((await cmds.json()).commands.length, 61);

    const feats = await fetch(`${base}/api/v1/features`);
    assert.equal(feats.status, 200);
    const featBody = await feats.json();
    assert.ok(featBody.features.length > 0);
    assert.ok(featBody.features.every((f) => f.availability === 'available'));

    // Internal entitlement API fails closed when PREMIUM_ADMIN_TOKEN is unset
    const internal = await fetch(`${base}/api/v1/internal/entitlements/features`);
    assert.equal(internal.status, 503);

    // Protected route rejects unauthenticated access
    const me = await fetch(`${base}/api/v1/auth/me`);
    assert.equal(me.status, 401);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    await core.shutdown();
  }
});
