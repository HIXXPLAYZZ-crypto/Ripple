/**
 * Discord.js client factory configured with minimal required gateway intents,
 * bounded cache limits, periodic sweepers, and Lavalink voice sender hook.
 */

import { Client, GatewayIntentBits, Options, Partials } from 'discord.js';
import { registerDiscordEvents } from '../events/index.js';
import { attachPanelSync } from '../services/panelSync.js';

export function createDiscordClient(core) {
  const client = new Client({
    intents: [
      GatewayIntentBits.Guilds,
      GatewayIntentBits.GuildVoiceStates,
      GatewayIntentBits.GuildMessages,
      GatewayIntentBits.MessageContent,
      GatewayIntentBits.GuildMessageReactions,
    ],
    partials: [Partials.Channel],
    makeCache: Options.cacheWithLimits({
      MessageManager: 50,
      PresenceManager: 0,
      ReactionManager: 25,
      GuildMemberManager: 200,
    }),
    sweepers: {
      messages: {
        interval: 300,
        lifetime: 600,
      },
    },
  });

  // Wire voice state updates (OP 4) for Lavalink
  core.voiceSender = (guildId, channelId) => {
    const guild = client.guilds.cache.get(String(guildId));
    if (!guild?.shard) return;
    guild.shard.send({
      op: 4,
      d: {
        guild_id: String(guildId),
        channel_id: channelId ? String(channelId) : null,
        self_mute: false,
        self_deaf: true,
      },
    });
  };

  attachPanelSync(client, core);
  registerDiscordEvents(client, core);
  return client;
}
