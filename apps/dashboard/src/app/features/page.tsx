import { Disc3, Gauge, Layers, Lock, Server, Users } from "lucide-react";

const FEATURES = [
  { icon: Disc3, title: "Signature 3×5 Control Panel", body: "Persistent Now Playing embed, suggested songs menu, 15 unique versioned buttons, DSP filters, voice effects modal, and debounced edits." },
  { icon: Layers, title: "Tiered Moka + Redis Caching", body: "60-second guild config cache with immediate write-through invalidation, cooldowns, idempotency keys, and graceful local degradation." },
  { icon: Server, title: "Distributed Guild Ownership", body: "Lease-based fencing tokens across Redis and PostgreSQL prevent competing bot instances from controlling the same server." },
  { icon: Gauge, title: "Observability Built-In", body: "Structured JSON tracing with correlation IDs, bounded-cardinality Prometheus metrics, and ready-to-import Grafana dashboards." },
  { icon: Users, title: "Role & Channel Controls", body: "Configure DJ roles, allowed channels, vote-skip ratios, default volumes, and custom per-command overrides." },
  { icon: Lock, title: "Zero-Compromise Security", body: "PKCE OAuth2, HttpOnly SameSite JWT cookies, SSRF-blocked DNS resolution, secret redaction, and strict rate limits." },
];

export default function FeaturesPage() {
  return (
    <div className="space-y-10">
      <div className="max-w-2xl space-y-3">
        <h1 className="text-3xl font-bold tracking-tight text-white sm:text-4xl">Engineered for scale & clarity</h1>
        <p className="text-slate-300">Every layer of Ripple separates transport, state, persistence, and UI for predictable reliability under real Discord load.</p>
      </div>
      <div className="grid gap-5 md:grid-cols-2 lg:grid-cols-3">
        {FEATURES.map((f) => (
          <div key={f.title} className="glass-panel rounded-2xl p-6">
            <f.icon className="h-6 w-6 text-cyan-400" />
            <h2 className="mt-4 text-lg font-semibold text-white">{f.title}</h2>
            <p className="mt-2 text-sm leading-relaxed text-slate-400">{f.body}</p>
          </div>
        ))}
      </div>
    </div>
  );
}
