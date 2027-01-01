import test from 'node:test';
import assert from 'node:assert/strict';
import {
  buildNowPlayingEmbed,
  buildPanelComponents,
  buildSettingsMenu,
  PANEL_BUTTON_ROWS,
  PANEL_BUTTONS,
  PanelCoordinator,
  resolvePanelButton,
  resolvePanelChannel,
  SUGGESTED_SELECT_ID,
} from '../src/music/dashboard/index.js';
import { buildLavalinkFiltersPayload, defaultActiveFilters, toggleFilterPreset } from '../src/music/filters/index.js';
import { emptyPlayerSnapshot, LoopMode, PlayerManager } from '../src/music/player/index.js';

function makeTrack(i) {
  return {
    entry_id: `e${i}`,
    encoded: `enc${i}`,
    identifier: `id${i}`,
    title: `Track ${i}`,
    author: `Artist ${i}`,
    length_ms: 180_000,
    is_stream: false,
    is_seekable: true,
    uri: `https://example.com/t/${i}`,
    artwork_url: null,
    source: 'youtube',
    requester_id: '1',
    requester_name: 'Harsh',
  };
}

test('control panel has exact 3x5 button grid, 15 unique versioned IDs, and suggested select menu', () => {
  assert.equal(PANEL_BUTTON_ROWS.length, 3);
  const seen = new Set();
  for (const row of PANEL_BUTTON_ROWS) {
    assert.equal(row.length, 5);
    for (const b of row) {
      assert.ok(!seen.has(b.customId));
      seen.add(b.customId);
      assert.equal(resolvePanelButton(b.customId)?.key, b.key);
    }
  }
  assert.equal(seen.size, 15);

  const rows = buildPanelComponents(emptyPlayerSnapshot('1'), [], false);
  assert.equal(rows.length, 4);
  assert.equal(rows[0].components[0].toJSON().custom_id, SUGGESTED_SELECT_ID);
  for (let i = 1; i <= 3; i++) {
    assert.equal(rows[i].components.length, 5);
  }
});

test('music dashboard embed renders disconnected, active, clickable URL, avatar fallback, and 8-item settings menu', () => {
  const emptyJson = JSON.stringify(buildNowPlayingEmbed(emptyPlayerSnapshot('1'), 'https://cdn.example.com/bot.png').toJSON());
  assert.ok(emptyJson.includes('RIPPLE • MUSIC PLAYER'));
  assert.ok(emptyJson.includes('Disconnected'));
  assert.ok(emptyJson.includes('https://cdn.example.com/bot.png'));

  const snap = emptyPlayerSnapshot('1');
  snap.connected = true;
  snap.playing = true;
  snap.current = makeTrack(1);
  snap.queue = [makeTrack(2), makeTrack(3)];
  const activeJson = JSON.stringify(buildNowPlayingEmbed(snap, 'https://cdn.example.com/bot.png').toJSON());
  assert.ok(activeJson.includes('[Track 1](https://example.com/t/1)'));
  assert.ok(activeJson.includes('03:00'));
  assert.ok(activeJson.includes('Harsh'));

  const menu = buildSettingsMenu(
    { default_volume: 80, autoplay_enabled: false, dj_mode: false, vote_skip_enabled: true, stay_247: false },
    LoopMode.TRACK,
    true,
  ).toJSON();
  assert.equal(menu.components[0].options.length, 8);
});

test('channel fallback order, stale panel rejection, coalescing, progress worker, and suggestion dedup', () => {
  assert.equal(resolvePanelChannel({ configuredMusicChannelId: '10', activeVoiceChannelId: '20', commandChannelId: '30' }), '10');
  assert.equal(resolvePanelChannel({ configuredMusicChannelId: null, activeVoiceChannelId: '20', commandChannelId: '30' }), '20');
  assert.equal(resolvePanelChannel({ configuredMusicChannelId: null, activeVoiceChannelId: null, commandChannelId: '30' }), '30');

  const coord = new PanelCoordinator();
  coord.setActivePanel('g1', { channelId: 'c1', messageId: 'm2', revision: 2 });
  assert.equal(coord.isAuthoritativeMessage('g1', 'm1'), false);
  assert.equal(coord.isAuthoritativeMessage('g1', 'm2'), true);
  assert.equal(coord.shouldCoalesceReposition('g1'), false);
  assert.equal(coord.shouldCoalesceReposition('g1'), true);
  assert.equal(coord.tryClaimProgressWorker('g1'), true);
  assert.equal(coord.tryClaimProgressWorker('g1'), false);
  coord.releaseProgressWorker('g1');
  assert.equal(coord.tryClaimProgressWorker('g1'), true);

  coord.setSuggestions('k1', [makeTrack(1), makeTrack(1), makeTrack(2)]);
  assert.equal(coord.getSuggestions('k1').length, 2);
});

test('player actor serializes 20 concurrent enqueues and supports skip/prev/move/remove/loop/filters', async () => {
  const pm = new PlayerManager();
  await Promise.all(
    Array.from({ length: 20 }, (_, i) =>
      pm.send('g1', { type: 'enqueue', tracks: [makeTrack(i)] }),
    ),
  );
  let snap = pm.getSnapshot('g1');
  assert.equal(1 + snap.queue.length, 20);

  // Move, remove, skip, previous
  await pm.send('g1', { type: 'move', from: 3, to: 1 });
  await pm.send('g1', { type: 'remove', index: 5 });
  snap = (await pm.send('g1', { type: 'skip' })).snapshot;
  assert.ok(snap.history_size >= 1);
  snap = (await pm.send('g1', { type: 'previous' })).snapshot;
  assert.ok(snap.current);

  // Loop cycle
  assert.equal((await pm.send('g1', { type: 'setLoop', mode: 'cycle' })).snapshot.loop_mode, LoopMode.TRACK);
  assert.equal((await pm.send('g1', { type: 'setLoop', mode: 'cycle' })).snapshot.loop_mode, LoopMode.QUEUE);
  assert.equal((await pm.send('g1', { type: 'setLoop', mode: 'cycle' })).snapshot.loop_mode, LoopMode.OFF);

  // Filters
  const f = defaultActiveFilters();
  toggleFilterPreset(f, 'bassboost');
  toggleFilterPreset(f, 'nightcore');
  toggleFilterPreset(f, '8d');
  const payload = buildLavalinkFiltersPayload(f);
  assert.ok(payload.equalizer);
  assert.ok(payload.timescale);
  assert.ok(payload.rotation);
  toggleFilterPreset(f, 'reset');
  assert.deepEqual(buildLavalinkFiltersPayload(f), {});
});

test('TrackExceptionEvent logs without double-advancing queue before paired TrackEndEvent', async () => {
  const { RippleCore } = await import('../src/services/core.js');
  const { loadConfig } = await import('../src/config/index.js');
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
  const warnings = [];
  const logger = { warn: (obj, msg) => warnings.push({ obj, msg }), debug: () => {}, info: () => {} };
  const core = await RippleCore.create(cfg, logger, { skipDb: true, skipRedis: true });
  try {
    await core.players.send('g99', { type: 'enqueue', tracks: [makeTrack(1), makeTrack(2)] });
    assert.equal(core.players.getSnapshot('g99').current.identifier, 'id1');

    // TrackExceptionEvent must NOT skip Track 1 yet (paired TrackEndEvent advances once)
    await core.handleLavalinkTrackEvent({
      type: 'TrackExceptionEvent',
      guildId: 'g99',
      track: { info: { title: 'Track 1' }, encoded: 'enc1' },
      exception: { severity: 'fault', message: 'YouTube playback blocked', cause: 'RuntimeException' },
    });
    assert.equal(core.players.getSnapshot('g99').current.identifier, 'id1');
    assert.equal(warnings.length, 1);
    assert.equal(warnings[0].obj.message, 'YouTube playback blocked');

    // Now paired TrackEndEvent advances cleanly to Track 2 (NOT skipping Track 2!)
    await core.handleLavalinkTrackEvent({
      type: 'TrackEndEvent',
      guildId: 'g99',
      reason: 'loadFailed',
      track: { info: { title: 'Track 1' }, encoded: 'enc1' },
    });
    assert.equal(core.players.getSnapshot('g99').current.identifier, 'id2');
  } finally {
    await core.shutdown();
  }
});

test('player actor handles swap, removedupes, leavecleanup, and voteSkip cleanly', async () => {
  const pm = new PlayerManager();
  const t1 = makeTrack(1);
  const t2 = makeTrack(2);
  const t3 = { ...makeTrack(2), entry_id: 'dup2', requester_id: '999' };
  const t4 = { ...makeTrack(4), requester_id: '777' };
  await pm.send('g2', { type: 'enqueue', tracks: [t1, t2, t3, t4] });

  const dd = await pm.send('g2', { type: 'removedupes' });
  assert.equal(dd.removed, 1);

  const sw = await pm.send('g2', { type: 'swap', a: 1, b: 2 });
  assert.equal(sw.snapshot.queue[0].identifier, 'id4');
  assert.equal(sw.snapshot.queue[1].identifier, 'id2');

  const lc = await pm.send('g2', { type: 'leavecleanup', memberIds: ['1'] });
  assert.equal(lc.removed, 1);

  const vs1 = await pm.send('g2', { type: 'voteSkip', userId: 'u1', listenerCount: 3, ratio: 0.5 });
  assert.equal(vs1.skipped, false);
  const vs2 = await pm.send('g2', { type: 'voteSkip', userId: 'u2', listenerCount: 3, ratio: 0.5 });
  assert.equal(vs2.skipped, true);

  // Stale TrackEndEvent with mismatched encoded track must not skip the active song
  const stale = await pm.send('g2', { type: 'trackEnded', eventId: 'old', reason: 'finished', encoded: 'wrong-enc' });
  assert.equal(stale.stale, true);
});
