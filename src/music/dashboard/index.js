/**
 * Signature Ripple Music Control Panel builder, submenus, modals,
 * locked-feature embed, and per-guild serialized panel coordinator.
 */

import {
  ActionRowBuilder,
  ButtonBuilder,
  ButtonStyle,
  EmbedBuilder,
  ModalBuilder,
  StringSelectMenuBuilder,
  StringSelectMenuOptionBuilder,
  TextInputBuilder,
  TextInputStyle,
} from 'discord.js';
import { BoundedCache } from '../../cache/index.js';
import { BRAND_COLORS } from '../../monitoring/embeds.js';
import {
  availableFeatures,
  EntitlementTier,
  PREMIUM_EXPLORE_BTN_ID,
  PREMIUM_VIEW_FEATURES_BTN_ID,
} from '../../premium/registry.js';
import {
  formatDurationMs,
  renderProgressBar,
  truncate,
} from '../../utils/format.js';
import { FILTER_PRESETS } from '../filters/index.js';
import { LoopMode, loopModeLabel } from '../player/index.js';
import { sourceDisplayName } from '../sources/nodes.js';

export const PANEL_VERSION = 'v1';
export const SUGGESTED_SELECT_ID = 'ripple:v1:suggested:select';
export const SUGGESTED_PLACEHOLDER = 'Select a suggested song';
export const FILTER_SELECT_ID = 'ripple:v1:filters:select';
export const VOICE_EFFECTS_SELECT_ID = 'ripple:v1:voice:select';
export const VOICE_EFFECTS_MODAL_ID = 'ripple:v1:voice:modal';
export const SETTINGS_SELECT_ID = 'ripple:v1:settings:select';
export const SETTINGS_VOLUME_MODAL_ID = 'ripple:v1:settings:volume_modal';
export const PROGRESS_DEBOUNCE_MS = 6000;
export const REPOSITION_COALESCE_MS = 1200;

/** Exact 3×5 button grid = 15 stable, unique, versioned custom IDs. */
export const PANEL_BUTTON_ROWS = Object.freeze([
  Object.freeze([
    Object.freeze({ key: 'play_resume', customId: 'ripple:v1:ctrl:play_resume', label: 'Resume', emoji: '▶️' }),
    Object.freeze({ key: 'previous', customId: 'ripple:v1:ctrl:previous', label: 'Previous', emoji: '⏮️' }),
    Object.freeze({ key: 'pause', customId: 'ripple:v1:ctrl:pause', label: 'Pause', emoji: '⏸️' }),
    Object.freeze({ key: 'skip', customId: 'ripple:v1:ctrl:skip', label: 'Skip', emoji: '⏭️' }),
    Object.freeze({ key: 'loop', customId: 'ripple:v1:ctrl:loop', label: 'Loop', emoji: '🔁' }),
  ]),
  Object.freeze([
    Object.freeze({ key: 'vol_down', customId: 'ripple:v1:ctrl:vol_down', label: 'Vol −', emoji: '🔉' }),
    Object.freeze({ key: 'seek_back_15', customId: 'ripple:v1:ctrl:seek_back_15', label: '−15s', emoji: '⏪' }),
    Object.freeze({ key: 'favorite', customId: 'ripple:v1:ctrl:favorite', label: 'Favorite', emoji: '💙' }),
    Object.freeze({ key: 'seek_fwd_15', customId: 'ripple:v1:ctrl:seek_fwd_15', label: '+15s', emoji: '⏩' }),
    Object.freeze({ key: 'vol_up', customId: 'ripple:v1:ctrl:vol_up', label: 'Vol +', emoji: '🔊' }),
  ]),
  Object.freeze([
    Object.freeze({ key: 'voice_effects', customId: 'ripple:v1:ctrl:voice_effects', label: 'Effects', emoji: '🎙️' }),
    Object.freeze({ key: 'shuffle', customId: 'ripple:v1:ctrl:shuffle', label: 'Shuffle', emoji: '🔀' }),
    Object.freeze({ key: 'stop', customId: 'ripple:v1:ctrl:stop', label: 'Stop', emoji: '⏹️' }),
    Object.freeze({ key: 'filters', customId: 'ripple:v1:ctrl:filters', label: 'Filters', emoji: '🎛️' }),
    Object.freeze({ key: 'settings', customId: 'ripple:v1:ctrl:settings', label: 'Settings', emoji: '⚙️' }),
  ]),
]);

export const PANEL_BUTTONS = Object.freeze(PANEL_BUTTON_ROWS.flat());
const BUTTON_BY_ID = new Map(PANEL_BUTTONS.map((b) => [b.customId, b]));

export function resolvePanelButton(customId) {
  return BUTTON_BY_ID.get(String(customId)) ?? null;
}

export function resolvePanelChannel({ configuredMusicChannelId, activeVoiceChannelId, commandChannelId }) {
  return configuredMusicChannelId || activeVoiceChannelId || commandChannelId || null;
}

export function buildNowPlayingEmbed(snapshot, botAvatarUrl = null) {
  if (snapshot?.current) {
    const track = snapshot.current;
    const titleDisplay =
      track.uri && (track.uri.startsWith('https://') || track.uri.startsWith('http://'))
        ? `[${truncate(track.title, 60)}](${track.uri})`
        : `**${truncate(track.title, 60)}**`;
    const durationStr = track.is_stream ? 'LIVE' : formatDurationMs(track.length_ms);
    const posStr = track.is_stream
      ? 'LIVE'
      : `${formatDurationMs(Math.min(snapshot.position_ms || 0, track.length_ms))} / ${formatDurationMs(track.length_ms)}`;
    const progress = renderProgressBar(snapshot.position_ms || 0, track.length_ms, track.is_stream);
    const status = snapshot.paused ? 'Paused' : 'Playing';

    const nowPlaying = [
      `**Track:** ${titleDisplay}`,
      `**Artist:** ${truncate(track.author, 56)}`,
      `**Source:** ${sourceDisplayName(track.source)}`,
      `**Duration:** \`${durationStr}\``,
      `**Requested by:** ${truncate(track.requester_name, 32)}`,
    ].join('\n');

    const playback = [
      progress,
      `**Position:** \`${posStr}\` • **Status:** \`${status}\` • **Volume:** \`${snapshot.volume}%\``,
      `**Loop:** \`${loopModeLabel(snapshot.loop_mode)}\` • **Autoplay:** \`${snapshot.autoplay ? 'On' : 'Off'}\``,
    ].join('\n');

    const queue = Array.isArray(snapshot.queue) ? snapshot.queue : [];
    const remainingMs = queue.filter((t) => !t.is_stream).reduce((acc, t) => acc + (t.length_ms || 0), 0);
    const hasLive = queue.some((t) => t.is_stream);
    const remainingText =
      queue.length === 0
        ? '00:00'
        : hasLive && remainingMs === 0
          ? 'LIVE'
          : hasLive
            ? `${formatDurationMs(remainingMs)} + LIVE`
            : formatDurationMs(remainingMs);

    const nextTracks =
      queue.length === 0
        ? '—'
        : queue
            .slice(0, 3)
            .map((t, i) => `\`${i + 1}.\` ${truncate(t.title, 40)} — *${truncate(t.author, 22)}*`)
            .join('\n');

    const embed = new EmbedBuilder()
      .setTitle('RIPPLE • MUSIC PLAYER')
      .setColor(snapshot.paused ? BRAND_COLORS.WARNING : BRAND_COLORS.ELECTRIC_BLUE)
      .addFields(
        { name: 'NOW PLAYING', value: nowPlaying, inline: false },
        { name: 'PLAYBACK', value: playback, inline: false },
        {
          name: 'UP NEXT',
          value: `**Queue size:** \`${queue.length}\` • **Remaining:** \`${remainingText}\`\n**Next tracks:**\n${nextTracks}`,
          inline: false,
        },
      )
      .setFooter({ text: `Ripple Music • Rev #${snapshot.revision || 0}` });

    const thumb = track.artwork_url || botAvatarUrl;
    if (thumb) embed.setThumbnail(thumb);
    return embed;
  }

  const status = snapshot?.connected ? 'Idle' : 'Disconnected';
  const embed = new EmbedBuilder()
    .setTitle('RIPPLE • MUSIC PLAYER')
    .setColor(BRAND_COLORS.DEEP_NAVY)
    .addFields(
      {
        name: 'NOW PLAYING',
        value: '**Track:** —\n**Artist:** —\n**Source:** —\n**Duration:** —\n**Requested by:** —',
        inline: false,
      },
      {
        name: 'PLAYBACK',
        value: `**Position:** —\n**Status:** \`${status}\` • **Volume:** \`${snapshot?.volume ?? 80}%\`\n**Loop:** \`${loopModeLabel(snapshot?.loop_mode)}\` • **Autoplay:** \`${snapshot?.autoplay ? 'On' : 'Off'}\``,
        inline: false,
      },
      {
        name: 'UP NEXT',
        value: '**Queue size:** `0`\n**Next track:** —',
        inline: false,
      },
    )
    .setFooter({ text: `Ripple Music • ${status} • Rev #${snapshot?.revision || 0}` });

  if (botAvatarUrl) embed.setThumbnail(botAvatarUrl);
  return embed;
}

export function buildPanelComponents(snapshot, suggestions = [], disableAll = false) {
  const hasTrack = Boolean(snapshot?.current);
  const queue = Array.isArray(snapshot?.queue) ? snapshot.queue : [];
  const hasQueue = queue.length > 0;
  const hasHistory = (snapshot?.history_size || 0) > 0;
  const canSeek = Boolean(snapshot?.current && !snapshot.current.is_stream && snapshot.current.is_seekable);

  const select = new StringSelectMenuBuilder()
    .setCustomId(SUGGESTED_SELECT_ID)
    .setPlaceholder(SUGGESTED_PLACEHOLDER)
    .setDisabled(disableAll || suggestions.length === 0);

  if (suggestions.length === 0) {
    select.addOptions(
      new StringSelectMenuOptionBuilder()
        .setLabel('No suggestions available yet')
        .setValue('none')
        .setDescription('Play a track to unlock related recommendations'),
    );
  } else {
    for (const t of suggestions.slice(0, 10)) {
      select.addOptions(
        new StringSelectMenuOptionBuilder()
          .setLabel(truncate(t.title, 90))
          .setValue(truncate(t.identifier || t.title, 100))
          .setDescription(
            `${truncate(t.author, 50)} • ${t.is_stream ? 'LIVE' : formatDurationMs(t.length_ms)}`,
          ),
      );
    }
  }

  const rows = [new ActionRowBuilder().addComponents(select)];

  for (const rowDef of PANEL_BUTTON_ROWS) {
    const row = new ActionRowBuilder();
    for (const btn of rowDef) {
      let disabled = disableAll;
      if (!disabled) {
        switch (btn.key) {
          case 'play_resume': disabled = !hasTrack && !hasQueue; break;
          case 'previous': disabled = !hasHistory; break;
          case 'pause': disabled = !hasTrack || Boolean(snapshot?.paused); break;
          case 'skip': disabled = !hasTrack && !hasQueue; break;
          case 'loop': disabled = false; break;
          case 'vol_down': disabled = (snapshot?.volume ?? 80) <= 0; break;
          case 'seek_back_15':
          case 'seek_fwd_15': disabled = !canSeek; break;
          case 'favorite': disabled = !hasTrack; break;
          case 'vol_up': disabled = (snapshot?.volume ?? 80) >= 150; break;
          case 'voice_effects': disabled = !hasTrack; break;
          case 'shuffle': disabled = queue.length < 2; break;
          case 'stop': disabled = !hasTrack && !hasQueue && !snapshot?.connected; break;
          case 'filters': disabled = !hasTrack; break;
          case 'settings': disabled = false; break;
          default: break;
        }
      }

      let style = ButtonStyle.Secondary;
      if (btn.key === 'play_resume') style = ButtonStyle.Primary;
      else if (btn.key === 'stop') style = ButtonStyle.Danger;
      else if (btn.key === 'loop' && snapshot?.loop_mode && snapshot.loop_mode !== LoopMode.OFF) {
        style = ButtonStyle.Primary;
      } else if (btn.key === 'pause' && snapshot?.paused) {
        style = ButtonStyle.Primary;
      }

      let label = btn.label;
      if (btn.key === 'loop') {
        if (snapshot?.loop_mode === LoopMode.TRACK) label = 'Loop: 1';
        else if (snapshot?.loop_mode === LoopMode.QUEUE) label = 'Loop: Q';
      }

      row.addComponents(
        new ButtonBuilder()
          .setCustomId(btn.customId)
          .setLabel(label)
          .setEmoji(btn.emoji)
          .setStyle(style)
          .setDisabled(disabled),
      );
    }
    rows.push(row);
  }

  return rows;
}

export function buildFiltersMenu(snapshot) {
  const activePresets = snapshot?.filters?.presets || [];
  const select = new StringSelectMenuBuilder()
    .setCustomId(FILTER_SELECT_ID)
    .setPlaceholder('Toggle an audio filter preset');

  for (const preset of FILTER_PRESETS) {
    const isActive = activePresets.includes(preset.id);
    select.addOptions(
      new StringSelectMenuOptionBuilder()
        .setLabel(isActive ? `${preset.label} (Active)` : preset.label)
        .setValue(preset.id)
        .setDefault(isActive),
    );
  }
  return new ActionRowBuilder().addComponents(select);
}

export function buildVoiceEffectsMenu() {
  const select = new StringSelectMenuBuilder()
    .setCustomId(VOICE_EFFECTS_SELECT_ID)
    .setPlaceholder('Choose a voice effect')
    .addOptions(
      new StringSelectMenuOptionBuilder()
        .setLabel('Adjust Pitch / Speed / Rate')
        .setValue('custom')
        .setDescription('Open modal to fine-tune voice DSP multipliers (0.5 – 2.0)'),
      new StringSelectMenuOptionBuilder().setLabel('Pitch Up (+15%)').setValue('pitch_up'),
      new StringSelectMenuOptionBuilder().setLabel('Pitch Down (-15%)').setValue('pitch_down'),
      new StringSelectMenuOptionBuilder().setLabel('Speed Up (+20%)').setValue('speed_up'),
      new StringSelectMenuOptionBuilder().setLabel('Reset Voice Effects').setValue('reset'),
    );
  return new ActionRowBuilder().addComponents(select);
}

export function buildVoiceEffectsModal(current = { pitch: 1, speed: 1, rate: 1 }) {
  return new ModalBuilder()
    .setCustomId(VOICE_EFFECTS_MODAL_ID)
    .setTitle('Voice Effects (DSP)')
    .addComponents(
      new ActionRowBuilder().addComponents(
        new TextInputBuilder()
          .setCustomId('pitch')
          .setLabel('Pitch (0.5 – 2.0)')
          .setStyle(TextInputStyle.Short)
          .setValue(Number(current.pitch ?? 1).toFixed(2))
          .setMaxLength(5)
          .setRequired(true),
      ),
      new ActionRowBuilder().addComponents(
        new TextInputBuilder()
          .setCustomId('speed')
          .setLabel('Speed (0.5 – 2.0)')
          .setStyle(TextInputStyle.Short)
          .setValue(Number(current.speed ?? 1).toFixed(2))
          .setMaxLength(5)
          .setRequired(true),
      ),
      new ActionRowBuilder().addComponents(
        new TextInputBuilder()
          .setCustomId('rate')
          .setLabel('Rate (0.5 – 2.0)')
          .setStyle(TextInputStyle.Short)
          .setValue(Number(current.rate ?? 1).toFixed(2))
          .setMaxLength(5)
          .setRequired(true),
      ),
    );
}

export function buildSettingsMenu(cfg, loopMode = LoopMode.OFF, autoReposition = true) {
  const select = new StringSelectMenuBuilder()
    .setCustomId(SETTINGS_SELECT_ID)
    .setPlaceholder('Configure server playback settings')
    .addOptions(
      new StringSelectMenuOptionBuilder()
        .setLabel(`Default Volume (${cfg.default_volume}%)`)
        .setValue('default_volume')
        .setDescription('Set default volume for new player sessions'),
      new StringSelectMenuOptionBuilder()
        .setLabel(`Autoplay: ${cfg.autoplay_enabled ? 'On' : 'Off'}`)
        .setValue('toggle_autoplay'),
      new StringSelectMenuOptionBuilder()
        .setLabel(`Loop Mode: ${loopModeLabel(loopMode)}`)
        .setValue('cycle_loop')
        .setDescription('Cycle Off → Track → Queue'),
      new StringSelectMenuOptionBuilder()
        .setLabel(`DJ Mode: ${cfg.dj_mode ? 'On' : 'Off'}`)
        .setValue('toggle_dj_mode'),
      new StringSelectMenuOptionBuilder()
        .setLabel(`Vote Skip: ${cfg.vote_skip_enabled ? 'On' : 'Off'}`)
        .setValue('toggle_vote_skip'),
      new StringSelectMenuOptionBuilder()
        .setLabel(`24/7 Mode: ${cfg.stay_247 ? 'On' : 'Off'}`)
        .setValue('toggle_247'),
      new StringSelectMenuOptionBuilder()
        .setLabel('Dashboard Channel')
        .setValue('dashboard_channel')
        .setDescription('Use /panel move <channel> to change the active panel channel'),
      new StringSelectMenuOptionBuilder()
        .setLabel(`Auto-Reposition: ${autoReposition ? 'On' : 'Off'}`)
        .setValue('toggle_auto_reposition')
        .setDescription('Move dashboard to bottom when tracks are added'),
    );
  return new ActionRowBuilder().addComponents(select);
}

export function buildDefaultVolumeModal(current = 80) {
  return new ModalBuilder()
    .setCustomId(SETTINGS_VOLUME_MODAL_ID)
    .setTitle('Default Server Volume')
    .addComponents(
      new ActionRowBuilder().addComponents(
        new TextInputBuilder()
          .setCustomId('volume')
          .setLabel('Default Volume (0 – 150)')
          .setStyle(TextInputStyle.Short)
          .setValue(String(current))
          .setMaxLength(3)
          .setRequired(true),
      ),
    );
}

export function buildLockedFeatureEmbed(featureName, requiredPlan, currentPlan) {
  return new EmbedBuilder()
    .setTitle('🔒 Premium Feature')
    .setDescription('This feature is available with Premium.')
    .setColor(BRAND_COLORS.ELECTRIC_BLUE)
    .addFields(
      { name: 'Feature', value: String(featureName), inline: false },
      { name: 'Required Plan', value: String(requiredPlan), inline: true },
      { name: 'Current Plan', value: String(currentPlan), inline: true },
    )
    .setFooter({ text: 'Ripple • Entitlements' });
}

export function buildLockedFeatureButtons(upgradeUrl = null, supportUrl = null) {
  const explore =
    upgradeUrl && /^https?:\/\//i.test(upgradeUrl)
      ? new ButtonBuilder().setLabel('Explore Premium').setStyle(ButtonStyle.Link).setURL(upgradeUrl)
      : new ButtonBuilder()
          .setCustomId(PREMIUM_EXPLORE_BTN_ID)
          .setLabel('Explore Premium')
          .setStyle(ButtonStyle.Primary);

  const view =
    supportUrl && /^https?:\/\//i.test(supportUrl)
      ? new ButtonBuilder().setLabel('View Features').setStyle(ButtonStyle.Link).setURL(supportUrl)
      : new ButtonBuilder()
          .setCustomId(PREMIUM_VIEW_FEATURES_BTN_ID)
          .setLabel('View Features')
          .setStyle(ButtonStyle.Secondary);

  return [new ActionRowBuilder().addComponents(explore, view)];
}

export function buildAvailableFeaturesEmbed() {
  const avail = availableFeatures();
  const freeList = avail
    .filter((f) => f.required_tier === EntitlementTier.FREE)
    .map((f) => `• **${f.display_name}** — ${f.description}`)
    .join('\n');
  const premList = avail
    .filter((f) => f.required_tier === EntitlementTier.PREMIUM)
    .map((f) => `• **${f.display_name}** — ${f.description}`)
    .join('\n');

  return new EmbedBuilder()
    .setTitle('Ripple Available Features')
    .setDescription('Only features currently implemented on this instance are listed below.')
    .setColor(BRAND_COLORS.CYAN_ACCENT)
    .addFields(
      { name: 'Free Plan', value: freeList || 'None', inline: false },
      { name: 'Premium Plan', value: premList || 'None currently enabled', inline: false },
    );
}

/**
 * Serializes panel writes/repositions per guild, tracks authoritative message IDs,
 * coalesces rapid queue additions, and bounds suggestion cache.
 */
export class PanelCoordinator {
  constructor() {
    this.locks = new Map(); // guildId -> Promise tail
    this.activeMessageIds = new Map(); // guildId -> { channelId, messageId, revision }
    this.lastEditAt = new Map(); // guildId -> ms
    this.lastEditRev = new Map(); // guildId -> rev
    this.lastRepositionAt = new Map(); // guildId -> ms
    this.suggestions = new BoundedCache(2000, 600_000);
    this.progressWorkers = new Set(); // guildId
  }

  async runExclusive(guildId, fn) {
    const gid = String(guildId);
    const prev = this.locks.get(gid) || Promise.resolve();
    const next = prev.then(fn, fn);
    this.locks.set(gid, next.catch(() => {}));
    return next;
  }

  setActivePanel(guildId, { channelId, messageId, revision = 1 }) {
    this.activeMessageIds.set(String(guildId), {
      channelId: String(channelId),
      messageId: String(messageId),
      revision: Number(revision),
    });
  }

  getActivePanel(guildId) {
    return this.activeMessageIds.get(String(guildId)) ?? null;
  }

  clearActivePanel(guildId) {
    const gid = String(guildId);
    this.activeMessageIds.delete(gid);
    this.lastEditAt.delete(gid);
    this.lastEditRev.delete(gid);
  }

  isAuthoritativeMessage(guildId, messageId) {
    const active = this.activeMessageIds.get(String(guildId));
    return Boolean(active && active.messageId === String(messageId));
  }

  shouldEdit(guildId, revision, forceSignificant = false) {
    const gid = String(guildId);
    const now = Date.now();
    if (forceSignificant) {
      this.lastEditAt.set(gid, now);
      this.lastEditRev.set(gid, revision);
      return true;
    }
    const prevRev = this.lastEditRev.get(gid);
    if (prevRev !== undefined && revision > prevRev) {
      this.lastEditAt.set(gid, now);
      this.lastEditRev.set(gid, revision);
      return true;
    }
    const last = this.lastEditAt.get(gid) || 0;
    if (now - last < PROGRESS_DEBOUNCE_MS) return false;
    this.lastEditAt.set(gid, now);
    this.lastEditRev.set(gid, revision);
    return true;
  }

  shouldCoalesceReposition(guildId) {
    const gid = String(guildId);
    const now = Date.now();
    const last = this.lastRepositionAt.get(gid) || 0;
    if (now - last < REPOSITION_COALESCE_MS) return true;
    this.lastRepositionAt.set(gid, now);
    return false;
  }

  setSuggestions(key, tracks) {
    const dedup = [];
    const seen = new Set();
    for (const t of tracks || []) {
      const k = t.identifier || t.title;
      if (!seen.has(k)) {
        seen.add(k);
        dedup.push(t);
      }
      if (dedup.length >= 10) break;
    }
    this.suggestions.set(String(key), dedup);
  }

  getSuggestions(key) {
    return this.suggestions.get(String(key)) || [];
  }

  tryClaimProgressWorker(guildId) {
    const gid = String(guildId);
    if (this.progressWorkers.has(gid)) return false;
    this.progressWorkers.add(gid);
    return true;
  }

  releaseProgressWorker(guildId) {
    this.progressWorkers.delete(String(guildId));
  }
}
