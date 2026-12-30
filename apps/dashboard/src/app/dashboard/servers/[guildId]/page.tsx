"use client";

import { use, useEffect, useState } from "react";
import Link from "next/link";
import { apiFetch } from "@/lib/api";
import type { AuditLogDto, GuildConfigDto } from "@/lib/types";
import { Play, Save } from "lucide-react";

export default function ServerSettingsPage({
  params,
}: {
  params: Promise<{ guildId: string }>;
}) {
  const { guildId } = use(params);
  const [cfg, setCfg] = useState<GuildConfigDto | null>(null);
  const [logs, setLogs] = useState<AuditLogDto[]>([]);
  const [prefix, setPrefix] = useState("");
  const [volume, setVolume] = useState(80);
  const [djRoles, setDjRoles] = useState("");
  const [channels, setChannels] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    apiFetch<GuildConfigDto>(`/api/v1/guilds/${guildId}/config`)
      .then((c) => {
        setCfg(c);
        setPrefix(c.prefix ?? "");
        setVolume(c.default_volume);
        setDjRoles(c.dj_role_ids.join(", "));
        setChannels(c.allowed_channel_ids.join(", "));
      })
      .catch((e) => setError(e instanceof Error ? e.message : "Failed to load guild config"));

    apiFetch<AuditLogDto[]>(`/api/v1/guilds/${guildId}/audit-logs`)
      .then(setLogs)
      .catch(() => {});
  }, [guildId]);

  const save = async () => {
    setNotice(null);
    setError(null);
    try {
      const updated = await apiFetch<GuildConfigDto>(`/api/v1/guilds/${guildId}/config`, {
        method: "PATCH",
        body: JSON.stringify({
          prefix: prefix.trim(),
          default_volume: volume,
          autoplay_enabled: cfg?.autoplay_enabled,
          stay_247: cfg?.stay_247,
          dj_mode: cfg?.dj_mode,
          vote_skip_enabled: cfg?.vote_skip_enabled,
          no_prefix_enabled: cfg?.no_prefix_enabled,
          dj_role_ids: djRoles.split(",").map((s) => s.trim()).filter(Boolean),
          allowed_channel_ids: channels.split(",").map((s) => s.trim()).filter(Boolean),
        }),
      });
      setCfg(updated);
      setNotice("Settings persisted and distributed caches invalidated.");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Save failed");
    }
  };

  return (
    <div className="space-y-8">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold text-white">Server Configuration</h1>
          <p className="font-mono text-xs text-slate-400">Guild ID: {guildId}</p>
        </div>
        <Link
          href={`/dashboard/servers/${guildId}/player`}
          className="inline-flex items-center gap-2 rounded-xl bg-gradient-to-r from-sky-500 to-cyan-400 px-4 py-2 text-sm font-semibold text-navy-950"
        >
          <Play className="h-4 w-4" /> Open Live Player
        </Link>
      </div>

      {error && <div className="rounded-xl border border-rose-500/30 bg-rose-500/10 p-4 text-sm text-rose-200">{error}</div>}
      {notice && <div className="rounded-xl border border-emerald-500/30 bg-emerald-500/10 p-4 text-sm text-emerald-200">{notice}</div>}

      {cfg && (
        <div className="grid gap-6 lg:grid-cols-2">
          <section className="glass-panel space-y-4 rounded-2xl p-6">
            <h2 className="text-lg font-semibold text-white">Core Settings</h2>
            <label className="block space-y-1 text-sm">
              <span className="text-slate-300">Prefix (max 5 chars, empty = no-prefix)</span>
              <input
                value={prefix}
                onChange={(e) => setPrefix(e.target.value)}
                maxLength={5}
                className="w-full rounded-lg border border-sky-400/20 bg-navy-900 px-3 py-2 font-mono text-white"
              />
            </label>
            <label className="block space-y-1 text-sm">
              <span className="text-slate-300">Default Volume ({volume}%)</span>
              <input
                type="range"
                min={0}
                max={150}
                value={volume}
                onChange={(e) => setVolume(Number(e.target.value))}
                className="w-full accent-cyan-400"
              />
            </label>
            <label className="block space-y-1 text-sm">
              <span className="text-slate-300">DJ Role IDs (comma-separated)</span>
              <input
                value={djRoles}
                onChange={(e) => setDjRoles(e.target.value)}
                className="w-full rounded-lg border border-sky-400/20 bg-navy-900 px-3 py-2 font-mono text-white"
              />
            </label>
            <label className="block space-y-1 text-sm">
              <span className="text-slate-300">Allowed Channel IDs (comma-separated)</span>
              <input
                value={channels}
                onChange={(e) => setChannels(e.target.value)}
                className="w-full rounded-lg border border-sky-400/20 bg-navy-900 px-3 py-2 font-mono text-white"
              />
            </label>
            <div className="grid grid-cols-2 gap-3 pt-2 text-sm">
              {(
                [
                  ["no_prefix_enabled", "Guild No-Prefix"],
                  ["autoplay_enabled", "Autoplay"],
                  ["stay_247", "24/7 Mode"],
                  ["dj_mode", "DJ Mode"],
                  ["vote_skip_enabled", "Vote Skip"],
                ] as const
              ).map(([key, label]) => (
                <label key={key} className="flex items-center gap-2 rounded-lg bg-navy-900/70 px-3 py-2 text-slate-200">
                  <input
                    type="checkbox"
                    checked={Boolean(cfg[key])}
                    onChange={(e) => setCfg({ ...cfg, [key]: e.target.checked })}
                    className="accent-cyan-400"
                  />
                  {label}
                </label>
              ))}
            </div>
            <button
              type="button"
              onClick={save}
              className="inline-flex items-center gap-2 rounded-xl bg-sky-500 px-4 py-2 text-sm font-semibold text-navy-950 hover:bg-cyan-400"
            >
              <Save className="h-4 w-4" /> Save Changes
            </button>
          </section>

          <section className="glass-panel space-y-4 rounded-2xl p-6">
            <h2 className="text-lg font-semibold text-white">Recent Audit Logs</h2>
            {logs.length === 0 ? (
              <p className="text-sm text-slate-400">No audit logs recorded yet.</p>
            ) : (
              <ul className="space-y-2 text-xs">
                {logs.slice(0, 15).map((l) => (
                  <li key={l.id} className="rounded-lg bg-navy-900/70 p-3">
                    <div className="flex justify-between font-mono text-cyan-300">
                      <span>{l.action}</span>
                      <span className="text-slate-500">{l.source}</span>
                    </div>
                    <p className="mt-1 text-slate-400">Actor: {l.actor_id}</p>
                  </li>
                ))}
              </ul>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
