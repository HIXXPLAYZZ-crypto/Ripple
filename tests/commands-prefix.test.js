import test from 'node:test';
import assert from 'node:assert/strict';
import { parsePrefixMessage } from '../src/commands/prefix.js';
import { ALL_COMMANDS, CommandCategory, commandBreakdown, resolveCommand } from '../src/commands/registry.js';

test('all 61 top-level commands registered with expected category counts and unique names/aliases', () => {
  assert.equal(ALL_COMMANDS.length, 61);
  const counts = {};
  const seen = new Set();
  for (const c of ALL_COMMANDS) {
    assert.ok(!seen.has(c.name), `Duplicate command ${c.name}`);
    seen.add(c.name);
    for (const a of c.aliases) {
      assert.ok(!seen.has(a), `Duplicate alias ${a}`);
      seen.add(a);
    }
    counts[c.category] = (counts[c.category] || 0) + 1;
  }
  assert.equal(counts[CommandCategory.MUSIC], 37);
  assert.equal(counts[CommandCategory.CONFIGURATION], 10);
  assert.equal(counts[CommandCategory.PLAYLISTS], 1);
  assert.equal(counts[CommandCategory.USER], 4);
  assert.equal(counts[CommandCategory.ADMINISTRATION], 9);

  const brk = commandBreakdown();
  assert.equal(brk.top_level, 61);
  assert.ok(brk.subcommands >= 17);
  assert.ok(brk.aliases >= 30);
});

test('all required aliases resolve including botstats aliases and preserved /stats', () => {
  const expected = [
    ['p', 'play'], ['s', 'skip'], ['prev', 'previous'], ['q', 'queue'],
    ['np', 'nowplaying'], ['vol', 'volume'], ['bb', 'bassboost'], ['nc', 'nightcore'],
    ['j', 'join'], ['connect', 'join'], ['summon', 'join'], ['dc', 'leave'],
    ['save', 'grab'], ['changeprefix', 'setprefix'], ['set-prefix', 'setprefix'],
    ['prefixset', 'setprefix'], ['h', 'help'], ['commands', 'help'],
    ['botinfo', 'botstats'], ['bi', 'botstats'], ['status', 'botstats'],
    ['stats', 'stats'], ['find', 'search'], ['fs', 'forceskip'], ['vs', 'voteskip'],
    ['dedupe', 'removedupes'], ['clearfilters', 'resetfilters'], ['cleanup', 'leavecleanup'],
    ['skipto', 'jump'], ['disconnect', 'leave'], ['plan', 'premium'],
  ];
  for (const [alias, name] of expected) {
    assert.equal(resolveCommand(alias)?.name, name, `Alias ${alias} should resolve to ${name}`);
  }
});

test('prefix parser handles mention, case-insensitive prefix, empty/no-prefix, and ignores normal chat & bots', () => {
  const botId = '123456789012345678';
  // Mention prefixes
  assert.equal(parsePrefixMessage({ content: `<@${botId}> play song`, botId })?.spec.name, 'play');
  assert.equal(parsePrefixMessage({ content: `<@!${botId}> skip`, botId })?.spec.name, 'skip');
  // Case-insensitive guild prefix
  const p = parsePrefixMessage({ content: 'R!P hello world', botId, guildPrefix: 'r!' });
  assert.equal(p?.spec.name, 'play');
  assert.equal(p?.argsText, 'hello world');
  // Reject unknown prefix
  assert.equal(parsePrefixMessage({ content: '?play song', botId, guildPrefix: '!' }), null);
  // Empty prefix enables no-prefix for recognized commands only
  assert.equal(parsePrefixMessage({ content: 'skip', botId, guildPrefix: '' })?.spec.name, 'skip');
  assert.equal(parsePrefixMessage({ content: 'hello everyone how are you', botId, guildPrefix: '' }), null);
  // Guild-wide & per-user no-prefix
  assert.equal(parsePrefixMessage({ content: 'np', botId, guildPrefix: '!', guildNoPrefix: true })?.spec.name, 'nowplaying');
  assert.equal(parsePrefixMessage({ content: 'q', botId, guildPrefix: '!', userNoPrefix: true })?.spec.name, 'queue');
  // Bots always ignored
  assert.equal(parsePrefixMessage({ content: '!play song', botId, guildPrefix: '!', isBotAuthor: true }), null);
});
