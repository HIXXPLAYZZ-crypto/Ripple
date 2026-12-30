/**
 * Shared non-blocking telemetry sampler & bounded-cardinality Prometheus metrics.
 *
 * Measures real:
 * - Bot uptime (monotonic clock)
 * - Process CPU% across real sampled intervals (normalized across logical cores)
 * - Process RSS bytes & peak RSS bytes
 * - Linux Docker/K8s cgroup v2/v1 memory limits (distinct from host RAM)
 * - Host memory total/used & logical CPU core count
 * - Event-loop delay (p99 via `perf_hooks.monitorEventLoopDelay`)
 * - Discord REST RTT, command response time, cache hit/miss rates
 * - Bounded 60-sample CPU/RSS history ring buffers
 */

import fs from 'node:fs';
import os from 'node:os';
import { monitorEventLoopDelay, performance } from 'node:perf_hooks';

const MAX_HISTORY_SAMPLES = 60;

export function detectContainerMemoryLimit() {
  if (process.platform !== 'linux') {
    return { limitBytes: null, inContainer: false };
  }
  let inContainer = false;
  try {
    if (fs.existsSync('/.dockerenv')) inContainer = true;
    else if (fs.existsSync('/proc/1/cgroup')) {
      const cgroup = fs.readFileSync('/proc/1/cgroup', 'utf8');
      if (cgroup.includes('docker') || cgroup.includes('kubepods') || cgroup.includes('containerd')) {
        inContainer = true;
      }
    }
  } catch {
    // ignore
  }

  // cgroup v2
  try {
    const raw = fs.readFileSync('/sys/fs/cgroup/memory.max', 'utf8').trim();
    if (raw !== 'max' && /^\d+$/.test(raw)) {
      const val = Number(raw);
      if (val > 0 && val < 2 ** 50) return { limitBytes: val, inContainer: true };
    }
  } catch {
    // fall through to cgroup v1
  }

  // cgroup v1
  try {
    const raw = fs.readFileSync('/sys/fs/cgroup/memory/memory.limit_in_bytes', 'utf8').trim();
    if (/^\d+$/.test(raw)) {
      const val = Number(raw);
      if (val > 0 && val < 2 ** 50) return { limitBytes: val, inContainer: true };
    }
  } catch {
    // ignore
  }

  return { limitBytes: null, inContainer };
}

function readProcessThreadCount() {
  if (process.platform !== 'linux') return null;
  try {
    const status = fs.readFileSync('/proc/self/status', 'utf8');
    for (const line of status.split('\n')) {
      if (line.startsWith('Threads:')) {
        const val = Number(line.slice('Threads:'.length).trim());
        if (Number.isFinite(val) && val > 0) return val;
      }
    }
  } catch {
    // ignore
  }
  return null;
}

export class TelemetrySampler {
  constructor() {
    this.startedAtNs = process.hrtime.bigint();
    this.prevCpuUsage = process.cpuUsage();
    this.prevSampleTimeNs = process.hrtime.bigint();
    this.peakRssBytes = process.memoryUsage.rss();
    this.lastResponseTimeMs = null;
    this.lastRestLatencyMs = null;
    this.lastDbLatencyMs = null;
    this.lastRedisLatencyMs = null;
    this.lastLavalinkLatencyMs = null;
    this.activeGuilds = 0;
    this.activePlayers = 0;
    this.totalQueueTracks = 0;
    this.gatewayLatencyMs = null;
    this.wsConnections = 0;
    this.cacheHitsLocal = 0;
    this.cacheHitsRedis = 0;
    this.cacheMissesLocal = 0;
    this.cacheMissesRedis = 0;
    this.commandExecutions = 0;
    this.commandErrors = 0;
    this.playerRecoveries = 0;
    this.redisAvailable = 0;
    this.cpuHistory = [];
    this.rssMbHistory = [];
    this.timer = null;

    this.loopHistogram = monitorEventLoopDelay({ resolution: 20 });
    this.loopHistogram.enable();

    const { limitBytes, inContainer } = detectContainerMemoryLimit();
    const totalHost = os.totalmem();
    const freeHost = os.freemem();
    this.currentSnapshot = {
      uptimeSecs: 0,
      cpuUsagePercent: null,
      processRssBytes: this.peakRssBytes,
      peakRssBytes: this.peakRssBytes,
      containerMemoryLimitBytes: limitBytes,
      hostMemoryTotalBytes: totalHost > 0 ? totalHost : null,
      hostMemoryUsedBytes: totalHost >= freeHost ? totalHost - freeHost : null,
      cpuLogicalCores: Math.max(1, os.cpus().length),
      processThreadCount: readProcessThreadCount(),
      eventLoopDelayP99Ms: null,
      inContainer,
      sampledAt: new Date().toISOString(),
    };
  }

  uptimeSecs() {
    return Number((process.hrtime.bigint() - this.startedAtNs) / 1_000_000_000n);
  }

  recordResponseTimeMs(ms) {
    if (Number.isFinite(ms) && ms >= 0) this.lastResponseTimeMs = Math.round(ms);
  }

  recordRestLatencyMs(ms) {
    if (Number.isFinite(ms) && ms >= 0) this.lastRestLatencyMs = Math.round(ms);
  }

  recordDbLatencyMs(ms) {
    if (Number.isFinite(ms) && ms >= 0) this.lastDbLatencyMs = Math.round(ms * 10) / 10;
  }

  recordRedisLatencyMs(ms) {
    if (Number.isFinite(ms) && ms >= 0) this.lastRedisLatencyMs = Math.round(ms * 10) / 10;
  }

  cacheHitRatePercent() {
    const hits = this.cacheHitsLocal + this.cacheHitsRedis;
    const misses = this.cacheMissesLocal + this.cacheMissesRedis;
    const total = hits + misses;
    return total > 0 ? (hits / total) * 100 : null;
  }

  sampleNow() {
    const nowNs = process.hrtime.bigint();
    const elapsedMicros = Number((nowNs - this.prevSampleTimeNs) / 1_000n);
    const deltaCpu = process.cpuUsage(this.prevCpuUsage);
    const cores = Math.max(1, os.cpus().length);

    let cpuPct = null;
    if (elapsedMicros > 0) {
      const cpuMicros = deltaCpu.user + deltaCpu.system;
      cpuPct = Math.min(100, Math.max(0, (cpuMicros / (elapsedMicros * cores)) * 100));
    }
    this.prevCpuUsage = process.cpuUsage();
    this.prevSampleTimeNs = nowNs;

    const rss = process.memoryUsage.rss();
    if (rss > this.peakRssBytes) this.peakRssBytes = rss;

    const { limitBytes, inContainer } = detectContainerMemoryLimit();
    const totalHost = os.totalmem();
    const freeHost = os.freemem();

    const p99Ns = this.loopHistogram.percentile(99);
    const eventLoopDelayP99Ms = Number.isFinite(p99Ns) && p99Ns > 0 ? Math.round((p99Ns / 1e6) * 10) / 10 : null;
    this.loopHistogram.reset();

    this.currentSnapshot = {
      uptimeSecs: this.uptimeSecs(),
      cpuUsagePercent: cpuPct,
      processRssBytes: rss > 0 ? rss : null,
      peakRssBytes: this.peakRssBytes > 0 ? this.peakRssBytes : null,
      containerMemoryLimitBytes: limitBytes,
      hostMemoryTotalBytes: totalHost > 0 ? totalHost : null,
      hostMemoryUsedBytes: totalHost >= freeHost ? totalHost - freeHost : null,
      cpuLogicalCores: cores,
      processThreadCount: readProcessThreadCount(),
      eventLoopDelayP99Ms,
      inContainer,
      sampledAt: new Date().toISOString(),
    };

    if (cpuPct !== null) {
      if (this.cpuHistory.length >= MAX_HISTORY_SAMPLES) this.cpuHistory.shift();
      this.cpuHistory.push(cpuPct);
    }
    if (rss > 0) {
      if (this.rssMbHistory.length >= MAX_HISTORY_SAMPLES) this.rssMbHistory.shift();
      this.rssMbHistory.push(rss / (1024 * 1024));
    }
    return this.currentSnapshot;
  }

  snapshot() {
    return { ...this.currentSnapshot, uptimeSecs: this.uptimeSecs() };
  }

  history() {
    return {
      cpu: [...this.cpuHistory],
      rssMb: [...this.rssMbHistory],
    };
  }

  startBackgroundLoop(intervalMs = 5000) {
    if (this.timer) return;
    this.timer = setInterval(() => this.sampleNow(), intervalMs);
    this.timer.unref?.();
  }

  stop() {
    if (this.timer) {
      clearInterval(this.timer);
      this.timer = null;
    }
    this.loopHistogram.disable();
  }

  renderPrometheusMetrics() {
    const snap = this.snapshot();
    const lines = [
      '# HELP ripple_process_uptime_seconds Monotonic process uptime in seconds.',
      '# TYPE ripple_process_uptime_seconds gauge',
      `ripple_process_uptime_seconds ${snap.uptimeSecs}`,
      '# HELP ripple_process_rss_bytes Resident set size in bytes.',
      '# TYPE ripple_process_rss_bytes gauge',
      `ripple_process_rss_bytes ${snap.processRssBytes ?? 0}`,
      '# HELP ripple_process_cpu_percent Normalized process CPU utilization percentage.',
      '# TYPE ripple_process_cpu_percent gauge',
      `ripple_process_cpu_percent ${(snap.cpuUsagePercent ?? 0).toFixed(2)}`,
      '# HELP ripple_event_loop_delay_p99_ms Event loop delay p99 in milliseconds.',
      '# TYPE ripple_event_loop_delay_p99_ms gauge',
      `ripple_event_loop_delay_p99_ms ${snap.eventLoopDelayP99Ms ?? 0}`,
      '# HELP ripple_active_guilds Number of active guilds.',
      '# TYPE ripple_active_guilds gauge',
      `ripple_active_guilds ${this.activeGuilds}`,
      '# HELP ripple_active_players Number of active audio players.',
      '# TYPE ripple_active_players gauge',
      `ripple_active_players ${this.activePlayers}`,
      '# HELP ripple_total_queue_tracks Total tracks across active queues.',
      '# TYPE ripple_total_queue_tracks gauge',
      `ripple_total_queue_tracks ${this.totalQueueTracks}`,
      '# HELP ripple_gateway_latency_ms Discord gateway heartbeat latency in ms.',
      '# TYPE ripple_gateway_latency_ms gauge',
      `ripple_gateway_latency_ms ${this.gatewayLatencyMs ?? 0}`,
      '# HELP ripple_lavalink_node_latency_ms Best Lavalink node latency in ms.',
      '# TYPE ripple_lavalink_node_latency_ms gauge',
      `ripple_lavalink_node_latency_ms ${this.lastLavalinkLatencyMs ?? 0}`,
      '# HELP ripple_redis_available 1 if Redis is healthy, 0 if degraded.',
      '# TYPE ripple_redis_available gauge',
      `ripple_redis_available ${this.redisAvailable}`,
      '# HELP ripple_ws_connections Active WebSocket client connections.',
      '# TYPE ripple_ws_connections gauge',
      `ripple_ws_connections ${this.wsConnections}`,
      '# HELP ripple_command_executions_total Total commands executed.',
      '# TYPE ripple_command_executions_total counter',
      `ripple_command_executions_total ${this.commandExecutions}`,
      '# HELP ripple_command_errors_total Total command errors.',
      '# TYPE ripple_command_errors_total counter',
      `ripple_command_errors_total ${this.commandErrors}`,
      '# HELP ripple_cache_hits_total Cache hits by tier.',
      '# TYPE ripple_cache_hits_total counter',
      `ripple_cache_hits_total{tier="local"} ${this.cacheHitsLocal}`,
      `ripple_cache_hits_total{tier="redis"} ${this.cacheHitsRedis}`,
      '# HELP ripple_cache_misses_total Cache misses by tier.',
      '# TYPE ripple_cache_misses_total counter',
      `ripple_cache_misses_total{tier="local"} ${this.cacheMissesLocal}`,
      `ripple_cache_misses_total{tier="redis"} ${this.cacheMissesRedis}`,
      '# HELP ripple_player_recoveries_total Total player recovery events.',
      '# TYPE ripple_player_recoveries_total counter',
      `ripple_player_recoveries_total ${this.playerRecoveries}`,
    ];
    return `${lines.join('\n')}\n`;
  }

  static nowMs() {
    return performance.now();
  }
}

export function effectiveMemoryLimitBytes(snap) {
  if (!snap) return null;
  const lim = snap.containerMemoryLimitBytes ?? snap.hostMemoryTotalBytes;
  return lim && lim > 0 ? lim : null;
}

export function memoryUtilizationPercent(snap) {
  const rss = snap?.processRssBytes;
  const lim = effectiveMemoryLimitBytes(snap);
  if (!rss || !lim) return null;
  return (rss / lim) * 100;
}
