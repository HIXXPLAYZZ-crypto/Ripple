"use client";

import { useEffect, useState } from "react";
import Link from "next/link";
import { apiFetch, API_URL } from "@/lib/api";
import type { UserDto } from "@/lib/types";
import { Library, Server, ShieldAlert, ArrowRight } from "lucide-react";

export default function DashboardHomePage() {
  const [user, setUser] = useState<UserDto | null>(null);
  const [guildInput, setGuildInput] = useState("");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    apiFetch<UserDto>("/api/v1/auth/me")
      .then(setUser)
      .catch(() => setError("Sign in with Discord to manage your servers, playlists, and real-time player."));
  }, []);

  if (error) {
    return (
      <div className="mx-auto max-w-xl glass-panel space-y-5 rounded-2xl p-8 text-center">
        <Server className="mx-auto h-10 w-10 text-cyan-400" />
        <h1 className="text-2xl font-bold text-white">Ripple Dashboard</h1>
        <p className="text-sm text-slate-300">{error}</p>
        <a
          href={`${API_URL}/api/v1/auth/login`}
          className="inline-flex items-center gap-2 rounded-xl bg-gradient-to-r from-sky-500 to-cyan-400 px-5 py-2.5 text-sm font-semibold text-navy-950"
        >
          Login with Discord <ArrowRight className="h-4 w-4" />
        </a>
      </div>
    );
  }

  return (
    <div className="space-y-8">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold text-white">
            Welcome{user ? `, ${user.global_name || user.username}` : ""}
          </h1>
          <p className="text-slate-300">Select a Discord server to configure settings or control live playback.</p>
        </div>
        <div className="flex gap-2">
          <Link href="/dashboard/library" className="inline-flex items-center gap-2 rounded-xl border border-sky-400/25 bg-white/5 px-4 py-2 text-sm text-white hover:bg-white/10">
            <Library className="h-4 w-4 text-cyan-400" /> My Library
          </Link>
          {user?.is_developer && (
            <Link href="/admin" className="inline-flex items-center gap-2 rounded-xl border border-amber-400/30 bg-amber-500/10 px-4 py-2 text-sm text-amber-200 hover:bg-amber-500/20">
              <ShieldAlert className="h-4 w-4" /> Admin
            </Link>
          )}
        </div>
      </div>

      <section className="glass-panel space-y-4 rounded-2xl p-6">
        <h2 className="text-lg font-semibold text-white">Open Server by ID</h2>
        <form
          className="flex flex-col gap-3 sm:flex-row"
          onSubmit={(e) => {
            e.preventDefault();
            if (/^\d{15,22}$/.test(guildInput.trim())) {
              window.location.href = `/dashboard/servers/${guildInput.trim()}`;
            }
          }}
        >
          <input
            type="text"
            value={guildInput}
            onChange={(e) => setGuildInput(e.target.value)}
            placeholder="Enter Discord Server (Guild) ID"
            className="flex-1 rounded-xl border border-sky-400/20 bg-navy-900 px-3.5 py-2 text-sm text-white placeholder-slate-500 focus:border-cyan-400 focus:outline-none"
          />
          <button
            type="submit"
            className="rounded-xl bg-sky-500 px-5 py-2 text-sm font-semibold text-navy-950 hover:bg-cyan-400"
          >
            Manage Server
          </button>
        </form>
      </section>
    </div>
  );
}
