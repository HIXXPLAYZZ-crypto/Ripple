"use client";

import { useEffect, useState } from "react";
import { apiFetch } from "@/lib/api";

interface AdminOverview {
  instance_id: string;
  uptime_secs: number;
  maintenance_mode: boolean;
  redis_healthy: boolean;
  database_healthy: boolean;
  active_ws_connections: number;
}

export default function AdminPage() {
  const [data, setData] = useState<AdminOverview | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = () => {
    apiFetch<AdminOverview>("/api/v1/admin/overview")
      .then((d) => {
        setData(d);
        setError(null);
      })
      .catch((e) => setError(e instanceof Error ? e.message : "Developer access required"));
  };

  useEffect(load, []);

  const toggleMaint = async () => {
    if (!data) return;
    await apiFetch("/api/v1/admin/maintenance", {
      method: "POST",
      body: JSON.stringify({ enabled: !data.maintenance_mode, reason: "Dashboard toggle" }),
    });
    load();
  };

  return (
    <div className="space-y-6">
      <h1 className="text-3xl font-bold text-white">Developer Administration</h1>
      {error && <div className="rounded-xl border border-rose-500/30 bg-rose-500/10 p-4 text-sm text-rose-200">{error}</div>}
      {data && (
        <div className="glass-panel space-y-5 rounded-2xl p-6">
          <div className="grid gap-4 sm:grid-cols-3 text-sm">
            <div><p className="text-slate-400">Instance</p><p className="font-mono text-white">{data.instance_id}</p></div>
            <div><p className="text-slate-400">Uptime</p><p className="font-mono text-white">{data.uptime_secs}s</p></div>
            <div><p className="text-slate-400">WebSockets</p><p className="font-mono text-cyan-300">{data.active_ws_connections}</p></div>
            <div><p className="text-slate-400">PostgreSQL</p><p className={data.database_healthy ? "text-emerald-300" : "text-rose-300"}>{data.database_healthy ? "Healthy" : "Down"}</p></div>
            <div><p className="text-slate-400">Redis</p><p className={data.redis_healthy ? "text-emerald-300" : "text-amber-300"}>{data.redis_healthy ? "Healthy" : "Degraded"}</p></div>
            <div><p className="text-slate-400">Maintenance</p><p className={data.maintenance_mode ? "text-amber-300" : "text-emerald-300"}>{data.maintenance_mode ? "ACTIVE" : "Off"}</p></div>
          </div>
          <button
            type="button"
            onClick={toggleMaint}
            className="rounded-xl border border-amber-400/40 bg-amber-500/15 px-4 py-2 text-sm font-semibold text-amber-200 hover:bg-amber-500/25"
          >
            {data.maintenance_mode ? "Disable Maintenance Mode" : "Enable Maintenance Mode"}
          </button>
        </div>
      )}
    </div>
  );
}
