//! Prefix, bot-mention, and no-prefix message parsing with strict precedence rules:
//! 1. Bot mention prefixes (`<@BOT_ID>` or `<@!BOT_ID>`)
//! 2. Configured guild prefix (case-insensitive; falls back to `DISCORD_DEFAULT_PREFIX`
//!    only when no configuration exists; respects intentionally empty prefix `""`)
//! 3. No-prefix mode (guild-wide, explicitly authorized users, or empty/`"none"` prefix)
//!    executing ONLY recognized command names or aliases.

use crate::registry::resolve_command;
use ripple_types::CommandSpec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrefixMatchKind {
    Mention,
    GuildPrefix,
    NoPrefix,
}

#[derive(Clone, Debug)]
pub struct ParsedInvocation<'a> {
    pub kind: PrefixMatchKind,
    pub spec: &'static CommandSpec,
    pub raw_trigger: &'a str,
    pub args: Vec<&'a str>,
    pub raw_args: &'a str,
}

/// Parse an incoming message according to Ripple's prefix & no-prefix rules.
pub fn parse_message_command<'a>(
    content: &'a str,
    bot_id: u64,
    configured_prefix: Option<&str>,
    default_prefix: &str,
    guild_no_prefix_enabled: bool,
    user_no_prefix_authorized: bool,
) -> Option<ParsedInvocation<'a>> {
    let trimmed = content.trim_start();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Mention prefixes: <@BOT_ID> or <@!BOT_ID>
    let mention_plain = format!("<@{bot_id}>");
    let mention_nick = format!("<@!{bot_id}>");
    if let Some(rest) = trimmed
        .strip_prefix(&mention_nick)
        .or_else(|| trimmed.strip_prefix(&mention_plain))
    {
        return parse_command_tail(rest, PrefixMatchKind::Mention);
    }

    // 2. Configured prefix (None => fall back to default_prefix; Some("") => intentionally empty!)
    let effective_prefix = configured_prefix.unwrap_or(default_prefix);
    if !effective_prefix.is_empty() {
        // Case-insensitive UTF-8 safe prefix check
        let p_chars = effective_prefix.chars().count();
        let prefix_candidate: String = trimmed.chars().take(p_chars).collect();
        if prefix_candidate.eq_ignore_ascii_case(effective_prefix) {
            let byte_len = prefix_candidate.len();
            let rest = &trimmed[byte_len..];
            return parse_command_tail(rest, PrefixMatchKind::GuildPrefix);
        }
    }

    // 3. No-prefix mode: enabled guild-wide, authorized user, or intentionally empty prefix
    let allow_no_prefix = guild_no_prefix_enabled
        || user_no_prefix_authorized
        || matches!(configured_prefix, Some(""));
    if allow_no_prefix {
        return parse_command_tail(trimmed, PrefixMatchKind::NoPrefix);
    }

    None
}

fn parse_command_tail(tail: &str, kind: PrefixMatchKind) -> Option<ParsedInvocation<'_>> {
    let clean = tail.trim_start();
    if clean.is_empty() {
        return None;
    }
    let (trigger, rest) = match clean.find(char::is_whitespace) {
        Some(idx) => (&clean[..idx], clean[idx..].trim_start()),
        None => (clean, ""),
    };
    let spec = resolve_command(trigger)?;
    let args: Vec<&str> = if rest.is_empty() {
        Vec::new()
    } else {
        rest.split_whitespace().collect()
    };
    Some(ParsedInvocation {
        kind,
        spec,
        raw_trigger: trigger,
        args,
        raw_args: rest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_guild_prefix_and_no_extra_fallback() {
        // Custom guild prefix "R!" matches "r!play hello"
        let p = parse_message_command("r!play hello world", 999, Some("R!"), "!", false, false)
            .unwrap();
        assert_eq!(p.kind, PrefixMatchKind::GuildPrefix);
        assert_eq!(p.spec.name, "play");
        assert_eq!(p.raw_args, "hello world");

        // Old default prefix "!" must NOT work when custom prefix "R!" is configured
        assert!(parse_message_command("!play hi", 999, Some("R!"), "!", false, false).is_none());
    }

    #[test]
    fn mention_prefixes_always_work() {
        for m in ["<@12345> ping", "<@!12345>   np"] {
            let p = parse_message_command(m, 12345, Some("?"), "!", false, false).unwrap();
            assert_eq!(p.kind, PrefixMatchKind::Mention);
        }
    }

    #[test]
    fn empty_prefix_and_no_prefix_ignore_normal_chat() {
        let p = parse_message_command("skip", 123, Some(""), "!", false, false).unwrap();
        assert_eq!(p.kind, PrefixMatchKind::NoPrefix);
        assert_eq!(p.spec.name, "skip");

        assert!(parse_message_command(
            "hello everyone how are you",
            123,
            Some(""),
            "!",
            false,
            false
        )
        .is_none());
        // Unauthorized user cannot trigger no-prefix when prefix is "!"
        assert!(parse_message_command("skip", 123, Some("!"), "!", false, false).is_none());
        // Authorized user CAN trigger no-prefix
        assert!(parse_message_command("skip", 123, Some("!"), "!", false, true).is_some());
    }
}
