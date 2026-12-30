/**
 * Honest micro-benchmark for Ripple Node.js runtime (`npm run bench`).
 * Measures real startup/import latency, idle RSS, command lookup/parse latency,
 * cache hit latency, and player actor enqueue throughput.
 */

import { performance } from 'node:perf_hooks';

const t0 = performance.now();
const { BoundedCache } = await import('../src/cache/index.js');
const { parsePrefixMessage } = await import('../src/commands/prefix.js');
const { resolveCommand } = await import('../src/commands/registry.js');
const { PlayerManager } = await import('../src/music/player/index.js');
const { buildNowPlayingEmbed, buildPanelComponents } = await import('../src/music/dashboard/index.js');
const importMs = performance.now() - t0;

const rssMiB = (process.memoryUsage.rss() / (1024 * 1024)).toFixed(2);
const heapMiB = (process.memoryUsage().heapUsed / (1024 * 1024)).toFixed(2);

// 1. Command resolution latency (10,000 lookups)
const cmdStart = performance.now();
for (let i = 0; i < 10_000; i++) {
  resolveCommand(i % 2 === 0 ? 'play' : 'botinfo');
  parsePrefixMessage({ content: '!p midnight city', botId: '123456', guildPrefix: '!' });
}
const cmdTotalMs = performance.now() - cmdStart;

// 2. Bounded local cache hit latency (10,000 ops)
const cache = new BoundedCache(1000, 60_000);
cache.set('g1', { prefix: '!', default_volume: 80 });
const cacheStart = performance.now();
for (let i = 0; i < 10_000; i++) cache.get('g1');
const cacheTotalMs = performance.now() - cacheStart;

// 3. Player actor serialized enqueue throughput (200 ops in batches <= mailbox depth 64)
const pm = new PlayerManager();
const pStart = performance.now();
for (let batch = 0; batch < 4; batch++) {
  await Promise.all(
    Array.from({ length: 50 }, (_, j) => {
      const i = batch * 50 + j;
      return pm.send('12345', {
        type: 'enqueue',
        tracks: [{
          entry_id: `e${i}`,
          encoded: `enc${i}`,
          identifier: `id${i}`,
          title: `Track ${i}`,
          author: 'Artist',
          length_ms: 180_000,
          is_stream: false,
          is_seekable: true,
          source: 'youtube',
          requester_id: '1',
          requester_name: 'Bench',
        }],
      });
    }),
  );
}
const pTotalMs = performance.now() - pStart;

// 4. Dashboard render latency (1,000 renders)
const snap = pm.getSnapshot('12345');
const dStart = performance.now();
for (let i = 0; i < 1000; i++) {
  buildNowPlayingEmbed(snap, null);
  buildPanelComponents(snap, [], false);
}
const dTotalMs = performance.now() - dStart;

console.log(
  JSON.stringify(
    {
      nodeVersion: process.version,
      moduleLoadMs: Number(importMs.toFixed(2)),
      rssMiB: Number(rssMiB),
      heapUsedMiB: Number(heapMiB),
      cmdParseAndResolveAvgUs: Number(((cmdTotalMs * 1000) / 10_000).toFixed(2)),
      localCacheHitAvgUs: Number(((cacheTotalMs * 1000) / 10_000).toFixed(2)),
      playerEnqueue200Ms: Number(pTotalMs.toFixed(2)),
      queuedAfter200Ops: 1 + snap.queue.length,
      dashboardBuildAvgMs: Number((dTotalMs / 1000).toFixed(3)),
    },
    null,
    2,
  ),
);
