/**
 * Music (28 commands) & Playlist (1 command w/ 7 subcommands) shared domain handlers.
 */

import { ActionRowBuilder, EmbedBuilder, StringSelectMenuBuilder, StringSelectMenuOptionBuilder } from 'discord.js';
import { BRAND_COLORS } from '../../monitoring/embeds.js';
import { parseFilterPreset } from '../../music/filters/index.js';
import { LoopMode, loopModeLabel } from '../../music/player/index.js';
import { sourceDisplayName } from '../../music/sources/nodes.js';
import { RippleError } from '../../utils/errors.js';
import { formatDurationMs, parseDurationMs, renderProgressBar, truncate } from '../../utils/format.js';

function okEmbed(title, description) {
  return new EmbedBuilder().setTitle(title).setDescription(description).setColor(BRAND_COLORS.ELECTRIC_BLUE);
}

function parseBoolArg(raw) {
  if (!raw) return null;
  const l = String(raw).trim().toLowerCase();
  if (['on', 'true', 'enable', 'enabled', 'yes', '1'].includes(l)) return true;
  if (['off', 'false', 'disable', 'disabled', 'no', '0'].includes(l)) return false;
  return null;
}

export async function handleMusicCommand(core, name, ctx, args) {
  const gid = ctx.guildId;
  const cfg = ctx.guildCfg || (await core.getGuildConfig(gid));
  const defVol = cfg?.default_volume ?? 80;
  const lease = await core.cache.tryAcquireGuildLease(gid);
  const token = lease ?? 1;

  switch (name) {
    case 'play': {
      const query = args.join(' ').trim();
      if (!query) throw RippleError.validation('Usage: `play <song title or url>`');
      const tStart = Date.now();

      // Only send OP 4 voice join if we don't already have an active forwarded voice session
      // in the user's VC (avoids stuttering playback when queueing, while recovering cleanly
      // after a finished queue or dropped voice session).
      const curSnap = core.players.getSnapshot(gid);
      const hasLiveSession = core.hasVoiceSession
        ? core.hasVoiceSession(gid, ctx.userVoiceChannelId)
        : Boolean(
            curSnap.connected &&
              curSnap.voice_channel_id &&
              String(curSnap.voice_channel_id) === String(ctx.userVoiceChannelId),
          );
      const voiceHandshake = hasLiveSession
        ? Promise.resolve(true)
        : (() => {
            core.voiceSender?.(gid, ctx.userVoiceChannelId);
            return core.ensureVoiceReady?.(gid, ctx.userVoiceChannelId, 5000) ?? Promise.resolve(true);
          })();

      const res = await core.resolveTracks(query, ctx.userId, ctx.username);
      const resolveMs = Date.now() - tStart;
      if (!res.tracks.length) {
        return { embed: okEmbed('No Results', `No playable tracks found for \`${truncate(query, 80)}\`.`) };
      }
      const tracksToAdd = res.loadType === 'search' ? [res.tracks[0]] : res.tracks;
      const enq = await core.players.send(
        gid,
        {
          type: 'enqueue',
          tracks: tracksToAdd,
          voiceChannelId: ctx.userVoiceChannelId,
          textChannelId: ctx.channelId,
          rejectDuplicates: res.loadType !== 'playlist',
        },
        defVol,
        token,
      );
      if (enq.added === 0) {
        return { embed: okEmbed('Already Queued', 'That track is already playing or in the queue.') };
      }
      const trackToStart = enq.startedTrack || (!enq.snapshot.playing && enq.snapshot.current ? enq.snapshot.current : null);
      let startMs = 0;
      if (trackToStart) {
        const s0 = Date.now();
        const voiceReady = await voiceHandshake;
        if (voiceReady === false) {
          core.logger?.warn({ guildId: gid, channelId: ctx.userVoiceChannelId }, 'Starting track without confirmed voice handshake');
        }
        const synced = await core.syncPlayerToLavalink(gid, enq.snapshot, { playTrack: trackToStart });
        startMs = Date.now() - s0;
        if (!synced) {
          return {
            embed: okEmbed(
              'Playback Failed to Start',
              `Resolved **${truncate(trackToStart.title, 70)}**, but the audio node did not accept playback. Check Lavalink logs / voice connection.`,
            ),
          };
        }
        if (core.db) core.db.recordHistory(ctx.userId, gid, trackToStart).catch(() => {});
        core.panelHooks?.warmSuggestions?.(gid, trackToStart);
      }

      core.logger?.info(
        { guildId: gid, query: truncate(query, 40), source: tracksToAdd[0]?.source, resolveMs, startMs, started: Boolean(trackToStart) },
        'Play timing',
      );

      // Persist, broadcast, and reposition dashboard asynchronously so the command reply is instant
      core.persistAndPublishSnapshot(gid, enq.snapshot, 'QUEUE_UPDATE').catch(() => {});
      core.panelHooks?.reposition?.(gid, ctx.channelId)?.catch?.(() => {});

      if (res.playlistName) {
        return {
          embed: okEmbed(
            'Playlist Queued',
            `Added **${enq.added}** tracks from **${truncate(res.playlistName, 60)}** to the queue.`,
          ),
        };
      }
      const t = tracksToAdd[0];
      return {
        embed: okEmbed(
          enq.startedTrack ? 'Now Playing' : 'Added to Queue',
          `**${truncate(t.title, 70)}** by *${truncate(t.author, 40)}*\nDuration: \`${t.is_stream ? 'LIVE' : formatDurationMs(t.length_ms)}\` • Source: ${sourceDisplayName(t.source)}`,
        ),
      };
    }

    case 'pause': {
      const snap = await core.executePlaybackAction(gid, { type: 'pause' }, ctx.userId);
      return { embed: okEmbed('Paused', `Paused **${truncate(snap.current?.title || 'playback', 60)}**.`) };
    }

    case 'resume': {
      const snap = await core.executePlaybackAction(gid, { type: 'resume' }, ctx.userId);
      return { embed: okEmbed('Resumed', `Resumed **${truncate(snap.current?.title || 'playback', 60)}**.`) };
    }

    case 'skip': {
      const snap = await core.executePlaybackAction(gid, { type: 'skip' }, ctx.userId);
      return {
        embed: okEmbed(
          'Skipped',
          snap.current
            ? `Now playing **${truncate(snap.current.title, 60)}**.`
            : 'Queue is now empty.',
        ),
      };
    }

    case 'previous': {
      const snap = await core.executePlaybackAction(gid, { type: 'previous' }, ctx.userId);
      return { embed: okEmbed('Previous Track', `Playing **${truncate(snap.current?.title || 'track', 60)}**.`) };
    }

    case 'stop': {
      await core.executePlaybackAction(gid, { type: 'stop' }, ctx.userId);
      return { embed: okEmbed('Stopped', 'Playback stopped and the queue has been cleared.') };
    }

    case 'queue': {
      const snap = core.players.getSnapshot(gid);
      const page = Math.max(1, parseInt(args[0] || '1', 10) || 1);
      const perPage = 10;
      const totalPages = Math.max(1, Math.ceil(snap.queue.length / perPage));
      const safePage = Math.min(page, totalPages);
      const start = (safePage - 1) * perPage;
      const slice = snap.queue.slice(start, start + perPage);

      const header = snap.current
        ? `**Now Playing:** ${truncate(snap.current.title, 60)} (\`${snap.current.is_stream ? 'LIVE' : formatDurationMs(snap.current.length_ms)}\`)`
        : '*Nothing is currently playing.*';
      const list = slice.length
        ? slice
            .map(
              (t, i) =>
                `\`${start + i + 1}.\` ${truncate(t.title, 48)} — *${truncate(t.author, 24)}* (\`${t.is_stream ? 'LIVE' : formatDurationMs(t.length_ms)}\`)`,
            )
            .join('\n')
        : '*No upcoming tracks in the queue.*';
      return {
        embed: okEmbed('Playback Queue', `${header}\n\n${list}`).setFooter({
          text: `Page ${safePage}/${totalPages} • ${snap.queue.length} queued • Loop: ${loopModeLabel(snap.loop_mode)}`,
        }),
      };
    }

    case 'nowplaying': {
      const snap = core.players.getSnapshot(gid);
      if (!snap.current) throw RippleError.conflict('Nothing is currently playing.');
      const t = snap.current;
      const bar = renderProgressBar(snap.position_ms, t.length_ms, t.is_stream);
      const pos = t.is_stream
        ? 'LIVE'
        : `${formatDurationMs(Math.min(snap.position_ms, t.length_ms))} / ${formatDurationMs(t.length_ms)}`;
      const embed = okEmbed(
        'Now Playing',
        `**${truncate(t.title, 70)}**\nby *${truncate(t.author, 50)}*\n\n${bar}\n\`${pos}\` • Volume \`${snap.volume}%\` • Loop \`${loopModeLabel(snap.loop_mode)}\` • Autoplay \`${snap.autoplay ? 'On' : 'Off'}\``,
      ).setFooter({ text: `Requested by ${t.requester_name} • ${sourceDisplayName(t.source)}` });
      if (t.artwork_url) embed.setThumbnail(t.artwork_url);
      return { embed };
    }

    case 'volume': {
      if (!args[0]) {
        const snap = core.players.getSnapshot(gid);
        return { embed: okEmbed('Volume', `Current playback volume is **${snap.volume}%**.`) };
      }
      const vol = Number(args[0]);
      if (!Number.isFinite(vol) || vol < 0 || vol > 150) {
        throw RippleError.validation('Volume must be a number between 0 and 150.');
      }
      const snap = await core.executePlaybackAction(gid, { type: 'set_volume', volume: Math.round(vol) }, ctx.userId);
      return { embed: okEmbed('Volume Updated', `Playback volume set to **${snap.volume}%**.`) };
    }

    case 'seek': {
      if (!args[0]) throw RippleError.validation('Usage: `seek <mm:ss | 90s | 1m30s>`');
      const ms = parseDurationMs(args.join(' '));
      if (ms === null) throw RippleError.validation('Invalid duration format. Examples: `1:30`, `90s`, `2m15s`.');
      const snap = await core.executePlaybackAction(gid, { type: 'seek', position_ms: ms }, ctx.userId);
      return { embed: okEmbed('Seeked', `Moved playback to \`${formatDurationMs(snap.position_ms)}\`.`) };
    }

    case 'forward': {
      const ms = args[0] ? parseDurationMs(args[0]) : 15_000;
      if (ms === null) throw RippleError.validation('Invalid duration.');
      const r = await core.players.send(gid, { type: 'seekRelative', deltaMs: ms }, defVol, token);
      await core.syncPlayerToLavalink(gid, r.snapshot, { seekMs: r.snapshot.position_ms });
      await core.persistAndPublishSnapshot(gid, r.snapshot);
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Forwarded', `Position is now \`${formatDurationMs(r.snapshot.position_ms)}\`.`) };
    }

    case 'rewind': {
      const ms = args[0] ? parseDurationMs(args[0]) : 15_000;
      if (ms === null) throw RippleError.validation('Invalid duration.');
      const r = await core.players.send(gid, { type: 'seekRelative', deltaMs: -ms }, defVol, token);
      await core.syncPlayerToLavalink(gid, r.snapshot, { seekMs: r.snapshot.position_ms });
      await core.persistAndPublishSnapshot(gid, r.snapshot);
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Rewound', `Position is now \`${formatDurationMs(r.snapshot.position_ms)}\`.`) };
    }

    case 'shuffle': {
      const snap = await core.executePlaybackAction(gid, { type: 'shuffle' }, ctx.userId);
      return { embed: okEmbed('Queue Shuffled', `Shuffled **${snap.queue.length}** upcoming tracks.`) };
    }

    case 'loop': {
      const modeRaw = (args[0] || 'cycle').toLowerCase();
      const map = { off: LoopMode.OFF, none: LoopMode.OFF, track: LoopMode.TRACK, song: LoopMode.TRACK, one: LoopMode.TRACK, queue: LoopMode.QUEUE, all: LoopMode.QUEUE, cycle: 'cycle' };
      const mode = map[modeRaw];
      if (!mode) throw RippleError.validation('Usage: `loop [off|track|queue]`');
      const snap = await core.executePlaybackAction(gid, { type: 'set_loop', mode }, ctx.userId);
      return { embed: okEmbed('Loop Mode', `Loop mode is now **${loopModeLabel(snap.loop_mode)}**.`) };
    }

    case 'autoplay': {
      const enabled = args[0] ? parseBoolArg(args[0]) : undefined;
      if (args[0] && enabled === null) throw RippleError.validation('Usage: `autoplay [on|off]`');
      const snap = await core.executePlaybackAction(gid, { type: 'set_autoplay', enabled }, ctx.userId);
      if (core.db) {
        const updated = await core.db.updateGuildSettings(gid, { autoplay_enabled: snap.autoplay });
        await core.updateGuildConfigCache(gid, updated);
      }
      return { embed: okEmbed('Autoplay', `Autoplay is now **${snap.autoplay ? 'enabled' : 'disabled'}**.`) };
    }

    case 'lyrics': {
      const query = args.join(' ').trim();
      const snap = core.players.getSnapshot(gid);
      const title = query || snap.current?.title;
      const artist = query ? '' : snap.current?.author || '';
      if (!title) throw RippleError.validation('Provide a song title or start playing a track first.');
      const res = await core.lyrics.fetchLyrics(title, artist);
      if (!res.available) {
        return { embed: okEmbed('Lyrics Unavailable', res.reason) };
      }
      return {
        embed: okEmbed(`${truncate(res.title, 60)} — ${truncate(res.artist, 40)}`, truncate(res.lyrics, 3900)).setFooter({
          text: `Source: ${res.source}`,
        }),
      };
    }

    case 'filter': {
      const preset = parseFilterPreset(args[0]);
      if (!preset) {
        throw RippleError.validation('Available presets: `bassboost`, `nightcore`, `vaporwave`, `8d`, `karaoke`, `tremolo`, `vibrato`, `lowpass`, `equalizer`, `reset`.');
      }
      const snap = await core.executePlaybackAction(gid, { type: 'toggle_filter', preset }, ctx.userId);
      const active = snap.filters.presets.length ? snap.filters.presets.join(', ') : 'None';
      return { embed: okEmbed('Filters Updated', `Active filters: **${active}**`) };
    }

    case 'bassboost': {
      const snap = await core.executePlaybackAction(gid, { type: 'toggle_filter', preset: 'bassboost' }, ctx.userId);
      const on = snap.filters.presets.includes('bassboost');
      return { embed: okEmbed('Bassboost', `Bassboost is now **${on ? 'enabled' : 'disabled'}**.`) };
    }

    case 'nightcore': {
      const snap = await core.executePlaybackAction(gid, { type: 'toggle_filter', preset: 'nightcore' }, ctx.userId);
      const on = snap.filters.presets.includes('nightcore');
      return { embed: okEmbed('Nightcore', `Nightcore is now **${on ? 'enabled' : 'disabled'}**.`) };
    }

    case 'remove': {
      const idx = parseInt(args[0], 10);
      if (!idx) throw RippleError.validation('Usage: `remove <queue_position>`');
      const r = await core.players.send(gid, { type: 'remove', index: idx }, defVol, token);
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Track Removed', `Removed **${truncate(r.removed.title, 60)}** from the queue.`) };
    }

    case 'move': {
      const from = parseInt(args[0], 10);
      const to = parseInt(args[1], 10);
      if (!from || !to) throw RippleError.validation('Usage: `move <from> <to>`');
      const r = await core.players.send(gid, { type: 'move', from, to }, defVol, token);
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Track Moved', `Moved **${truncate(r.moved.title, 60)}** to position **#${to}**.`) };
    }

    case 'clear': {
      const r = await core.players.send(gid, { type: 'clear' }, defVol, token);
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Queue Cleared', `Cleared **${r.cleared}** upcoming tracks.`) };
    }

    case 'replay': {
      const r = await core.players.send(gid, { type: 'replay' }, defVol, token);
      await core.syncPlayerToLavalink(gid, r.snapshot, { playTrack: r.nextTrack });
      await core.persistAndPublishSnapshot(gid, r.snapshot);
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Replaying', `Restarted **${truncate(r.nextTrack.title, 60)}**.`) };
    }

    case '247': {
      const enabled = args[0] ? parseBoolArg(args[0]) : undefined;
      if (args[0] && enabled === null) throw RippleError.validation('Usage: `247 [on|off]`');
      const r = await core.players.send(gid, { type: 'set247', enabled }, defVol, token);
      if (core.db) {
        const updated = await core.db.updateGuildSettings(gid, { stay_247: r.snapshot.stay_247 });
        await core.updateGuildConfigCache(gid, updated);
      }
      await core.persistAndPublishSnapshot(gid, r.snapshot);
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('24/7 Mode', `24/7 voice persistence is now **${r.snapshot.stay_247 ? 'enabled' : 'disabled'}**.`) };
    }

    case 'jump': {
      const idx = parseInt(args[0], 10);
      if (!idx) throw RippleError.validation('Usage: `jump <queue_position>`');
      const r = await core.players.send(gid, { type: 'jump', index: idx }, defVol, token);
      await core.syncPlayerToLavalink(gid, r.snapshot, { playTrack: r.nextTrack });
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_START');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Jumped', `Now playing **${truncate(r.nextTrack.title, 60)}**.`) };
    }

    case 'join': {
      const r = await core.players.send(
        gid,
        { type: 'connect', voiceChannelId: ctx.userVoiceChannelId, textChannelId: ctx.channelId },
        defVol,
        token,
      );
      core.voiceSender?.(gid, ctx.userVoiceChannelId);
      await core.persistAndPublishSnapshot(gid, r.snapshot);
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Joined', `Connected to <#${ctx.userVoiceChannelId}>.`) };
    }

    case 'leave': {
      const r = await core.players.send(gid, { type: 'disconnect' }, defVol, token);
      await core.nodes.destroyPlayer(gid);
      core.clearVoiceState?.(gid);
      core.voiceSender?.(gid, null);
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_END');
      await core.panelHooks?.removeActive?.(gid);
      return { embed: okEmbed('Disconnected', 'Left the voice channel.') };
    }

    case 'grab': {
      const snap = core.players.getSnapshot(gid);
      if (!snap.current) throw RippleError.conflict('Nothing is currently playing.');
      if (!core.db) throw RippleError.serviceUnavailable('Database is unavailable.');
      const added = await core.db.addFavorite(ctx.userId, snap.current);
      return {
        embed: okEmbed(
          added ? 'Saved to Favorites' : 'Already Saved',
          `**${truncate(snap.current.title, 60)}** by *${truncate(snap.current.author, 40)}*`,
        ),
        ephemeral: true,
      };
    }

    case 'search': {
      const query = args.join(' ').trim();
      if (!query) throw RippleError.validation('Usage: `search <song title>`');
      const res = await core.resolveTracks(query, ctx.userId, ctx.username);
      if (!res.tracks.length) {
        return { embed: okEmbed('No Results', `No playable tracks found for \`${truncate(query, 80)}\`.`) };
      }
      const choices = res.tracks.slice(0, 10);
      core.panelCoord.setSuggestions(`search:${gid}:${ctx.userId}`, choices);
      const menu = new StringSelectMenuBuilder()
        .setCustomId(`ripple:v1:search:select:${ctx.userId}`)
        .setPlaceholder('Select a track to play')
        .addOptions(
          choices.map((t, i) =>
            new StringSelectMenuOptionBuilder()
              .setLabel(`${i + 1}. ${truncate(t.title, 85)}`)
              .setValue(truncate(t.identifier || String(i), 100))
              .setDescription(`${truncate(t.author, 50)} • ${t.is_stream ? 'LIVE' : formatDurationMs(t.length_ms)}`),
          ),
        );
      return {
        embed: okEmbed(
          'Search Results',
          choices
            .map((t, i) => `\`${i + 1}.\` **${truncate(t.title, 52)}** — *${truncate(t.author, 28)}* (\`${t.is_stream ? 'LIVE' : formatDurationMs(t.length_ms)}\`)`)
            .join('\n'),
        ),
        components: [new ActionRowBuilder().addComponents(menu)],
      };
    }

    case 'forceskip': {
      const snap = await core.executePlaybackAction(gid, { type: 'skip' }, ctx.userId);
      return {
        embed: okEmbed(
          'Force Skipped',
          snap.current ? `Now playing **${truncate(snap.current.title, 60)}**.` : 'Queue is now empty.',
        ),
      };
    }

    case 'voteskip': {
      const listenerCount = Math.max(1, Number(ctx.voiceListenerCount || 1));
      const r = await core.players.send(
        gid,
        { type: 'voteSkip', userId: ctx.userId, listenerCount, ratio: cfg?.vote_skip_ratio ?? 0.5 },
        defVol,
        token,
      );
      if (r.skipped) {
        if (r.nextTrack) await core.syncPlayerToLavalink(gid, r.snapshot, { playTrack: r.nextTrack });
        else await core.nodes.destroyPlayer(gid);
        await core.persistAndPublishSnapshot(gid, r.snapshot, 'TRACK_START');
        await core.panelHooks?.editActive?.(gid, true);
        return {
          embed: okEmbed(
            'Vote Skip Passed',
            `Votes: **${r.votes}/${r.required}** — ${r.nextTrack ? `Now playing **${truncate(r.nextTrack.title, 60)}**.` : 'Queue is now empty.'}`,
          ),
        };
      }
      return {
        embed: okEmbed('Vote Skip Recorded', `Votes to skip: **${r.votes}/${r.required}** needed.`),
      };
    }

    case 'removedupes': {
      const r = await core.players.send(gid, { type: 'removedupes' }, defVol, token);
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Duplicates Removed', `Removed **${r.removed}** duplicate track(s) from the queue.`) };
    }

    case 'swap': {
      const a = parseInt(args[0], 10);
      const b = parseInt(args[1], 10);
      if (!a || !b) throw RippleError.validation('Usage: `swap <pos1> <pos2>`');
      const r = await core.players.send(gid, { type: 'swap', a, b }, defVol, token);
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return {
        embed: okEmbed(
          'Tracks Swapped',
          `Swapped **#${a}** (**${truncate(r.second.title, 40)}**) with **#${b}** (**${truncate(r.first.title, 40)}**).`,
        ),
      };
    }

    case 'resetfilters': {
      const snap = await core.executePlaybackAction(gid, { type: 'toggle_filter', preset: 'reset' }, ctx.userId);
      void snap;
      return { embed: okEmbed('Filters Reset', 'Cleared all active DSP audio filters and voice effects.') };
    }

    case 'speed': {
      const val = Number(args[0]);
      if (!Number.isFinite(val) || val < 0.5 || val > 2.0) {
        throw RippleError.validation('Usage: `speed <0.5 - 2.0>` (e.g. `speed 1.25`)');
      }
      const cur = core.players.getSnapshot(gid).filters.voice_effects;
      const r = await core.players.send(gid, { type: 'setVoiceEffects', pitch: cur.pitch, speed: val, rate: cur.rate }, defVol, token);
      await core.syncPlayerToLavalink(gid, r.snapshot, { includeFilters: true });
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'FILTER_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Speed Updated', `Playback speed set to **${val.toFixed(2)}x**.`) };
    }

    case 'pitch': {
      const val = Number(args[0]);
      if (!Number.isFinite(val) || val < 0.5 || val > 2.0) {
        throw RippleError.validation('Usage: `pitch <0.5 - 2.0>` (e.g. `pitch 0.9`)');
      }
      const cur = core.players.getSnapshot(gid).filters.voice_effects;
      const r = await core.players.send(gid, { type: 'setVoiceEffects', pitch: val, speed: cur.speed, rate: cur.rate }, defVol, token);
      await core.syncPlayerToLavalink(gid, r.snapshot, { includeFilters: true });
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'FILTER_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Pitch Updated', `Voice pitch set to **${val.toFixed(2)}x**.`) };
    }

    case 'leavecleanup': {
      const r = await core.players.send(
        gid,
        { type: 'leavecleanup', memberIds: ctx.voiceMemberIds || [ctx.userId] },
        defVol,
        token,
      );
      await core.persistAndPublishSnapshot(gid, r.snapshot, 'QUEUE_UPDATE');
      await core.panelHooks?.editActive?.(gid, true);
      return { embed: okEmbed('Queue Cleaned', `Removed **${r.removed}** track(s) requested by users who left voice.`) };
    }

    case 'playlist':
      return handlePlaylistCommand(core, ctx, args);

    default:
      throw RippleError.notFound(`Unknown music command: ${name}`);
  }
}

async function handlePlaylistCommand(core, ctx, args) {
  if (!core.db) throw RippleError.serviceUnavailable('Database is unavailable.');
  const sub = (args[0] || '').toLowerCase();
  const rest = args.slice(1);

  if (sub === 'create') {
    const name = rest.join(' ').trim();
    if (!name || name.length > 64) throw RippleError.validation('Usage: `playlist create <name>` (1–64 chars)');
    const pl = await core.db.createPlaylist(ctx.userId, name, null, false);
    return { embed: okEmbed('Playlist Created', `Created playlist **${pl.name}**.`) };
  }

  if (sub === 'delete') {
    const name = rest.join(' ').trim();
    if (!name) throw RippleError.validation('Usage: `playlist delete <name>`');
    const pl = await core.db.getPlaylistByName(ctx.userId, name);
    if (!pl) throw RippleError.notFound(`Playlist \`${name}\` not found.`);
    await core.db.deletePlaylist(ctx.userId, pl.id);
    return { embed: okEmbed('Playlist Deleted', `Deleted playlist **${pl.name}**.`) };
  }

  if (sub === 'add') {
    const name = rest[0];
    const query = rest.slice(1).join(' ').trim();
    if (!name) throw RippleError.validation('Usage: `playlist add <playlist_name> [song query]`');
    const pl = await core.db.getPlaylistByName(ctx.userId, name);
    if (!pl) throw RippleError.notFound(`Playlist \`${name}\` not found.`);
    let track = null;
    if (query) {
      const res = await core.resolveTracks(query, ctx.userId, ctx.username);
      track = res.tracks[0] ?? null;
    } else if (ctx.guildId) {
      track = core.players.getSnapshot(ctx.guildId).current;
    }
    if (!track) throw RippleError.notFound('No track found to add.');
    await core.db.addTrackToPlaylist(pl.id, track, ctx.userId);
    return { embed: okEmbed('Track Added', `Added **${truncate(track.title, 60)}** to **${pl.name}**.`) };
  }

  if (sub === 'remove') {
    const name = rest[0];
    const pos = parseInt(rest[1], 10);
    if (!name || !pos) throw RippleError.validation('Usage: `playlist remove <playlist_name> <position>`');
    const pl = await core.db.getPlaylistByName(ctx.userId, name);
    if (!pl) throw RippleError.notFound(`Playlist \`${name}\` not found.`);
    const ok = await core.db.removePlaylistTrackByPos(pl.id, pos - 1);
    if (!ok) throw RippleError.notFound(`No track at position #${pos}.`);
    return { embed: okEmbed('Track Removed', `Removed track #${pos} from **${pl.name}**.`) };
  }

  if (sub === 'play') {
    if (!ctx.guildId || !ctx.userVoiceChannelId) {
      throw RippleError.validation('Join a voice channel first to play a playlist.');
    }
    const name = rest.join(' ').trim();
    if (!name) throw RippleError.validation('Usage: `playlist play <name>`');
    const pl = await core.db.getPlaylistByName(ctx.userId, name);
    if (!pl) throw RippleError.notFound(`Playlist \`${name}\` not found.`);
    const rows = await core.db.getPlaylistTracks(pl.id);
    if (!rows.length) throw RippleError.conflict(`Playlist **${pl.name}** is empty.`);
    const tracks = rows.map((r) => ({
      entry_id: `${Date.now().toString(36)}-${r.id}`,
      encoded: r.encoded,
      identifier: r.track_identifier,
      title: r.title,
      author: r.author,
      length_ms: Number(r.length_ms || 0),
      is_stream: false,
      is_seekable: true,
      uri: r.uri,
      artwork_url: r.artwork_url,
      source: r.source,
      requester_id: ctx.userId,
      requester_name: ctx.username,
      added_at: new Date().toISOString(),
    }));
    const cfg = await core.getGuildConfig(ctx.guildId);
    const enq = await core.players.send(
      ctx.guildId,
      { type: 'enqueue', tracks, voiceChannelId: ctx.userVoiceChannelId, textChannelId: ctx.channelId },
      cfg?.default_volume ?? 80,
    );
    if (enq.startedTrack) {
      core.voiceSender?.(ctx.guildId, ctx.userVoiceChannelId);
      await core.ensureVoiceReady?.(ctx.guildId, ctx.userVoiceChannelId, 5000);
      await core.syncPlayerToLavalink(ctx.guildId, enq.snapshot, { playTrack: enq.startedTrack });
    }
    await core.persistAndPublishSnapshot(ctx.guildId, enq.snapshot, 'QUEUE_UPDATE');
    await core.panelHooks?.reposition?.(ctx.guildId, ctx.channelId);
    return { embed: okEmbed('Playlist Loaded', `Queued **${enq.added}** tracks from **${pl.name}**.`) };
  }

  if (sub === 'view') {
    const name = rest.join(' ').trim();
    if (!name) {
      const list = await core.db.listUserPlaylists(ctx.userId);
      const body = list.length
        ? list.map((p) => `• **${p.name}** (${p.track_count} tracks)${p.is_public && p.share_code ? ` • Code: \`${p.share_code}\`` : ''}`).join('\n')
        : '*You have no playlists yet. Create one with `playlist create <name>`.*';
      return { embed: okEmbed('Your Playlists', body), ephemeral: true };
    }
    const pl = await core.db.getPlaylistByName(ctx.userId, name);
    if (!pl) throw RippleError.notFound(`Playlist \`${name}\` not found.`);
    const rows = await core.db.getPlaylistTracks(pl.id);
    const body = rows.length
      ? rows.slice(0, 15).map((r, i) => `\`${i + 1}.\` ${truncate(r.title, 48)} — *${truncate(r.author, 24)}*`).join('\n')
      : '*Empty playlist.*';
    return { embed: okEmbed(`Playlist: ${pl.name}`, body).setFooter({ text: `${rows.length} tracks` }), ephemeral: true };
  }

  if (sub === 'share') {
    const name = rest.join(' ').trim();
    if (!name) throw RippleError.validation('Usage: `playlist share <name>`');
    const pl = await core.db.getPlaylistByName(ctx.userId, name);
    if (!pl) throw RippleError.notFound(`Playlist \`${name}\` not found.`);
    const code = await core.db.sharePlaylist(ctx.userId, pl.id);
    return { embed: okEmbed('Playlist Shared', `**${pl.name}** is now public.\nShare code: \`${code}\``) };
  }

  throw RippleError.validation('Usage: `playlist <create|delete|add|remove|play|view|share> ...`');
}
