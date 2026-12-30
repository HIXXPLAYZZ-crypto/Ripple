//! Declarative registry of all 48 top-level Ripple commands.

use ripple_types::{
    CommandCategory, CommandContextScope, CommandDocDto, CommandSpec, PermissionLevel,
    ResponseVisibility,
};

macro_rules! cmd {
    (
        name: $name:expr,
        desc: $desc:expr,
        cat: $cat:expr,
        aliases: $aliases:expr,
        usage: $usage:expr,
        examples: $examples:expr,
        perm: $perm:expr,
        cd: $cd:expr,
        scope: $scope:expr,
        vis: $vis:expr,
        voice: $voice:expr,
        same_voice: $same_voice:expr,
        queue: $queue:expr,
        dj: $dj:expr,
        bypass_ch: $bypass_ch:expr,
        bypass_maint: $bypass_maint:expr,
        audit: $audit:expr,
        subs: $subs:expr $(,)?
    ) => {
        CommandSpec {
            name: $name,
            description: $desc,
            category: $cat,
            aliases: $aliases,
            usage: $usage,
            examples: $examples,
            permission: $perm,
            cooldown_secs: $cd,
            scope: $scope,
            visibility: $vis,
            requires_voice: $voice,
            requires_same_voice: $same_voice,
            requires_queue: $queue,
            requires_dj: $dj,
            bypass_allowed_channels: $bypass_ch,
            bypass_maintenance: $bypass_maint,
            audit_logged: $audit,
            subcommands: $subs,
            required_feature: None,
        }
    };
}

/// Canonical list of all 48 top-level commands.
pub const ALL_COMMANDS: &[CommandSpec] = &[
    // ==================== MUSIC (28) ====================
    cmd!(
        name: "play", desc: "Play a song, playlist, or search query",
        cat: CommandCategory::Music, aliases: &["p"], usage: "play <query or url>",
        examples: &["play midnight city", "play https://www.youtube.com/watch?v=..."],
        perm: PermissionLevel::Everyone, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: true, same_voice: true, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "pause", desc: "Pause the current track",
        cat: CommandCategory::Music, aliases: &[], usage: "pause",
        examples: &["pause"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "resume", desc: "Resume playback",
        cat: CommandCategory::Music, aliases: &[], usage: "resume",
        examples: &["resume"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "skip", desc: "Skip the currently playing track",
        cat: CommandCategory::Music, aliases: &["s"], usage: "skip",
        examples: &["skip"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "previous", desc: "Play the previous track from history",
        cat: CommandCategory::Music, aliases: &["prev"], usage: "previous",
        examples: &["previous"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: false, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "stop", desc: "Stop playback and clear the queue",
        cat: CommandCategory::Music, aliases: &[], usage: "stop",
        examples: &["stop"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: false, dj: true,
        bypass_ch: false, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "queue", desc: "Show the current playback queue",
        cat: CommandCategory::Music, aliases: &["q"], usage: "queue [page]",
        examples: &["queue", "queue 2"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "nowplaying", desc: "Display details about the current track",
        cat: CommandCategory::Music, aliases: &["np"], usage: "nowplaying",
        examples: &["nowplaying"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: false, same_voice: false, queue: true, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "volume", desc: "Set or view playback volume (0-150%)",
        cat: CommandCategory::Music, aliases: &["vol"], usage: "volume [0-150]",
        examples: &["volume 80", "volume"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: false, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "seek", desc: "Seek to a specific timestamp in the current track",
        cat: CommandCategory::Music, aliases: &[], usage: "seek <time>",
        examples: &["seek 1:30", "seek 90s"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "forward", desc: "Skip forward by a duration (default 15s)",
        cat: CommandCategory::Music, aliases: &[], usage: "forward [duration]",
        examples: &["forward", "forward 30s"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "rewind", desc: "Rewind playback by a duration (default 15s)",
        cat: CommandCategory::Music, aliases: &[], usage: "rewind [duration]",
        examples: &["rewind", "rewind 20s"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "shuffle", desc: "Shuffle all upcoming tracks in the queue",
        cat: CommandCategory::Music, aliases: &[], usage: "shuffle",
        examples: &["shuffle"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "loop", desc: "Set loop mode (off, track, queue)",
        cat: CommandCategory::Music, aliases: &[], usage: "loop [off|track|queue]",
        examples: &["loop track", "loop queue", "loop off"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: false, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "autoplay", desc: "Toggle automatic related-track playback",
        cat: CommandCategory::Music, aliases: &[], usage: "autoplay [on|off]",
        examples: &["autoplay on", "autoplay"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: false, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "lyrics", desc: "Fetch lyrics for the current or specified track from an authorized provider",
        cat: CommandCategory::Music, aliases: &[], usage: "lyrics [query]",
        examples: &["lyrics"], perm: PermissionLevel::Everyone, cd: 5,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "filter", desc: "Toggle a Lavalink DSP audio filter preset",
        cat: CommandCategory::Music, aliases: &[], usage: "filter <preset>",
        examples: &["filter bassboost", "filter 8d", "filter reset"],
        perm: PermissionLevel::Everyone, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "bassboost", desc: "Toggle the bassboost audio filter",
        cat: CommandCategory::Music, aliases: &["bb"], usage: "bassboost",
        examples: &["bassboost"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "nightcore", desc: "Toggle the nightcore audio filter",
        cat: CommandCategory::Music, aliases: &["nc"], usage: "nightcore",
        examples: &["nightcore"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "remove", desc: "Remove a track from the queue by position",
        cat: CommandCategory::Music, aliases: &[], usage: "remove <index>",
        examples: &["remove 3"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "move", desc: "Move a track from one queue position to another",
        cat: CommandCategory::Music, aliases: &[], usage: "move <from> <to>",
        examples: &["move 4 1"], perm: PermissionLevel::Everyone, cd: 1,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "clear", desc: "Clear all upcoming tracks from the queue",
        cat: CommandCategory::Music, aliases: &[], usage: "clear",
        examples: &["clear"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "replay", desc: "Restart the currently playing track",
        cat: CommandCategory::Music, aliases: &[], usage: "replay",
        examples: &["replay"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "247", desc: "Toggle 24/7 voice channel persistence",
        cat: CommandCategory::Music, aliases: &[], usage: "247 [on|off]",
        examples: &["247 on"], perm: PermissionLevel::ManageGuild, cd: 3,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "jump", desc: "Jump directly to a track position in the queue",
        cat: CommandCategory::Music, aliases: &[], usage: "jump <index>",
        examples: &["jump 5"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: true, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "join", desc: "Summon Ripple to your voice channel",
        cat: CommandCategory::Music, aliases: &["j", "connect", "summon"], usage: "join",
        examples: &["join"], perm: PermissionLevel::Everyone, cd: 3,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "leave", desc: "Disconnect Ripple from the voice channel",
        cat: CommandCategory::Music, aliases: &["dc"], usage: "leave",
        examples: &["leave", "dc"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Public,
        voice: true, same_voice: true, queue: false, dj: true,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "grab", desc: "Save the current track details to your favorites",
        cat: CommandCategory::Music, aliases: &["save"], usage: "grab",
        examples: &["grab"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: true, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    // ==================== CONFIGURATION (9) ====================
    cmd!(
        name: "prefix", desc: "View, set, or reset the server command prefix",
        cat: CommandCategory::Configuration, aliases: &[], usage: "prefix [view|set <new>|reset]",
        examples: &["prefix", "prefix set r!", "prefix reset"],
        perm: PermissionLevel::Everyone, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &["view", "set", "reset"]
    ),
    cmd!(
        name: "setprefix", desc: "Set the server command prefix",
        cat: CommandCategory::Configuration,
        aliases: &["changeprefix", "set-prefix", "prefixset"],
        usage: "setprefix <new_prefix>", examples: &["setprefix r!", "setprefix none"],
        perm: PermissionLevel::ManageGuild, cd: 3, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "noprefix", desc: "Toggle guild-wide or authorized user no-prefix mode",
        cat: CommandCategory::Configuration, aliases: &[], usage: "noprefix [on|off|user <id>]",
        examples: &["noprefix on", "noprefix off"],
        perm: PermissionLevel::ManageGuild, cd: 3, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "help", desc: "Show Ripple command documentation and usage",
        cat: CommandCategory::Configuration, aliases: &["h", "commands"], usage: "help [command]",
        examples: &["help", "help play"],
        perm: PermissionLevel::Everyone, cd: 2, scope: CommandContextScope::DmAllowed,
        vis: ResponseVisibility::Ephemeral, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: true, audit: false, subs: &[]
    ),
    cmd!(
        name: "settings", desc: "View or modify server playback settings",
        cat: CommandCategory::Configuration, aliases: &[], usage: "settings",
        examples: &["settings"],
        perm: PermissionLevel::ManageGuild, cd: 3, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Ephemeral, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "djrole", desc: "Add, remove, or list DJ roles for this server",
        cat: CommandCategory::Configuration, aliases: &[], usage: "djrole <add|remove|list> [@role]",
        examples: &["djrole list", "djrole add @DJ"],
        perm: PermissionLevel::ManageGuild, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "allowedchannels", desc: "Configure channels where music commands are allowed",
        cat: CommandCategory::Configuration, aliases: &[], usage: "allowedchannels <add|remove|clear|list> [#channel]",
        examples: &["allowedchannels list", "allowedchannels add #music"],
        perm: PermissionLevel::ManageGuild, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "defaultvolume", desc: "Set the default playback volume for new sessions",
        cat: CommandCategory::Configuration, aliases: &[], usage: "defaultvolume <0-150>",
        examples: &["defaultvolume 75"],
        perm: PermissionLevel::ManageGuild, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "permissions", desc: "Configure per-command allow/deny overrides",
        cat: CommandCategory::Configuration, aliases: &[], usage: "permissions <list|allow|deny> <command> <target_id>",
        examples: &["permissions list"],
        perm: PermissionLevel::Administrator, cd: 2, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Ephemeral, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true, subs: &[]
    ),
    cmd!(
        name: "panel", desc: "Manage the persistent interactive music dashboard",
        cat: CommandCategory::Configuration, aliases: &[],
        usage: "panel [refresh|move <channel>|reset|enable|disable|settings]",
        examples: &["panel", "panel refresh", "panel move #music", "panel enable", "panel disable"],
        perm: PermissionLevel::ManageGuild, cd: 3, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Ephemeral, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: true,
        subs: &["refresh", "move", "reset", "enable", "disable", "settings"]
    ),
    // ==================== PLAYLISTS (1 with 7 subcommands) ====================
    cmd!(
        name: "playlist", desc: "Create, manage, play, and share custom playlists",
        cat: CommandCategory::Playlists, aliases: &[],
        usage: "playlist <create|delete|add|remove|play|view|share> ...",
        examples: &["playlist create Favorites", "playlist play Favorites"],
        perm: PermissionLevel::Everyone, cd: 3, scope: CommandContextScope::GuildOnly,
        vis: ResponseVisibility::Public, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false,
        subs: &["create", "delete", "add", "remove", "play", "view", "share"]
    ),
    // ==================== USER (4) ====================
    cmd!(
        name: "favorites", desc: "List or play your saved favorite tracks",
        cat: CommandCategory::User, aliases: &[], usage: "favorites [page]",
        examples: &["favorites"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "history", desc: "View your recently played tracks",
        cat: CommandCategory::User, aliases: &[], usage: "history [page]",
        examples: &["history"], perm: PermissionLevel::Everyone, cd: 2,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "profile", desc: "View your Ripple profile and preferences",
        cat: CommandCategory::User, aliases: &[], usage: "profile",
        examples: &["profile"], perm: PermissionLevel::Everyone, cd: 3,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "stats", desc: "View your personal listening statistics",
        cat: CommandCategory::User, aliases: &[], usage: "stats",
        examples: &["stats"], perm: PermissionLevel::Everyone, cd: 3,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: false, bypass_maint: false, audit: false, subs: &[]
    ),
    // ==================== ADMINISTRATION (6) ====================
    cmd!(
        name: "ping", desc: "Check Ripple gateway, API, Redis, and audio node latency",
        cat: CommandCategory::Administration, aliases: &[], usage: "ping",
        examples: &["ping"], perm: PermissionLevel::Everyone, cd: 3,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: true, audit: false, subs: &[]
    ),
    cmd!(
        name: "invite", desc: "Get the invite link for Ripple and the web dashboard",
        cat: CommandCategory::Administration, aliases: &[], usage: "invite",
        examples: &["invite"], perm: PermissionLevel::Everyone, cd: 5,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: true, audit: false, subs: &[]
    ),
    cmd!(
        name: "maintenance", desc: "Toggle global maintenance mode (developers only)",
        cat: CommandCategory::Administration, aliases: &[], usage: "maintenance <on|off> [reason]",
        examples: &["maintenance on Deploying update"],
        perm: PermissionLevel::Developer, cd: 2, scope: CommandContextScope::DmAllowed,
        vis: ResponseVisibility::Ephemeral, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: true, audit: true, subs: &[]
    ),
    cmd!(
        name: "blacklist", desc: "Manage global user/guild blacklists (developers only)",
        cat: CommandCategory::Administration, aliases: &[], usage: "blacklist <add|remove> <user|guild> <id> [reason]",
        examples: &["blacklist add user 123456 Abuse"],
        perm: PermissionLevel::Developer, cd: 2, scope: CommandContextScope::DmAllowed,
        vis: ResponseVisibility::Ephemeral, voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: true, audit: true, subs: &[]
    ),
    cmd!(
        name: "serverinfo", desc: "Display public summary info for this server",
        cat: CommandCategory::Administration, aliases: &[], usage: "serverinfo",
        examples: &["serverinfo"], perm: PermissionLevel::Everyone, cd: 5,
        scope: CommandContextScope::GuildOnly, vis: ResponseVisibility::Ephemeral,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: false, audit: false, subs: &[]
    ),
    cmd!(
        name: "botstats", desc: "Display Ripple bot statistics, shards, and resource monitoring",
        cat: CommandCategory::Administration, aliases: &["botinfo", "bi", "status"],
        usage: "botstats [detailed|live|shards|system]",
        examples: &["botstats", "botstats detailed", "botstats shards", "botstats live", "botstats system"],
        perm: PermissionLevel::Everyone, cd: 3,
        scope: CommandContextScope::DmAllowed, vis: ResponseVisibility::Public,
        voice: false, same_voice: false, queue: false, dj: false,
        bypass_ch: true, bypass_maint: true, audit: false,
        subs: &["detailed", "live", "shards", "system"]
    ),
];

/// Compute authoritative command breakdown distinguishing top-level commands,
/// subcommands, and aliases.
pub fn command_breakdown() -> ripple_types::CommandBreakdown {
    let mut subcommands = 0usize;
    let mut aliases = 0usize;
    for spec in ALL_COMMANDS {
        subcommands += spec.subcommands.len();
        aliases += spec.aliases.len();
    }
    ripple_types::CommandBreakdown {
        top_level: ALL_COMMANDS.len(),
        subcommands,
        aliases,
    }
}

/// Resolve a command name or alias (case-insensitive) to its canonical `CommandSpec`.
pub fn resolve_command(input: &str) -> Option<&'static CommandSpec> {
    let lower = input.trim().to_ascii_lowercase();
    ALL_COMMANDS.iter().find(|spec| {
        spec.name.eq_ignore_ascii_case(&lower)
            || spec.aliases.iter().any(|a| a.eq_ignore_ascii_case(&lower))
    })
}

/// Export all command specs for the REST API `/api/v1/commands` endpoint & dashboard docs.
pub fn command_docs() -> Vec<CommandDocDto> {
    ALL_COMMANDS
        .iter()
        .map(|s| CommandDocDto {
            name: s.name.to_owned(),
            description: s.description.to_owned(),
            category: s.category.label().to_owned(),
            aliases: s.aliases.iter().map(|a| (*a).to_owned()).collect(),
            usage: s.usage.to_owned(),
            examples: s.examples.iter().map(|e| (*e).to_owned()).collect(),
            permission: format!("{:?}", s.permission),
            cooldown_secs: s.cooldown_secs,
            requires_voice: s.requires_voice,
            requires_dj: s.requires_dj,
            subcommands: s.subcommands.iter().map(|c| (*c).to_owned()).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_49_top_level_commands_registered() {
        assert_eq!(ALL_COMMANDS.len(), 49);
        let mut music = 0;
        let mut cfg = 0;
        let mut pl = 0;
        let mut usr = 0;
        let mut adm = 0;
        let mut names = HashSet::new();

        for c in ALL_COMMANDS {
            assert!(names.insert(c.name), "Duplicate command name: {}", c.name);
            for a in c.aliases {
                assert!(names.insert(*a), "Duplicate alias: {a}");
            }
            match c.category {
                CommandCategory::Music => music += 1,
                CommandCategory::Configuration => cfg += 1,
                CommandCategory::Playlists => pl += 1,
                CommandCategory::User => usr += 1,
                CommandCategory::Administration => adm += 1,
            }
        }
        assert_eq!(music, 28);
        assert_eq!(cfg, 10);
        assert_eq!(pl, 1);
        assert_eq!(usr, 4);
        assert_eq!(adm, 6);
    }

    #[test]
    fn required_aliases_resolve() {
        for (alias, expected) in [
            ("p", "play"),
            ("s", "skip"),
            ("prev", "previous"),
            ("q", "queue"),
            ("np", "nowplaying"),
            ("vol", "volume"),
            ("bb", "bassboost"),
            ("nc", "nightcore"),
            ("j", "join"),
            ("connect", "join"),
            ("summon", "join"),
            ("dc", "leave"),
            ("save", "grab"),
            ("changeprefix", "setprefix"),
            ("set-prefix", "setprefix"),
            ("prefixset", "setprefix"),
            ("h", "help"),
            ("commands", "help"),
            ("botinfo", "botstats"),
            ("bi", "botstats"),
            ("status", "botstats"),
        ] {
            let spec = resolve_command(alias).expect(alias);
            assert_eq!(spec.name, expected);
        }
    }
}
