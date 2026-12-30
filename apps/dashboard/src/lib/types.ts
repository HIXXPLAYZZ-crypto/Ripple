export interface CommandDoc {
  name: string;
  description: string;
  category: string;
  aliases: string[];
  usage: string;
  examples: string[];
  permission: string;
  cooldown_secs: number;
  requires_voice: boolean;
  requires_dj: boolean;
  subcommands: string[];
}

export interface NodeStatusSnapshot {
  name: string;
  host: string;
  port: number;
  secure: boolean;
  region: string;
  healthy: boolean;
  latency_ms: number;
  active_players: number;
  total_players: number;
  cpu_load: number;
  memory_used_mb: number;
  memory_allocated_mb: number;
  circuit_state: string;
  score: number;
  last_checked_at: string;
}

export interface PublicStatusResponse {
  status: string;
  uptime_secs: number;
  active_guilds: number;
  active_players: number;
  database_status: string;
  redis_status: string;
  maintenance_mode: boolean;
  nodes: NodeStatusSnapshot[];
  updated_at: string;
}

export interface TrackInfo {
  entry_id: string;
  encoded: string;
  identifier: string;
  title: string;
  author: string;
  length_ms: number;
  is_stream: boolean;
  is_seekable: boolean;
  uri?: string;
  artwork_url?: string;
  source: string;
  requester_id: string;
  requester_name: string;
  added_at: string;
}

export interface PlayerSnapshot {
  guild_id: string;
  revision: number;
  fencing_token: number;
  node_name: string;
  connected: boolean;
  voice_channel_id?: string | null;
  text_channel_id?: string | null;
  playing: boolean;
  paused: boolean;
  position_ms: number;
  volume: number;
  loop_mode: "off" | "track" | "queue";
  autoplay: boolean;
  stay_247: boolean;
  current?: TrackInfo | null;
  queue: TrackInfo[];
  history_size: number;
  filters: {
    presets: string[];
    voice_effects: { pitch: number; speed: number; rate: number };
  };
  updated_at: string;
}

export interface GuildConfigDto {
  guild_id: string;
  prefix: string | null;
  no_prefix_enabled: boolean;
  default_volume: number;
  autoplay_enabled: boolean;
  stay_247: boolean;
  dj_mode: boolean;
  vote_skip_enabled: boolean;
  vote_skip_ratio: number;
  music_channel_id: string | null;
  allowed_channel_ids: string[];
  dj_role_ids: string[];
  max_queue_size: number;
  updated_at: string;
}

export interface PlaylistDto {
  id: string;
  owner_id: string;
  name: string;
  description: string | null;
  is_public: boolean;
  share_code: string | null;
  track_count: number;
  created_at: string;
  updated_at: string;
}

export interface FavoriteTrackDto {
  id: string;
  track_identifier: string;
  title: string;
  author: string;
  length_ms: number;
  uri: string | null;
  artwork_url: string | null;
  source: string;
  created_at: string;
}

export interface ListeningHistoryDto {
  id: string;
  guild_id: string;
  track_identifier: string;
  title: string;
  author: string;
  length_ms: number;
  source: string;
  played_at: string;
}

export interface UserStatsDto {
  total_tracks_played: number;
  total_listen_time_ms: number;
  favorite_count: number;
  playlist_count: number;
  top_artists: { artist: string; play_count: number }[];
}

export interface AuditLogDto {
  id: string;
  guild_id: string | null;
  actor_id: string;
  action: string;
  source: string;
  target: string | null;
  metadata: Record<string, unknown>;
  created_at: string;
}

export interface UserDto {
  id: string;
  username: string;
  global_name: string | null;
  avatar: string | null;
  is_developer: boolean;
  created_at: string;
}
