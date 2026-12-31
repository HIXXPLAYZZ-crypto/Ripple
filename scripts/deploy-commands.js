/**
 * Dedicated slash command deployment script (`npm run deploy-commands`).
 * Registers guild-scoped commands in development (DISCORD_TEST_GUILD_ID),
 * or global commands when passed `--global`.
 */

import { REST, Routes, SlashCommandBuilder } from 'discord.js';
import { loadConfig } from '../src/config/index.js';
import { ALL_COMMANDS } from '../src/commands/registry.js';

const isGlobal = process.argv.includes('--global');
const config = loadConfig(process.env, 'bot');

function buildSlashPayload() {
  return ALL_COMMANDS.map((spec) => {
    const builder = new SlashCommandBuilder()
      .setName(spec.name)
      .setDescription(spec.description.slice(0, 100));

    if (spec.subcommands.length > 0 && spec.name !== 'prefix' && spec.name !== 'noprefix') {
      if (spec.name === 'botstats') {
        builder.addSubcommand((sc) => sc.setName('overview').setDescription('Show main Ripple bot statistics overview'));
      }
      for (const sub of spec.subcommands) {
        builder.addSubcommand((sc) => {
          sc.setName(sub).setDescription(`${spec.name} ${sub}`.slice(0, 100));
          if (spec.name === 'playlist') {
            sc.addStringOption((o) => o.setName('name').setDescription('Playlist name').setRequired(sub !== 'view'));
            if (sub === 'add') sc.addStringOption((o) => o.setName('query').setDescription('Song query or URL'));
            if (sub === 'remove') sc.addIntegerOption((o) => o.setName('index').setDescription('Track position').setRequired(true));
          } else if (spec.name === 'panel' && sub === 'move') {
            sc.addChannelOption((o) => o.setName('channel').setDescription('Target channel').setRequired(true));
          }
          return sc;
        });
      }
    } else if (spec.name === 'prefix') {
      builder.addSubcommand((sc) => sc.setName('view').setDescription('View current prefix'));
      builder.addSubcommand((sc) =>
        sc
          .setName('set')
          .setDescription('Set new prefix')
          .addStringOption((o) => o.setName('value').setDescription('New prefix or none').setRequired(true)),
      );
      builder.addSubcommand((sc) => sc.setName('reset').setDescription('Reset to default prefix'));
    } else if (spec.name === 'play' || spec.name === 'lyrics' || spec.name === 'search') {
      builder.addStringOption((o) => o.setName('query').setDescription('Song title or URL').setRequired(spec.name !== 'lyrics'));
    } else if (spec.name === 'speed' || spec.name === 'pitch') {
      builder.addStringOption((o) => o.setName('value').setDescription('Multiplier between 0.5 and 2.0 (e.g. 1.25)').setRequired(true));
    } else if (spec.name === 'volume' || spec.name === 'defaultvolume') {
      builder.addIntegerOption((o) => o.setName('volume').setDescription('Volume 0-150').setMinValue(0).setMaxValue(150).setRequired(spec.name === 'defaultvolume'));
    } else if (spec.name === 'seek' || spec.name === 'forward' || spec.name === 'rewind') {
      builder.addStringOption((o) => o.setName('time').setDescription('Duration (e.g. 1:30, 30s)').setRequired(spec.name === 'seek'));
    } else if (spec.name === 'remove' || spec.name === 'jump') {
      builder.addIntegerOption((o) => o.setName('index').setDescription('Queue position').setMinValue(1).setRequired(true));
    } else if (spec.name === 'move' || spec.name === 'swap') {
      builder.addIntegerOption((o) => o.setName('index').setDescription(spec.name === 'swap' ? 'First position' : 'From position').setMinValue(1).setRequired(true));
      builder.addStringOption((o) => o.setName('value').setDescription(spec.name === 'swap' ? 'Second position' : 'To position').setRequired(true));
    } else if (spec.name === 'filter') {
      builder.addStringOption((o) => o.setName('preset').setDescription('DSP filter preset').setRequired(true));
    } else if (spec.name === 'setprefix') {
      builder.addStringOption((o) => o.setName('value').setDescription('New prefix (max 5 chars or none)').setRequired(true));
    } else if (spec.name === 'noprefix') {
      builder.addSubcommand((sc) =>
        sc
          .setName('user')
          .setDescription('Enable or disable global no-prefix for a user (dev only)')
          .addUserOption((o) => o.setName('user').setDescription('Target user').setRequired(true))
          .addStringOption((o) => o.setName('state').setDescription('on or off').addChoices({ name: 'on', value: 'on' }, { name: 'off', value: 'off' })),
      );
      builder.addSubcommand((sc) =>
        sc
          .setName('guild')
          .setDescription('Enable or disable guild-wide no-prefix mode')
          .addStringOption((o) => o.setName('state').setDescription('on or off').addChoices({ name: 'on', value: 'on' }, { name: 'off', value: 'off' })),
      );
      builder.addSubcommand((sc) => sc.setName('list').setDescription('List authorized global no-prefix users (dev only)'));
    } else if (spec.name === 'loop' || spec.name === 'autoplay' || spec.name === '247') {
      builder.addStringOption((o) => o.setName('mode').setDescription('Mode or on/off'));
    } else if (spec.name === 'queue' || spec.name === 'favorites' || spec.name === 'history') {
      builder.addIntegerOption((o) => o.setName('page').setDescription('Page number').setMinValue(1));
    } else if (spec.name === 'help') {
      builder.addStringOption((o) => o.setName('command').setDescription('Command name'));
    } else if (spec.name === 'djrole') {
      builder.addStringOption((o) => o.setName('mode').setDescription('add, remove, or list').setRequired(true));
      builder.addRoleOption((o) => o.setName('role').setDescription('Role'));
    } else if (spec.name === 'allowedchannels') {
      builder.addStringOption((o) => o.setName('mode').setDescription('add, remove, clear, or list').setRequired(true));
      builder.addChannelOption((o) => o.setName('channel').setDescription('Channel'));
    } else if (spec.name === 'maintenance') {
      builder.addStringOption((o) => o.setName('state').setDescription('on or off').setRequired(true));
      builder.addStringOption((o) => o.setName('reason').setDescription('Maintenance reason'));
    } else if (spec.name === 'blacklist') {
      builder.addStringOption((o) => o.setName('mode').setDescription('add or remove').setRequired(true));
      builder.addStringOption((o) => o.setName('value').setDescription('user or guild').setRequired(true));
      builder.addStringOption((o) => o.setName('arg').setDescription('Target ID').setRequired(true));
      builder.addStringOption((o) => o.setName('reason').setDescription('Reason'));
    } else if (spec.name === 'permissions') {
      builder.addStringOption((o) => o.setName('mode').setDescription('list, allow, or deny').setRequired(true));
      builder.addStringOption((o) => o.setName('command').setDescription('Command name'));
      builder.addStringOption((o) => o.setName('value').setDescription('Role/user ID'));
    }

    return builder.toJSON();
  });
}

const rest = new REST({ version: '10' }).setToken(config.discord.token.expose());
const body = buildSlashPayload();

if (!isGlobal && config.discord.testGuildId) {
  await rest.put(Routes.applicationGuildCommands(config.discord.clientId, config.discord.testGuildId), { body });
  console.log(`Deployed ${body.length} guild-scoped commands to ${config.discord.testGuildId}.`);
} else {
  await rest.put(Routes.applicationCommands(config.discord.clientId), { body });
  console.log(`Deployed ${body.length} global commands.`);
}
