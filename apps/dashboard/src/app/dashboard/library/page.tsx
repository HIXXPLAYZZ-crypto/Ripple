"use client";

import { useEffect, useState } from "react";
import { apiFetch, formatDuration } from "@/lib/api";
import type { FavoriteTrackDto, ListeningHistoryDto, PlaylistDto, UserStatsDto } from "@/lib/types";

export default function LibraryPage() {
  const [playlists, setPlaylists] = useState<PlaylistDto[]>([]);
  const [favorites, setFavorites] = useState<FavoriteTrackDto[]>([]);
  const [history, setHistory] = useState<ListeningHistoryDto[]>([]);
  const [stats, setStats] = useState<UserStatsDto | null>(null);
  const [newPl, setNewPl] = useState("");
  const [error, setError] = useState<string | null>(null);

  const load = () => {
    Promise.all([
      apiFetch<PlaylistDto[]>("/api/v1/playlists"),
      apiFetch<{ items: FavoriteTrackDto[] }>("/api/v1/favorites"),
      apiFetch<{ items: ListeningHistoryDto[] }>("/api/v1/history"),
      apiFetch<UserStatsDto>("/api/v1/stats"),
    ])
      .then(([p, f, h, s]) => {
        setPlaylists(p);
        setFavorites(f.items);
        setHistory(h.items);
        setStats(s);
      })
      .catch((e) => setError(e instanceof Error ? e.message : "Sign in to view your library"));
  };

  useEffect(load, []);

  const createPlaylist = async () => {
    if (!newPl.trim()) return;
    await apiFetch("/api/v1/playlists", {
      method: "POST",
      body: JSON.stringify({ name: newPl.trim() }),
    });
    setNewPl("");
    load();
  };

  return (
    <div className="space-y-8">
      <h1 className="text-3xl font-bold text-white">Your Library</h1>
      {error && <div className="rounded-xl border border-amber-400/30 bg-amber-500/10 p-4 text-sm text-amber-200">{error}</div>}

      {stats && (
        <div className="grid gap-4 sm:grid-cols-3">
          <div className="glass-panel rounded-2xl p-5">
            <p className="text-xs uppercase text-slate-400">Tracks Played</p>
            <p className="mt-1 text-2xl font-bold text-cyan-300">{stats.total_tracks_played}</p>
          </div>
          <div className="glass-panel rounded-2xl p-5">
            <p className="text-xs uppercase text-slate-400">Listening Time</p>
            <p className="mt-1 text-2xl font-bold text-cyan-300">{formatDuration(stats.total_listen_time_ms)}</p>
          </div>
          <div className="glass-panel rounded-2xl p-5">
            <p className="text-xs uppercase text-slate-400">Saved Favorites</p>
            <p className="mt-1 text-2xl font-bold text-cyan-300">{stats.favorite_count}</p>
          </div>
        </div>
      )}

      <section className="glass-panel space-y-4 rounded-2xl p-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-lg font-semibold text-white">Playlists ({playlists.length})</h2>
          <div className="flex gap-2">
            <input
              value={newPl}
              onChange={(e) => setNewPl(e.target.value)}
              placeholder="New playlist name"
              className="rounded-lg border border-sky-400/20 bg-navy-900 px-3 py-1.5 text-sm text-white"
            />
            <button
              type="button"
              onClick={createPlaylist}
              className="rounded-lg bg-sky-500 px-3.5 py-1.5 text-sm font-semibold text-navy-950"
            >
              Create
            </button>
          </div>
        </div>
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {playlists.map((p) => (
            <div key={p.id} className="rounded-xl bg-navy-900/75 p-4">
              <p className="font-semibold text-white">{p.name}</p>
              <p className="text-xs text-slate-400">{p.track_count} track(s)</p>
            </div>
          ))}
        </div>
      </section>

      <div className="grid gap-6 lg:grid-cols-2">
        <section className="glass-panel space-y-3 rounded-2xl p-6">
          <h2 className="text-lg font-semibold text-white">Favorites ({favorites.length})</h2>
          <ul className="space-y-2 text-sm">
            {favorites.map((f) => (
              <li key={f.id} className="flex justify-between rounded-lg bg-navy-900/75 p-3">
                <span className="truncate text-white">{f.title} — <span className="text-slate-400">{f.author}</span></span>
                <span className="font-mono text-xs text-slate-400">{formatDuration(f.length_ms)}</span>
              </li>
            ))}
          </ul>
        </section>

        <section className="glass-panel space-y-3 rounded-2xl p-6">
          <h2 className="text-lg font-semibold text-white">Recent History ({history.length})</h2>
          <ul className="space-y-2 text-sm">
            {history.map((h) => (
              <li key={h.id} className="flex justify-between rounded-lg bg-navy-900/75 p-3">
                <span className="truncate text-white">{h.title} — <span className="text-slate-400">{h.author}</span></span>
                <span className="font-mono text-xs text-slate-400">{h.source}</span>
              </li>
            ))}
          </ul>
        </section>
      </div>
    </div>
  );
}
