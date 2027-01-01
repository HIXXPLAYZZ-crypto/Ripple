/**
 * Authoritative Discord VC Music Dashboard lifecycle coordinator:
 * - 8-step atomic repositioning (send new → persist → disable old → delete old)
 * - Immediate edits on state transitions & 6s debounced active-only progress worker
 * - Channel fallback: music_channel_id → active VC text chat → command channel
 * - Restart recovery & stale message reconciliation
 * - Non-blocking related-track suggestion warming
 */

import {
  buildNowPlayingEmbed,
  buildPanelComponents,
  PROGRESS_DEBOUNCE_MS,
  resolvePanelChannel,
} from '../music/dashboard/index.js';

export function attachPanelSync(client, core) {
  const logger = core.logger;

  async function resolveSendableChannel(guildId, fallbackChannelId = null) {
    const cfg = await core.getGuildConfig(guildId).catch(() => null);
    const snap = core.players.getSnapshot(guildId);
    const targetId = resolvePanelChannel({
      configuredMusicChannelId: cfg?.music_channel_id || null,
      activeVoiceChannelId: snap.voice_channel_id || null,
      commandChannelId: fallbackChannelId || snap.text_channel_id || null,
    });
    if (!targetId) return null;
    try {
      const ch = client.channels.cache.get(String(targetId)) || (await client.channels.fetch(String(targetId)));
      if (!ch || !ch.isTextBased?.() || typeof ch.send !== 'function') return null;
      return ch;
    } catch {
      return null;
    }
  }

  function currentSuggestions(snap) {
    if (!snap?.current) return [];
    const list = core.panelCoord.getSuggestions(snap.current.identifier);
    const queuedIds = new Set(snap.queue.map((t) => t.identifier));
    queuedIds.add(snap.current.identifier);
    return list.filter((t) => !queuedIds.has(t.identifier));
  }

  async function buildPayload(snap, disableAll = false) {
    return {
      embeds: [buildNowPlayingEmbed(snap, core.botAvatarUrl)],
      components: buildPanelComponents(snap, currentSuggestions(snap), disableAll),
    };
  }

  async function ensureProgressWorker(guildId) {
    const gid = String(guildId);
    if (!core.panelCoord.tryClaimProgressWorker(gid)) return;

    const timer = setInterval(async () => {
      const snap = core.players.getSnapshot(gid);
      if (!snap.playing || snap.paused || !snap.current) {
        clearInterval(timer);
        core.panelCoord.releaseProgressWorker(gid);
        return;
      }
      await editActive(gid, false).catch(() => {});
    }, PROGRESS_DEBOUNCE_MS);
    timer.unref?.();
  }

  async function disableAndDeleteOld(oldRef) {
    if (!oldRef?.channelId || !oldRef?.messageId) return;
    try {
      const ch = client.channels.cache.get(String(oldRef.channelId)) || (await client.channels.fetch(String(oldRef.channelId)));
      if (!ch?.messages) return;
      const msg = ch.messages.cache.get(String(oldRef.messageId)) || (await ch.messages.fetch(String(oldRef.messageId)));
      if (!msg || msg.author?.id !== client.user?.id) return;
      try {
        await msg.delete();
      } catch {
        await msg.edit({ components: [] }).catch(() => {});
      }
    } catch {
      // Old panel already deleted or channel inaccessible
    }
  }

  async function removeActive(guildId) {
    const gid = String(guildId);
    return core.panelCoord.runExclusive(gid, async () => {
      let active = core.panelCoord.getActivePanel(gid) || (await core.cache.getPanelRef(gid));
      if (!active && core.db) {
        const row = await core.db.getControlPanel(gid).catch(() => null);
        if (row?.channel_id && row?.message_id && String(row.message_id) !== '0') {
          active = { channelId: String(row.channel_id), messageId: String(row.message_id) };
        }
      }
      core.panelCoord.clearActivePanel(gid);
      await core.cache.invalidatePanelRef(gid);
      if (core.db) {
        await core.db.deleteControlPanel(gid).catch(() => {});
      }
      if (active) {
        await disableAndDeleteOld(active);
      }
    });
  }

  async function editActive(guildId, forceSignificant = false) {
    const gid = String(guildId);
    return core.panelCoord.runExclusive(gid, async () => {
      const snap = core.players.getSnapshot(gid);
      if (!snap.connected && !snap.current && !snap.stay_247) {
        const active = core.panelCoord.getActivePanel(gid) || (await core.cache.getPanelRef(gid));
        core.panelCoord.clearActivePanel(gid);
        await core.cache.invalidatePanelRef(gid);
        if (core.db) await core.db.deleteControlPanel(gid).catch(() => {});
        if (active) await disableAndDeleteOld(active);
        return;
      }
      if (!forceSignificant && !core.panelCoord.shouldEdit(gid, snap.revision, false)) {
        return;
      }
      if (forceSignificant) core.panelCoord.shouldEdit(gid, snap.revision, true);

      let active = core.panelCoord.getActivePanel(gid);
      if (!active && core.db) {
        const row = await core.db.getControlPanel(gid).catch(() => null);
        if (row && row.enabled && row.channel_id && row.message_id && String(row.message_id) !== '0') {
          active = { channelId: String(row.channel_id), messageId: String(row.message_id), revision: Number(row.revision || 1) };
          core.panelCoord.setActivePanel(gid, active);
        }
      }
      if (!active) return;

      try {
        const ch = client.channels.cache.get(active.channelId) || (await client.channels.fetch(active.channelId));
        const msg = ch?.messages?.cache?.get(active.messageId) || (await ch?.messages?.fetch(active.messageId));
        if (!msg) throw new Error('missing_panel');
        const payload = await buildPayload(snap, false);
        await msg.edit(payload);
        if (snap.playing && !snap.paused && snap.current) {
          ensureProgressWorker(gid);
        }
      } catch (err) {
        if (err?.code === 10008 || err?.message === 'missing_panel') {
          core.panelCoord.clearActivePanel(gid);
          const row = core.db ? await core.db.getControlPanel(gid).catch(() => null) : null;
          if (!row || row.enabled) {
            await repositionInner(gid, active.channelId, true);
          }
        } else {
          logger?.debug({ guildId: gid, err: err?.message }, 'Panel edit skipped');
        }
      }
    });
  }

  async function repositionInner(guildId, fallbackChannelId = null, bypassCoalesce = false) {
    const gid = String(guildId);
    const panelRow = core.db ? await core.db.getControlPanel(gid).catch(() => null) : null;
    if (panelRow && !panelRow.enabled) return;
    if (panelRow && !panelRow.auto_reposition && !bypassCoalesce && core.panelCoord.getActivePanel(gid)) {
      await editActive(gid, true);
      return;
    }
    if (!bypassCoalesce && core.panelCoord.shouldCoalesceReposition(gid)) {
      return;
    }

    const ch = await resolveSendableChannel(gid, fallbackChannelId);
    if (!ch) return;

    const prev = core.panelCoord.getActivePanel(gid) || (await core.cache.getPanelRef(gid));
    const snap = core.players.getSnapshot(gid);
    const payload = await buildPayload(snap, false);

    let sent;
    try {
      sent = await ch.send(payload);
    } catch (err) {
      logger?.warn({ guildId: gid, err: err.message }, 'Failed to send replacement music dashboard; keeping old');
      return;
    }

    let revision = (prev?.revision || 0) + 1;
    if (core.db) {
      revision = await core.db
        .upsertControlPanelFull(gid, ch.id, sent.id, 'v1', core.instanceId)
        .catch(() => revision);
    }
    const newRef = { channelId: String(ch.id), messageId: String(sent.id), revision };
    core.panelCoord.setActivePanel(gid, newRef);
    await core.cache.setPanelRef(gid, newRef);

    if (prev && prev.messageId !== sent.id) {
      await disableAndDeleteOld(prev);
    }
    if (snap.playing && !snap.paused && snap.current) {
      ensureProgressWorker(gid);
    }
  }

  async function reposition(guildId, fallbackChannelId = null, bypassCoalesce = false) {
    const gid = String(guildId);
    return core.panelCoord.runExclusive(gid, () =>
      repositionInner(gid, fallbackChannelId, bypassCoalesce),
    );
  }

  function warmSuggestions(guildId, track) {
    if (!track?.title) return;
    const key = track.identifier || track.title;
    if (core.panelCoord.getSuggestions(key).length > 0) return;
    // Delay slightly so recommendation lookup never competes with track audio startup
    const timer = setTimeout(() => {
      const snap = core.players.getSnapshot(guildId);
      if (!snap.current || snap.current.identifier !== track.identifier) return;
      core
        .resolveTracks(`${track.author || ''} ${track.title}`, core.botId || '0', 'Suggested')
        .then((res) => {
          const filtered = (res.tracks || []).filter((t) => t.identifier !== track.identifier);
          if (filtered.length > 0) {
            core.panelCoord.setSuggestions(key, filtered);
            editActive(guildId, false).catch(() => {});
          }
        })
        .catch(() => {});
    }, 3000);
    timer.unref?.();
  }

  async function recoverExistingPanels() {
    for (const guild of client.guilds.cache.values()) {
      try {
        const row = core.db ? await core.db.getControlPanel(guild.id).catch(() => null) : null;
        if (row && row.enabled && row.channel_id && row.message_id && String(row.message_id) !== '0') {
          core.panelCoord.setActivePanel(guild.id, {
            channelId: String(row.channel_id),
            messageId: String(row.message_id),
            revision: Number(row.revision || 1),
          });
          const qRow = core.db ? await core.db.loadQueuePersistence(guild.id).catch(() => null) : null;
          if (qRow) {
            const botInVc = guild.members?.me?.voice?.channelId || null;
            if (botInVc) {
              await core.players.send(guild.id, { type: 'restore', row: qRow }).catch(() => {});
            }
          }
          await editActive(guild.id, true);
        }
      } catch {
        // ignore individual guild recovery failure
      }
    }
  }

  core.panelHooks = { reposition, editActive, removeActive, warmSuggestions, recoverExistingPanels };
  return core.panelHooks;
}
