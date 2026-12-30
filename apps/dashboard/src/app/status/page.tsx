"use client";

import { useEffect, useState } from "react";
import { apiFetch } from "@/lib/api";
import type { PublicStatusResponse } from "@/lib/types";

export default function StatusPage() {
  const [status, setStatus] = useState<PublicStatusResponse | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const load = () =>
      apiFetch<PublicStatusResponse>("/api/v1/status")
        .then((s) => {
          setStatus(s);
          setError(null);
        })
        .catch((e) => setError(e instanceof Error ? e.message : "API unavailable"));
    load();
    const id = setInterval(load, 15_000);
    return () => clearInterval(id);
  }, []);

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-3xl font-bold text-white">Live Service Status</h1>
        <p className="text-slate-300">Real-time operational metrics from PostgreSQL, Redis, and Lavalink nodes.</p>
      </div>

      {error && (
        <div className="rounded-2xl border border-rose-500/30 bg-rose-500/10 p-6 text-sm text-rose-200">
          Unable to reach Ripple API for live status: {error}. No simulated fallback is shown for operational health.
        </div>
      )}

      {status && (
        <>
          <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
            <StatCard label="Overall Status" value={status.status.toUpperCase()} tone={status.status === "operational" ? "ok" : "warn"} />
            <StatCard label="Database" value={status.database_status} tone={status.database_status === "healthy" ? "ok" : "err"} />
            <StatCard label="Redis Cache" value={status.redis_status} tone={status.redis_status === "healthy" ? "ok" : "warn"} />
            <StatCard label="Active Players" value={String(status.active_players)} tone="info" />
          </div>

          <section className="glass-panel rounded-2xl p-6">
            <h2 className="mb-4 text-lg font-semibold text-white">Lavalink Audio Nodes</h2>
            {status.nodes.length === 0 ? (
              <p className="text-sm text-slate-400">No Lavalink nodes reported.</p>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-sm">
                  <thead className="border-b border-white/10 text-xs uppercase text-slate-400">
                    <tr>
                      <th className="py-2 pr-4">Node</th>
                      <th className="py-2 pr-4">Region</th>
                      <th className="py-2 pr-4">Health</th>
                      <th className="py-2 pr-4">Latency</th>
                      <th className="py-2 pr-4">Players</th>
                      <th className="py-2 pr-4">CPU</th>
                      <th className="py-2">Circuit</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-white/5 text-slate-200">
                    {status.nodes.map((n) => (
                      <tr key={n.name}>
                        <td className="py-3 pr-4 font-mono">{n.name}</td>
                        <td className="py-3 pr-4">{n.region}</td>
                        <td className="py-3 pr-4">{n.healthy ? "Healthy" : "Down"}</td>
                        <td className="py-3 pr-4 font-mono">{n.latency_ms} ms</td>
                        <td className="py-3 pr-4 font-mono">{n.active_players}/{n.total_players}</td>
                        <td className="py-3 pr-4 font-mono">{(n.cpu_load * 100).toFixed(1)}%</td>
                        <td className="py-3 font-mono">{n.circuit_state}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      )}
    </div>
  );
}

function StatCard({ label, value, tone }: { label: string; value: string; tone: "ok" | "warn" | "err" | "info" }) {
  const color =
    tone === "ok" ? "text-emerald-300" : tone === "warn" ? "text-amber-300" : tone === "err" ? "text-rose-300" : "text-cyan-300";
  return (
    <div className="glass-panel rounded-2xl p-5">
      <p className="text-xs uppercase tracking-wider text-slate-400">{label}</p>
      <p className={`mt-2 text-2xl font-bold ${color}`}>{value}</p>
    </div>
  );
}
