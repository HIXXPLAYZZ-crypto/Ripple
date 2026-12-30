/**
 * Prefix, mention, empty-prefix, and no-prefix message parser.
 *
 * Precedence:
 * 1. Bot mention prefixes: `<@BOT_ID>` or `<@!BOT_ID>`
 * 2. Configured guild prefix (case-insensitive); falls back to `defaultPrefix`
 *    ONLY when `guildPrefix === null` / `undefined`. Intentionally empty `""`
 *    prefix activates no-prefix mode.
 * 3. No-prefix mode (guild-wide, authorized user, or empty/`"none"` prefix):
 *    executes ONLY recognized command names/aliases; ignores normal chat.
 */

import { resolveCommand } from './registry.js';

export function parsePrefixMessage({
  content,
  botId,
  guildPrefix = null,
  defaultPrefix = '!',
  guildNoPrefix = false,
  userNoPrefix = false,
  isBotAuthor = false,
}) {
  if (isBotAuthor || typeof content !== 'string') return null;
  const trimmed = content.trim();
  if (!trimmed) return null;

  // 1. Bot mention prefixes
  const mentionA = `<@${botId}>`;
  const mentionB = `<@!${botId}>`;
  for (const mention of [mentionA, mentionB]) {
    if (trimmed.startsWith(mention)) {
      const rest = trimmed.slice(mention.length).trim();
      return extractCommand(rest, 'mention');
    }
  }

  // Resolve effective guild prefix without injecting extra global fallbacks
  const hasGuildOverride = guildPrefix !== null && guildPrefix !== undefined;
  const effectivePrefix = hasGuildOverride ? String(guildPrefix) : String(defaultPrefix ?? '!');
  const isEmptyPrefix =
    effectivePrefix === '' || effectivePrefix.toLowerCase() === 'none';

  // 2. Configured guild prefix (case-insensitive)
  if (!isEmptyPrefix) {
    const lowerContent = trimmed.toLowerCase();
    const lowerPrefix = effectivePrefix.toLowerCase();
    if (lowerContent.startsWith(lowerPrefix)) {
      const rest = trimmed.slice(effectivePrefix.length).trim();
      return extractCommand(rest, 'prefix');
    }
  }

  // 3. No-prefix mode (only recognized commands/aliases)
  if (isEmptyPrefix || guildNoPrefix || userNoPrefix) {
    return extractCommand(trimmed, 'no_prefix');
  }

  return null;
}

function extractCommand(rest, matchKind) {
  if (!rest) return null;
  const firstSpace = rest.search(/\s/);
  const rawName = firstSpace === -1 ? rest : rest.slice(0, firstSpace);
  const argsText = firstSpace === -1 ? '' : rest.slice(firstSpace + 1).trim();
  const spec = resolveCommand(rawName);
  if (!spec) return null;
  const args = argsText ? argsText.split(/\s+/).filter(Boolean) : [];
  return { spec, commandName: rawName.toLowerCase(), args, argsText, matchKind };
}
