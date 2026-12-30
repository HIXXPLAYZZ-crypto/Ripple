"use client";

import { useEffect, useMemo, useState } from "react";
import { Search } from "lucide-react";
import { apiFetch } from "@/lib/api";
import type { CommandDoc } from "@/lib/types";

const CATEGORIES = ["All", "Music", "Configuration", "Playlists", "User", "Administration"];

export default function CommandsPage() {
  const [commands, setCommands] = useState<CommandDoc[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("All");

  useEffect(() => {
    apiFetch<CommandDoc[]>("/api/v1/commands")
      .then(setCommands)
      .catch((e) => setError(e instanceof Error ? e.message : "Could not load commands from API"))
      .finally(() => setLoading(false));
  }, []);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return commands.filter((c) => {
      if (category !== "All" && c.category !== category) return false;
      if (!q) return true;
      return (
        c.name.toLowerCase().includes(q) ||
        c.description.toLowerCase().includes(q) ||
        c.aliases.some((a) => a.toLowerCase().includes(q))
      );
    });
  }, [commands, query, category]);

  return (
    <div className="space-y-6">
      <div className="space-y-2">
        <h1 className="text-3xl font-bold text-white">Commands ({commands.length || 48})</h1>
        <p className="text-slate-300">Live searchable command documentation sourced directly from the Ripple Rust API.</p>
      </div>

      <div className="flex flex-col gap-3 sm:flex-row sm:items-center">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute left-3 top-2.5 h-4 w-4 text-slate-400" />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search commands, descriptions, or aliases..."
            className="w-full rounded-xl border border-sky-400/20 bg-navy-900 py-2 pl-9 pr-3 text-sm text-white placeholder-slate-500 focus:border-cyan-400 focus:outline-none"
          />
        </div>
        <div className="flex flex-wrap gap-1.5">
          {CATEGORIES.map((cat) => (
            <button
              key={cat}
              type="button"
              onClick={() => setCategory(cat)}
              className={`rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                category === cat
                  ? "bg-sky-500/20 text-cyan-300 ring-1 ring-cyan-400/40"
                  : "bg-navy-900 text-slate-400 hover:text-white"
              }`}
            >
              {cat}
            </button>
          ))}
        </div>
      </div>

      {loading && <div className="glass-panel rounded-2xl p-8 text-center text-sm text-slate-400">Loading commands from API…</div>}
      {error && (
        <div className="rounded-2xl border border-rose-500/30 bg-rose-500/10 p-6 text-sm text-rose-200">
          API unreachable: {error}. Start the Ripple API on port 4000 to view live command metadata.
        </div>
      )}

      {!loading && !error && (
        <div className="grid gap-4 md:grid-cols-2">
          {filtered.map((cmd) => (
            <div key={cmd.name} className="glass-panel rounded-2xl p-5">
              <div className="flex items-start justify-between gap-3">
                <div>
                  <h2 className="font-mono text-base font-semibold text-cyan-300">/{cmd.name}</h2>
                  <p className="mt-1 text-sm text-slate-300">{cmd.description}</p>
                </div>
                <span className="shrink-0 rounded-md bg-white/5 px-2 py-0.5 text-[11px] font-medium text-slate-300">
                  {cmd.category}
                </span>
              </div>
              <div className="mt-3 flex flex-wrap gap-2 font-mono text-[11px] text-slate-400">
                <span className="rounded bg-navy-950 px-2 py-0.5 text-sky-200">{cmd.usage}</span>
                {cmd.aliases.length > 0 && <span>Aliases: {cmd.aliases.join(", ")}</span>}
                <span>CD: {cmd.cooldown_secs}s</span>
              </div>
              {cmd.subcommands.length > 0 && (
                <p className="mt-2 text-xs text-slate-400">
                  Subcommands: <span className="font-mono text-slate-200">{cmd.subcommands.join(", ")}</span>
                </p>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
