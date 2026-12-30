"use client";

import Link from "next/link";
import { motion } from "motion/react";
import { ArrowRight, ShieldCheck, Cpu, Radio, Waves } from "lucide-react";
import { PanelSimulator } from "@/components/PanelSimulator";

const HIGHLIGHTS = [
  {
    icon: Cpu,
    title: "Rust Actor Engine",
    desc: "One serialized Tokio player actor per guild prevents race conditions, duplicate playback, and split-brain state.",
  },
  {
    icon: Radio,
    title: "Multi-Node Lavalink v4",
    desc: "Latency and load-scored node pooling with circuit breakers, session resumption, and automatic failover.",
  },
  {
    icon: Waves,
    title: "48 Unified Commands",
    desc: "Slash, prefix, mention, and authorized no-prefix invocations share the exact same middleware and domain logic.",
  },
  {
    icon: ShieldCheck,
    title: "Hardened Security",
    desc: "PKCE OAuth2, short-lived JWT cookies, SSRF-blocked audio loading, strict CSP/CORS, and secret redaction.",
  },
];

export default function LandingPage() {
  return (
    <div className="space-y-20">
      <section className="grid items-center gap-12 pt-6 lg:grid-cols-2">
        <motion.div
          initial={{ opacity: 0, y: 16 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.45 }}
          className="space-y-6"
        >
          <span className="inline-flex items-center gap-2 rounded-full border border-cyan-400/30 bg-cyan-500/10 px-3 py-1 text-xs font-medium text-cyan-300">
            <span className="h-2 w-2 rounded-full bg-cyan-400" />
            Rust + Lavalink v4 + Real-Time WebSockets
          </span>

          <h1 className="text-4xl font-bold leading-tight tracking-tight text-white sm:text-5xl lg:text-6xl">
            Sound that moves in{" "}
            <span className="bg-gradient-to-r from-sky-400 to-cyan-300 bg-clip-text text-transparent">
              perfect sync.
            </span>
          </h1>

          <p className="max-w-xl text-lg text-slate-300">
            Ripple is a production-grade distributed Discord music ecosystem engineered for low
            latency, resilient multi-node playback, and complete server control from Discord or the
            web.
          </p>

          <div className="flex flex-wrap gap-3 pt-2">
            <Link
              href="/dashboard"
              className="inline-flex items-center gap-2 rounded-xl bg-gradient-to-r from-sky-500 to-cyan-400 px-5 py-3 text-sm font-semibold text-navy-950 shadow-lg shadow-sky-500/25 transition hover:brightness-110"
            >
              Open Dashboard <ArrowRight className="h-4 w-4" />
            </Link>
            <Link
              href="/commands"
              className="inline-flex items-center gap-2 rounded-xl border border-sky-400/25 bg-white/5 px-5 py-3 text-sm font-semibold text-white transition hover:bg-white/10"
            >
              Explore 48 Commands
            </Link>
          </div>
        </motion.div>

        <motion.div
          initial={{ opacity: 0, scale: 0.97 }}
          animate={{ opacity: 1, scale: 1 }}
          transition={{ duration: 0.5, delay: 0.1 }}
        >
          <PanelSimulator />
        </motion.div>
      </section>

      <section className="grid gap-5 sm:grid-cols-2 lg:grid-cols-4">
        {HIGHLIGHTS.map((item) => (
          <div key={item.title} className="glass-panel rounded-2xl p-5">
            <item.icon className="h-6 w-6 text-cyan-400" />
            <h2 className="mt-3 text-base font-semibold text-white">{item.title}</h2>
            <p className="mt-1.5 text-sm leading-relaxed text-slate-400">{item.desc}</p>
          </div>
        ))}
      </section>
    </div>
  );
}
