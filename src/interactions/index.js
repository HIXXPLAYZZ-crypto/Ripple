/**
 * Component (Button / String Select Menu) and Modal interaction handlers:
 * - Signature 3×5 music control panel buttons (15 versioned IDs)
 * - Suggested songs select menu
 * - Filters / Voice Effects / Settings submenus & modals
 * - Botstats interactive buttons + live monitor lifecycle
 * - Premium locked-feature buttons
 */

import { ActionRowBuilder, ButtonBuilder, ButtonStyle, EmbedBuilder } from 'discord.js';
import {
  BOTSTATS_DETAILS_BTN_ID,
  BOTSTATS_LIVE_BTN_ID,
  BOTSTATS_REFRESH_BTN_ID,
  BOTSTATS_SHARDS_BTN_ID,
  BOTSTATS_STOP_BTN_ID,
  BRAND_COLORS,
  buildBotstatsButtons,
  buildBotstatsDetailedEmbed,
  buildBotstatsOverviewEmbed,
  buildBotstatsShardsEmbed,
} from '../monitoring/embeds.js';
import {
  buildAvailableFeaturesEmbed,
  buildDefaultVolumeModal,
  buildFiltersMenu,
  buildLockedFeatureButtons,
  buildLockedFeatureEmbed,
  buildSettingsMenu,
  buildVoiceEffectsMenu,
  buildVoiceEffectsModal,
  FILTER_SELECT_ID,
  resolvePanelButton,
  SETTINGS_SELECT_ID,
  SETTINGS_VOLUME_MODAL_ID,
  SUGGESTED_SELECT_ID,
  VOICE_EFFECTS_MODAL_ID,
  VOICE_EFFECTS_SELECT_ID,
} from '../music/dashboard/index.js';
import {
  ExecutionContext,
  FeatureId,
  PREMIUM_EXPLORE_BTN_ID,
  PREMIUM_VIEW_FEATURES_BTN_ID,
} from '../premium/registry.js';
import { EntitlementService } from '../premium/service.js';
import { RippleError } from '../utils/errors.js';
import { truncate } from '../utils/format.js';

function infoEmbed(title, description) {
  return new EmbedBuilder().setTitle(title).setDescription(description).setColor(BRAND_COLORS.ELECTRIC_BLUE);
}

export function startLiveMonitorSession(core, message, userId) {
  const msgId = message.id;
  if (core.liveMonitors.has(msgId)) return false;

  const timer = setInterval(async () => {
    if (!core.liveMonitors.has(msgId)) {
      clearInterval(timer);
      return;
    }
    try {
      const report = await core.buildBotstatsReport();
      await message.edit({
        embeds: [buildBotstatsOverviewEmbed(report)],
        components: buildBotstatsButtons(true),
      });
    } catch {
      core.liveMonitors.stop(msgId);
    }
  }, 5000);
  timer.unref?.();

  // Auto-stop after 5 minutes to prevent runaway edits
  const timeout = setTimeout(() => {
    core.liveMonitors.stop(msgId);
    message.edit({ components: buildBotstatsButtons(false) }).catch(() => {});
  }, 5 * 60 * 1000);
  timeout.unref?.();

  return core.liveMonitors.register(msgId, {
    channelId: message.channelId,
    userId,
    stopFn: () => {
      clearInterval(timer);
      clearTimeout(timeout);
    },
  });
}

async function replyError(interaction, err) {
  if (err instanceof RippleError && err.code === 'PREMIUM_REQUIRED') {
    const payload = {
      embeds: [buildLockedFeatureEmbed(err.featureName, err.requiredPlan, err.currentPlan)],
      components: buildLockedFeatureButtons(null, null),
      ephemeral: true,
    };
    if (interaction.deferred || interaction.replied) await interaction.followUp(payload).catch(() => {});
    else await interaction.reply(payload).catch(() => {});
    return;
  }
  const message = err instanceof RippleError ? err.publicMessage() : 'Action failed. Please try again.';
  const payload = {
    embeds: [new EmbedBuilder().setTitle('Notice').setDescription(message).setColor(BRAND_COLORS.ERROR)],
    ephemeral: true,
  };
  if (interaction.deferred || interaction.replied) await interaction.followUp(payload).catch(() => {});
  else await interaction.reply(payload).catch(() => {});
}

export async function handleComponentInteraction(core, interaction, permCtx) {
  const customId = interaction.customId;
  const gid = interaction.guildId;

  // --- Premium info buttons ---
  if (customId === PREMIUM_EXPLORE_BTN_ID || customId === PREMIUM_VIEW_FEATURES_BTN_ID) {
    await interaction.reply({ embeds: [buildAvailableFeaturesEmbed()], ephemeral: true });
    return;
  }

  // --- Botstats interactive buttons ---
  if (
    [
      BOTSTATS_REFRESH_BTN_ID,
      BOTSTATS_DETAILS_BTN_ID,
      BOTSTATS_SHARDS_BTN_ID,
      BOTSTATS_LIVE_BTN_ID,
      BOTSTATS_STOP_BTN_ID,
    ].includes(customId)
  ) {
    if (customId === BOTSTATS_STOP_BTN_ID) {
      core.liveMonitors.stop(interaction.message.id);
      const report = await core.buildBotstatsReport();
      await interaction.update({
        embeds: [buildBotstatsOverviewEmbed(report)],
        components: buildBotstatsButtons(false),
      });
      return;
    }

    if (customId === BOTSTATS_DETAILS_BTN_ID || customId === BOTSTATS_LIVE_BTN_ID) {
      const featureId =
        customId === BOTSTATS_DETAILS_BTN_ID
          ? FeatureId.DETAILED_PERFORMANCE_STATS
          : FeatureId.ADVANCED_LIVE_PING_MONITORING;
      const dec = await core.entitlements.authorizeFeature(
        interaction.user.id,
        gid,
        featureId,
        ExecutionContext.COMPONENT,
      );
      if (!dec.allowed) {
        EntitlementService.assertAllowed(dec);
      }
    }

    const report = await core.buildBotstatsReport();
    if (customId === BOTSTATS_REFRESH_BTN_ID) {
      await interaction.update({
        embeds: [buildBotstatsOverviewEmbed(report)],
        components: buildBotstatsButtons(core.liveMonitors.has(interaction.message.id)),
      });
    } else if (customId === BOTSTATS_DETAILS_BTN_ID) {
      await interaction.update({
        embeds: [buildBotstatsDetailedEmbed(report)],
        components: buildBotstatsButtons(false),
      });
    } else if (customId === BOTSTATS_SHARDS_BTN_ID) {
      await interaction.update({
        embeds: [buildBotstatsShardsEmbed(report)],
        components: buildBotstatsButtons(false),
      });
    } else if (customId === BOTSTATS_LIVE_BTN_ID) {
      await interaction.update({
        embeds: [buildBotstatsOverviewEmbed(report)],
        components: buildBotstatsButtons(true),
      });
      startLiveMonitorSession(core, interaction.message, interaction.user.id);
    }
    return;
  }

  // --- Stop confirmation buttons ---
  if (customId === 'ripple:v1:ctrl:stop:cancel') {
    await interaction.update({
      embeds: [infoEmbed('Cancelled', 'Playback continues uninterrupted.')],
      components: [],
    });
    return;
  }
  if (customId === 'ripple:v1:ctrl:stop:confirm') {
    if (!gid) throw RippleError.validation('This control panel only works inside a server.');
    const snap = core.players.getSnapshot(gid);
    const cfg = await core.getGuildConfig(gid);
    if (!permCtx.userVoiceChannelId) throw RippleError.validation('Join the voice channel first to control playback.');
    if (snap.connected && snap.voice_channel_id && String(snap.voice_channel_id) !== String(permCtx.userVoiceChannelId)) {
      throw RippleError.validation('You must be in the same voice channel as Ripple.');
    }
    if (cfg.dj_mode && !permCtx.isDj && !permCtx.canManageGuild && !permCtx.isDeveloper) {
      throw RippleError.forbidden('DJ mode is enabled.');
    }
    await interaction.update({
      embeds: [infoEmbed('Stopped', 'Playback stopped and queue cleared.')],
      components: [],
    });
    await core.executePlaybackAction(gid, { type: 'stop' }, interaction.user.id);
    return;
  }

  // --- Music Control Panel buttons ---
  const panelBtn = resolvePanelButton(customId);
  if (panelBtn) {
    if (!gid) throw RippleError.validation('This control panel only works inside a server.');

    // Reject stale dashboards
    const active = core.panelCoord.getActivePanel(gid);
    if (active && active.messageId !== interaction.message.id) {
      await interaction.reply({
        embeds: [infoEmbed('Outdated Panel', 'This music dashboard has been replaced by a newer one.')],
        ephemeral: true,
      });
      return;
    }

    const snap = core.players.getSnapshot(gid);
    const cfg = await core.getGuildConfig(gid);

    // Ephemeral submenu triggers (no voice required for Settings)
    if (panelBtn.key === 'settings') {
      if (!permCtx.canManageGuild && !permCtx.isDeveloper) {
        throw RippleError.forbidden('You need Manage Server permission to adjust settings.');
      }
      const panelRow = core.db ? await core.db.getControlPanel(gid).catch(() => null) : null;
      await interaction.reply({
        embeds: [infoEmbed('Settings', 'Adjust server playback settings below.')],
        components: [buildSettingsMenu(cfg, snap.loop_mode, panelRow ? Boolean(panelRow.auto_reposition) : true)],
        ephemeral: true,
      });
      return;
    }

    if (panelBtn.key === 'favorite') {
      if (!snap.current) throw RippleError.conflict('Nothing is currently playing.');
      if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
      const added = await core.db.addFavorite(interaction.user.id, snap.current);
      await interaction.reply({
        embeds: [infoEmbed(added ? 'Saved to Favorites' : 'Already Saved', `**${truncate(snap.current.title, 60)}**`)],
        ephemeral: true,
      });
      return;
    }

    // All remaining controls require voice membership in same channel
    if (!permCtx.userVoiceChannelId) {
      throw RippleError.validation('Join the voice channel first to control playback.');
    }
    if (snap.connected && snap.voice_channel_id && String(snap.voice_channel_id) !== String(permCtx.userVoiceChannelId)) {
      throw RippleError.validation('You must be in the same voice channel as Ripple.');
    }
    if (cfg.dj_mode && !permCtx.isDj && !permCtx.canManageGuild && !permCtx.isDeveloper) {
      throw RippleError.forbidden('DJ mode is enabled.');
    }

    if (panelBtn.key === 'filters') {
      await interaction.reply({
        embeds: [infoEmbed('Audio Filters', 'Select a Lavalink DSP preset to toggle.')],
        components: [buildFiltersMenu(snap)],
        ephemeral: true,
      });
      return;
    }

    if (panelBtn.key === 'voice_effects') {
      await interaction.reply({
        embeds: [infoEmbed('Voice Effects', 'Select a voice effect preset or open the custom DSP modal.')],
        components: [buildVoiceEffectsMenu()],
        ephemeral: true,
      });
      return;
    }

    if (panelBtn.key === 'stop') {
      await interaction.reply({
        embeds: [
          infoEmbed(
            'Stop Playback?',
            'This will stop the current song, clear the queue, and disconnect Ripple from VC.',
          ),
        ],
        components: [
          new ActionRowBuilder().addComponents(
            new ButtonBuilder()
              .setCustomId('ripple:v1:ctrl:stop:confirm')
              .setLabel('Confirm Stop')
              .setStyle(ButtonStyle.Danger),
            new ButtonBuilder()
              .setCustomId('ripple:v1:ctrl:stop:cancel')
              .setLabel('Cancel')
              .setStyle(ButtonStyle.Secondary),
          ),
        ],
        ephemeral: true,
      });
      return;
    }

    await interaction.deferUpdate();
    switch (panelBtn.key) {
      case 'play_resume': await core.executePlaybackAction(gid, { type: 'resume' }, interaction.user.id); break;
      case 'previous': await core.executePlaybackAction(gid, { type: 'previous' }, interaction.user.id); break;
      case 'pause': await core.executePlaybackAction(gid, { type: 'pause' }, interaction.user.id); break;
      case 'skip': await core.executePlaybackAction(gid, { type: 'skip' }, interaction.user.id); break;
      case 'loop': await core.executePlaybackAction(gid, { type: 'set_loop', mode: 'cycle' }, interaction.user.id); break;
      case 'vol_down': await core.executePlaybackAction(gid, { type: 'set_volume', volume: Math.max(0, snap.volume - 10) }, interaction.user.id); break;
      case 'vol_up': await core.executePlaybackAction(gid, { type: 'set_volume', volume: Math.min(150, snap.volume + 10) }, interaction.user.id); break;
      case 'seek_back_15': {
        const r = await core.players.send(gid, { type: 'seekRelative', deltaMs: -15_000 });
        await core.syncPlayerToLavalink(gid, r.snapshot, { seekMs: r.snapshot.position_ms });
        await core.persistAndPublishSnapshot(gid, r.snapshot);
        await core.panelHooks?.editActive?.(gid, true);
        break;
      }
      case 'seek_fwd_15': {
        const r = await core.players.send(gid, { type: 'seekRelative', deltaMs: 15_000 });
        await core.syncPlayerToLavalink(gid, r.snapshot, { seekMs: r.snapshot.position_ms });
        await core.persistAndPublishSnapshot(gid, r.snapshot);
        await core.panelHooks?.editActive?.(gid, true);
        break;
      }
      case 'shuffle': await core.executePlaybackAction(gid, { type: 'shuffle' }, interaction.user.id); break;
      default: break;
    }
    return;
  }

  // --- Interactive /search Track Picker ---
  if (customId.startsWith('ripple:v1:search:select:')) {
    const ownerId = customId.split(':').pop();
    if (ownerId && String(interaction.user.id) !== ownerId) {
      await interaction.reply({ embeds: [infoEmbed('Not Your Search', 'Run `/search` to pick your own track.')], ephemeral: true });
      return;
    }
    if (!permCtx.userVoiceChannelId) throw RippleError.validation('Join a voice channel first.');
    const selectedId = interaction.values?.[0];
    const results = core.panelCoord.getSuggestions(`search:${gid}:${ownerId}`);
    const track = results.find((t) => (t.identifier || '') === selectedId) || results[0];
    if (!track) throw RippleError.notFound('Search results expired. Run `/search` again.');
    await interaction.deferUpdate();
    const cfg = await core.getGuildConfig(gid);
    const enq = await core.players.send(
      gid,
      { type: 'enqueue', tracks: [track], voiceChannelId: permCtx.userVoiceChannelId, textChannelId: interaction.channelId },
      cfg?.default_volume ?? 80,
    );
    const trackToStart = enq.startedTrack || (!enq.snapshot.playing && enq.snapshot.current ? enq.snapshot.current : null);
    if (trackToStart) {
      core.voiceSender?.(gid, permCtx.userVoiceChannelId);
      await core.ensureVoiceReady?.(gid, permCtx.userVoiceChannelId, 5000);
      await core.syncPlayerToLavalink(gid, enq.snapshot, { playTrack: trackToStart });
      core.panelHooks?.warmSuggestions?.(gid, trackToStart);
    }
    await core.persistAndPublishSnapshot(gid, enq.snapshot, 'QUEUE_UPDATE');
    await core.panelHooks?.reposition?.(gid, interaction.channelId);
    await interaction.editReply({
      embeds: [infoEmbed(trackToStart ? 'Now Playing' : 'Added to Queue', `**${truncate(track.title, 70)}** by *${truncate(track.author, 40)}*`)],
      components: [],
    });
    return;
  }

  // --- Suggested Songs Select Menu ---
  if (customId === SUGGESTED_SELECT_ID) {
    const selectedId = interaction.values?.[0];
    if (!selectedId || selectedId === 'none') {
      await interaction.reply({ embeds: [infoEmbed('Unavailable', 'No suggestion selected.')], ephemeral: true });
      return;
    }
    if (!permCtx.userVoiceChannelId) throw RippleError.validation('Join a voice channel first.');
    await interaction.deferReply({ ephemeral: true });
    const snap = core.players.getSnapshot(gid);
    const list = snap.current ? core.panelCoord.getSuggestions(snap.current.identifier) : [];
    const chosen = list.find((t) => t.identifier === selectedId);
    const query = chosen?.uri || chosen?.title || selectedId;
    const res = await core.resolveTracks(query, interaction.user.id, interaction.user.username);
    if (!res.tracks.length) throw RippleError.notFound('Could not resolve that suggestion.');
    const enq = await core.players.send(gid, {
      type: 'enqueue',
      tracks: [res.tracks[0]],
      voiceChannelId: permCtx.userVoiceChannelId,
      textChannelId: interaction.channelId,
    });
    if (enq.startedTrack) {
      core.voiceSender?.(gid, permCtx.userVoiceChannelId);
      await core.ensureVoiceReady?.(gid, permCtx.userVoiceChannelId, 5000);
      await core.syncPlayerToLavalink(gid, enq.snapshot, { playTrack: enq.startedTrack });
    }
    await core.persistAndPublishSnapshot(gid, enq.snapshot, 'QUEUE_UPDATE');
    await core.panelHooks?.reposition?.(gid, interaction.channelId);
    await interaction.editReply({ embeds: [infoEmbed('Queued Suggestion', `Added **${truncate(res.tracks[0].title, 60)}**.`)] });
    return;
  }

  // --- Filter Select Menu ---
  if (customId === FILTER_SELECT_ID) {
    const preset = interaction.values?.[0];
    if (!preset) return;
    await interaction.deferReply({ ephemeral: true });
    const snap = await core.executePlaybackAction(gid, { type: 'toggle_filter', preset }, interaction.user.id);
    const active = snap.filters.presets.length ? snap.filters.presets.join(', ') : 'None';
    await interaction.editReply({ embeds: [infoEmbed('Filters Updated', `Active filters: **${active}**`)] });
    return;
  }

  // --- Voice Effects Select Menu ---
  if (customId === VOICE_EFFECTS_SELECT_ID) {
    const choice = interaction.values?.[0];
    const snap = core.players.getSnapshot(gid);
    if (choice === 'custom') {
      await interaction.showModal(buildVoiceEffectsModal(snap.filters.voice_effects));
      return;
    }
    const map = {
      pitch_up: { pitch: 1.15, speed: 1.0, rate: 1.0 },
      pitch_down: { pitch: 0.85, speed: 1.0, rate: 1.0 },
      speed_up: { pitch: 1.0, speed: 1.2, rate: 1.0 },
      reset: { pitch: 1.0, speed: 1.0, rate: 1.0 },
    };
    const ve = map[choice] || map.reset;
    const r = await core.players.send(gid, { type: 'setVoiceEffects', ...ve });
    await core.syncPlayerToLavalink(gid, r.snapshot);
    await core.persistAndPublishSnapshot(gid, r.snapshot, 'FILTER_UPDATE');
    await core.panelHooks?.editActive?.(gid, true);
    await interaction.reply({ embeds: [infoEmbed('Voice Effects Updated', `Pitch \`${ve.pitch}\` • Speed \`${ve.speed}\` • Rate \`${ve.rate}\``)], ephemeral: true });
    return;
  }

  // --- Settings Select Menu ---
  if (customId === SETTINGS_SELECT_ID) {
    if (!permCtx.canManageGuild && !permCtx.isDeveloper) {
      throw RippleError.forbidden('You need Manage Server permission.');
    }
    const choice = interaction.values?.[0];
    const cfg = await core.getGuildConfig(gid);
    if (choice === 'default_volume') {
      await interaction.showModal(buildDefaultVolumeModal(cfg.default_volume));
      return;
    }
    if (choice === 'dashboard_channel') {
      await interaction.reply({ embeds: [infoEmbed('Dashboard Channel', 'Use `/panel move <#channel>` to change the dashboard channel.')], ephemeral: true });
      return;
    }
    if (choice === 'cycle_loop') {
      const snap = await core.executePlaybackAction(gid, { type: 'set_loop', mode: 'cycle' }, interaction.user.id);
      await interaction.reply({ embeds: [infoEmbed('Loop Updated', `Loop mode is now **${snap.loop_mode}**.`)], ephemeral: true });
      return;
    }
    if (choice === 'toggle_auto_reposition') {
      const row = core.db ? await core.db.getControlPanel(gid).catch(() => null) : null;
      const next = row ? !row.auto_reposition : false;
      if (core.db) await core.db.setControlPanelAutoReposition(gid, next);
      await interaction.reply({ embeds: [infoEmbed('Auto-Reposition', `Dashboard auto-repositioning is now **${next ? 'enabled' : 'disabled'}**.`)], ephemeral: true });
      return;
    }
    if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
    let patch = {};
    if (choice === 'toggle_autoplay') patch = { autoplay_enabled: !cfg.autoplay_enabled };
    else if (choice === 'toggle_dj_mode') patch = { dj_mode: !cfg.dj_mode };
    else if (choice === 'toggle_vote_skip') patch = { vote_skip_enabled: !cfg.vote_skip_enabled };
    else if (choice === 'toggle_247') patch = { stay_247: !cfg.stay_247 };
    const updated = await core.db.updateGuildSettings(gid, patch);
    await core.updateGuildConfigCache(gid, updated);
    await core.panelHooks?.editActive?.(gid, true);
    await interaction.reply({ embeds: [infoEmbed('Setting Updated', 'Server playback configuration saved.')], ephemeral: true });
  }
}

export async function handleModalSubmit(core, interaction) {
  const gid = interaction.guildId;
  if (interaction.customId === VOICE_EFFECTS_MODAL_ID) {
    const pitch = Number(interaction.fields.getTextInputValue('pitch'));
    const speed = Number(interaction.fields.getTextInputValue('speed'));
    const rate = Number(interaction.fields.getTextInputValue('rate'));
    if ([pitch, speed, rate].some((n) => !Number.isFinite(n) || n < 0.5 || n > 2.0)) {
      throw RippleError.validation('Values must be numbers between 0.5 and 2.0.');
    }
    const r = await core.players.send(gid, { type: 'setVoiceEffects', pitch, speed, rate });
    await core.syncPlayerToLavalink(gid, r.snapshot);
    await core.persistAndPublishSnapshot(gid, r.snapshot, 'FILTER_UPDATE');
    await core.panelHooks?.editActive?.(gid, true);
    await interaction.reply({ embeds: [infoEmbed('Voice Effects Applied', `Pitch \`${pitch}\` • Speed \`${speed}\` • Rate \`${rate}\``)], ephemeral: true });
    return;
  }
  if (interaction.customId === SETTINGS_VOLUME_MODAL_ID) {
    const vol = Number(interaction.fields.getTextInputValue('volume'));
    if (!Number.isFinite(vol) || vol < 0 || vol > 150) {
      throw RippleError.validation('Default volume must be between 0 and 150.');
    }
    if (!core.db) throw RippleError.serviceUnavailable('Database unavailable.');
    const updated = await core.db.updateGuildSettings(gid, { default_volume: Math.round(vol) });
    await core.updateGuildConfigCache(gid, updated);
    await interaction.reply({ embeds: [infoEmbed('Default Volume Saved', `New sessions will start at **${updated.default_volume}%**.`)], ephemeral: true });
  }
}

export { replyError };
