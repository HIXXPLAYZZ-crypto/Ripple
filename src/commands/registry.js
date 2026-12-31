/**
 * Declarative registry of all 49 top-level Ripple commands.
 * 28 Music + 10 Configuration (incl. `panel`) + 1 Playlist (7 subcommands)
 * + 4 User (incl. `stats`) + 6 Administration (incl. `botstats`).
 */

export const PermissionLevel = Object.freeze({
  EVERYONE: 'Everyone',
  DJ: 'Dj',
  MANAGE_GUILD: 'ManageGuild',
  ADMINISTRATOR: 'Administrator',
  GUILD_OWNER: 'GuildOwner',
  DEVELOPER: 'Developer',
});

export const CommandCategory = Object.freeze({
  MUSIC: 'Music',
  CONFIGURATION: 'Configuration',
  PLAYLISTS: 'Playlists',
  USER: 'User',
  ADMINISTRATION: 'Administration',
});

function cmd({
  name,
  description,
  category,
  aliases = [],
  usage,
  examples = [],
  permission = PermissionLevel.EVERYONE,
  cooldown_secs = 2,
  guild_only = true,
  ephemeral = false,
  requires_voice = false,
  requires_same_voice = false,
  requires_queue = false,
  requires_dj = false,
  bypass_allowed_channels = false,
  bypass_maintenance = false,
  audit_logged = false,
  subcommands = [],
  required_feature = null,
}) {
  return Object.freeze({
    name,
    description,
    category,
    aliases: Object.freeze(aliases),
    usage,
    examples: Object.freeze(examples),
    permission,
    cooldown_secs,
    guild_only,
    ephemeral,
    requires_voice,
    requires_same_voice,
    requires_queue,
    requires_dj,
    bypass_allowed_channels,
    bypass_maintenance,
    audit_logged,
    subcommands: Object.freeze(subcommands),
    required_feature,
  });
}

const P = PermissionLevel;
const C = CommandCategory;

export const ALL_COMMANDS = Object.freeze([
  // ==================== MUSIC (28) ====================
  cmd({ name: 'play', description: 'Play a song, playlist, or search query', category: C.MUSIC, aliases: ['p'], usage: 'play <query or url>', examples: ['play midnight city', 'play https://www.youtube.com/watch?v=...'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true }),
  cmd({ name: 'pause', description: 'Pause the current track', category: C.MUSIC, usage: 'pause', examples: ['pause'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'resume', description: 'Resume playback', category: C.MUSIC, usage: 'resume', examples: ['resume'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'skip', description: 'Skip the currently playing track', category: C.MUSIC, aliases: ['s'], usage: 'skip', examples: ['skip'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'previous', description: 'Play the previous track from history', category: C.MUSIC, aliases: ['prev', 'pre'], usage: 'previous', examples: ['previous'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_dj: true }),
  cmd({ name: 'stop', description: 'Stop playback and clear the queue', category: C.MUSIC, usage: 'stop', examples: ['stop'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_dj: true, audit_logged: true }),
  cmd({ name: 'queue', description: 'Show the current playback queue', category: C.MUSIC, aliases: ['q'], usage: 'queue [page]', examples: ['queue', 'queue 2'], cooldown_secs: 2 }),
  cmd({ name: 'nowplaying', description: 'Display details about the current track', category: C.MUSIC, aliases: ['np'], usage: 'nowplaying', examples: ['nowplaying'], cooldown_secs: 2, requires_queue: true }),
  cmd({ name: 'volume', description: 'Set or view playback volume (0-150%)', category: C.MUSIC, aliases: ['vol', 'v'], usage: 'volume [0-150]', examples: ['volume 80', 'volume'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_dj: true }),
  cmd({ name: 'seek', description: 'Seek to a specific timestamp in the current track', category: C.MUSIC, usage: 'seek <time>', examples: ['seek 1:30', 'seek 90s'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'forward', description: 'Skip forward by a duration (default 15s)', category: C.MUSIC, usage: 'forward [duration]', examples: ['forward', 'forward 30s'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'rewind', description: 'Rewind playback by a duration (default 15s)', category: C.MUSIC, usage: 'rewind [duration]', examples: ['rewind', 'rewind 20s'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'shuffle', description: 'Shuffle all upcoming tracks in the queue', category: C.MUSIC, usage: 'shuffle', examples: ['shuffle'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'loop', description: 'Set loop mode (off, track, queue)', category: C.MUSIC, usage: 'loop [off|track|queue]', examples: ['loop track', 'loop queue', 'loop off'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_dj: true }),
  cmd({ name: 'autoplay', description: 'Toggle automatic related-track playback', category: C.MUSIC, usage: 'autoplay [on|off]', examples: ['autoplay on', 'autoplay'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_dj: true }),
  cmd({ name: 'lyrics', description: 'Fetch lyrics for the current or specified track from an authorized provider', category: C.MUSIC, usage: 'lyrics [query]', examples: ['lyrics'], cooldown_secs: 5 }),
  cmd({ name: 'filter', description: 'Toggle a Lavalink DSP audio filter preset', category: C.MUSIC, aliases: ['f'], usage: 'filter <preset>', examples: ['filter bassboost', 'filter 8d', 'filter reset'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'bassboost', description: 'Toggle the bassboost audio filter', category: C.MUSIC, aliases: ['bb'], usage: 'bassboost', examples: ['bassboost'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'nightcore', description: 'Toggle the nightcore audio filter', category: C.MUSIC, aliases: ['nc'], usage: 'nightcore', examples: ['nightcore'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'remove', description: 'Remove a track from the queue by position', category: C.MUSIC, aliases: ['rm'], usage: 'remove <index>', examples: ['remove 3'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'move', description: 'Move a track from one queue position to another', category: C.MUSIC, usage: 'move <from> <to>', examples: ['move 4 1'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'clear', description: 'Clear all upcoming tracks from the queue', category: C.MUSIC, aliases: ['cls'], usage: 'clear', examples: ['clear'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'replay', description: 'Restart the currently playing track', category: C.MUSIC, usage: 'replay', examples: ['replay'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: '247', description: 'Toggle 24/7 voice channel persistence', category: C.MUSIC, usage: '247 [on|off]', examples: ['247 on'], permission: P.MANAGE_GUILD, cooldown_secs: 3, audit_logged: true }),
  cmd({ name: 'jump', description: 'Jump directly to a track position in the queue', category: C.MUSIC, aliases: ['skipto'], usage: 'jump <index>', examples: ['jump 5'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'join', description: 'Summon Ripple to your voice channel', category: C.MUSIC, aliases: ['j', 'connect', 'summon'], usage: 'join', examples: ['join'], cooldown_secs: 3, requires_voice: true }),
  cmd({ name: 'leave', description: 'Disconnect Ripple from the voice channel', category: C.MUSIC, aliases: ['dc', 'disconnect'], usage: 'leave', examples: ['leave', 'dc'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_dj: true }),
  cmd({ name: 'grab', description: 'Save the current track details to your favorites', category: C.MUSIC, aliases: ['save'], usage: 'grab', examples: ['grab'], cooldown_secs: 2, ephemeral: true, requires_queue: true }),
  cmd({ name: 'search', description: 'Search for tracks and pick one interactively', category: C.MUSIC, aliases: ['find'], usage: 'search <query>', examples: ['search midnight city'], cooldown_secs: 3, requires_voice: true, requires_same_voice: true }),
  cmd({ name: 'forceskip', description: 'Immediately skip the current track (DJ/Manage Server)', category: C.MUSIC, aliases: ['fs'], usage: 'forceskip', examples: ['forceskip'], permission: P.DJ, cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'voteskip', description: 'Vote to skip the currently playing track', category: C.MUSIC, aliases: ['vs'], usage: 'voteskip', examples: ['voteskip'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true }),
  cmd({ name: 'removedupes', description: 'Remove duplicate tracks from the upcoming queue', category: C.MUSIC, aliases: ['dedupe'], usage: 'removedupes', examples: ['removedupes'], cooldown_secs: 3, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'swap', description: 'Swap two track positions in the queue', category: C.MUSIC, usage: 'swap <pos1> <pos2>', examples: ['swap 1 3'], cooldown_secs: 1, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'resetfilters', description: 'Reset all active audio filters and voice effects', category: C.MUSIC, aliases: ['clearfilters'], usage: 'resetfilters', examples: ['resetfilters'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'speed', description: 'Set playback speed multiplier (0.5 - 2.0)', category: C.MUSIC, usage: 'speed <0.5-2.0>', examples: ['speed 1.25'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'pitch', description: 'Set voice pitch multiplier (0.5 - 2.0)', category: C.MUSIC, usage: 'pitch <0.5-2.0>', examples: ['pitch 0.9'], cooldown_secs: 2, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),
  cmd({ name: 'leavecleanup', description: 'Remove queued tracks from users who left voice', category: C.MUSIC, aliases: ['cleanup'], usage: 'leavecleanup', examples: ['leavecleanup'], cooldown_secs: 3, requires_voice: true, requires_same_voice: true, requires_queue: true, requires_dj: true }),

  // ==================== CONFIGURATION (10) ====================
  cmd({ name: 'prefix', description: 'View, set, or reset the server command prefix', category: C.CONFIGURATION, usage: 'prefix [view|set <new>|reset]', examples: ['prefix', 'prefix set r!', 'prefix reset'], cooldown_secs: 2, bypass_allowed_channels: true, audit_logged: true, subcommands: ['view', 'set', 'reset'] }),
  cmd({ name: 'setprefix', description: 'Set the server command prefix', category: C.CONFIGURATION, aliases: ['changeprefix', 'set-prefix', 'prefixset'], usage: 'setprefix <new_prefix>', examples: ['setprefix r!', 'setprefix none'], permission: P.MANAGE_GUILD, cooldown_secs: 3, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'noprefix', description: 'Toggle guild-wide or authorized user no-prefix mode', category: C.CONFIGURATION, usage: 'noprefix [on|off|user <id>]', examples: ['noprefix on', 'noprefix off'], permission: P.MANAGE_GUILD, cooldown_secs: 3, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'help', description: 'Show Ripple command documentation and usage', category: C.CONFIGURATION, aliases: ['h', 'commands'], usage: 'help [command]', examples: ['help', 'help play'], cooldown_secs: 2, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true }),
  cmd({ name: 'settings', description: 'View or modify server playback settings', category: C.CONFIGURATION, usage: 'settings', examples: ['settings'], permission: P.MANAGE_GUILD, cooldown_secs: 3, ephemeral: true, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'djrole', description: 'Add, remove, or list DJ roles for this server', category: C.CONFIGURATION, usage: 'djrole <add|remove|list> [@role]', examples: ['djrole list', 'djrole add @DJ'], permission: P.MANAGE_GUILD, cooldown_secs: 2, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'allowedchannels', description: 'Configure channels where music commands are allowed', category: C.CONFIGURATION, usage: 'allowedchannels <add|remove|clear|list> [#channel]', examples: ['allowedchannels list', 'allowedchannels add #music'], permission: P.MANAGE_GUILD, cooldown_secs: 2, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'defaultvolume', description: 'Set the default playback volume for new sessions', category: C.CONFIGURATION, usage: 'defaultvolume <0-150>', examples: ['defaultvolume 75'], permission: P.MANAGE_GUILD, cooldown_secs: 2, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'permissions', description: 'Configure per-command allow/deny overrides', category: C.CONFIGURATION, usage: 'permissions <list|allow|deny> <command> <target_id>', examples: ['permissions list'], permission: P.ADMINISTRATOR, cooldown_secs: 2, ephemeral: true, bypass_allowed_channels: true, audit_logged: true }),
  cmd({ name: 'panel', description: 'Manage the persistent interactive music dashboard', category: C.CONFIGURATION, usage: 'panel [refresh|move <channel>|reset|enable|disable|settings]', examples: ['panel', 'panel refresh', 'panel move #music', 'panel enable', 'panel disable'], permission: P.MANAGE_GUILD, cooldown_secs: 3, ephemeral: true, bypass_allowed_channels: true, audit_logged: true, subcommands: ['refresh', 'move', 'reset', 'enable', 'disable', 'settings'] }),

  // ==================== PLAYLISTS (1 with 7 subcommands) ====================
  cmd({ name: 'playlist', description: 'Create, manage, play, and share custom playlists', category: C.PLAYLISTS, usage: 'playlist <create|delete|add|remove|play|view|share> ...', examples: ['playlist create Favorites', 'playlist play Favorites'], cooldown_secs: 3, subcommands: ['create', 'delete', 'add', 'remove', 'play', 'view', 'share'] }),

  // ==================== USER (4) ====================
  cmd({ name: 'favorites', description: 'List or play your saved favorite tracks', category: C.USER, usage: 'favorites [page]', examples: ['favorites'], cooldown_secs: 2, guild_only: false, ephemeral: true }),
  cmd({ name: 'history', description: 'View your recently played tracks', category: C.USER, usage: 'history [page]', examples: ['history'], cooldown_secs: 2, guild_only: false, ephemeral: true }),
  cmd({ name: 'profile', description: 'View your Ripple profile and preferences', category: C.USER, usage: 'profile', examples: ['profile'], cooldown_secs: 3, guild_only: false, ephemeral: true }),
  cmd({ name: 'stats', description: 'View your personal listening statistics', category: C.USER, usage: 'stats', examples: ['stats'], cooldown_secs: 3, guild_only: false, ephemeral: true }),

  // ==================== ADMINISTRATION (6) ====================
  cmd({ name: 'ping', description: 'Check Ripple gateway, API, Redis, and audio node latency', category: C.ADMINISTRATION, usage: 'ping', examples: ['ping'], cooldown_secs: 3, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true }),
  cmd({ name: 'invite', description: 'Get the invite link for Ripple and the web dashboard', category: C.ADMINISTRATION, usage: 'invite', examples: ['invite'], cooldown_secs: 5, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true }),
  cmd({ name: 'maintenance', description: 'Toggle global maintenance mode (developers only)', category: C.ADMINISTRATION, usage: 'maintenance <on|off> [reason]', examples: ['maintenance on Deploying update'], permission: P.DEVELOPER, cooldown_secs: 2, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true, audit_logged: true }),
  cmd({ name: 'blacklist', description: 'Manage global user/guild blacklists (developers only)', category: C.ADMINISTRATION, usage: 'blacklist <add|remove> <user|guild> <id> [reason]', examples: ['blacklist add user 123456 Abuse'], permission: P.DEVELOPER, cooldown_secs: 2, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true, audit_logged: true }),
  cmd({ name: 'serverinfo', description: 'Display public summary info for this server', category: C.ADMINISTRATION, usage: 'serverinfo', examples: ['serverinfo'], cooldown_secs: 5, ephemeral: true, bypass_allowed_channels: true }),
  cmd({ name: 'botstats', description: 'Display Ripple bot statistics, shards, and resource monitoring', category: C.ADMINISTRATION, aliases: ['botinfo', 'bi', 'status'], usage: 'botstats [overview|detailed|live|shards|system]', examples: ['botstats', 'botstats detailed', 'botstats shards', 'botstats live', 'botstats system'], cooldown_secs: 3, guild_only: false, ephemeral: false, bypass_allowed_channels: true, bypass_maintenance: true, subcommands: ['detailed', 'live', 'shards', 'system'] }),
  cmd({ name: 'premium', description: 'View this server\'s plan status and available features', category: C.ADMINISTRATION, aliases: ['plan'], usage: 'premium', examples: ['premium'], cooldown_secs: 3, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true }),
  cmd({ name: 'uptime', description: 'Display Ripple uptime and active player count', category: C.ADMINISTRATION, usage: 'uptime', examples: ['uptime'], cooldown_secs: 3, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true }),
  cmd({ name: 'support', description: 'Get Ripple support, upgrade, and dashboard links', category: C.ADMINISTRATION, usage: 'support', examples: ['support'], cooldown_secs: 5, guild_only: false, ephemeral: true, bypass_allowed_channels: true, bypass_maintenance: true }),
]);

const COMMAND_LOOKUP = new Map();
for (const spec of ALL_COMMANDS) {
  COMMAND_LOOKUP.set(spec.name.toLowerCase(), spec);
  for (const alias of spec.aliases) {
    COMMAND_LOOKUP.set(alias.toLowerCase(), spec);
  }
}

export function resolveCommand(input) {
  if (typeof input !== 'string') return null;
  return COMMAND_LOOKUP.get(input.trim().toLowerCase()) ?? null;
}

export function commandBreakdown() {
  let subcommands = 0;
  let aliases = 0;
  for (const spec of ALL_COMMANDS) {
    subcommands += spec.subcommands.length;
    aliases += spec.aliases.length;
  }
  return {
    top_level: ALL_COMMANDS.length,
    subcommands,
    aliases,
    total_invocable: ALL_COMMANDS.length + subcommands + aliases,
  };
}

export function commandDocs() {
  return ALL_COMMANDS.map((s) => ({
    name: s.name,
    description: s.description,
    category: s.category,
    aliases: [...s.aliases],
    usage: s.usage,
    examples: [...s.examples],
    permission: s.permission,
    cooldown_secs: s.cooldown_secs,
    requires_voice: s.requires_voice,
    requires_dj: s.requires_dj,
    subcommands: [...s.subcommands],
  }));
}
