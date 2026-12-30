export default function DocsPage() {
  return (
    <article className="prose prose-invert max-w-4xl space-y-8">
      <div className="space-y-2">
        <h1 className="text-3xl font-bold text-white">Ripple Documentation</h1>
        <p className="text-slate-300">Quick reference for prefix resolution, slash commands, Lavalink setup, and API integration.</p>
      </div>

      <section className="glass-panel space-y-3 rounded-2xl p-6">
        <h2 className="text-xl font-semibold text-cyan-300">Prefix &amp; No-Prefix Precedence</h2>
        <ol className="list-decimal space-y-1.5 pl-5 text-sm text-slate-300">
          <li><strong>Bot Mention:</strong> <code>&lt;@BOT_ID&gt;</code> or <code>&lt;@!BOT_ID&gt;</code> always works.</li>
          <li><strong>Guild Prefix:</strong> Case-insensitive custom prefix (max 5 chars). Falls back to <code>DISCORD_DEFAULT_PREFIX</code> only when no override is configured.</li>
          <li><strong>No-Prefix Mode:</strong> Active when guild-wide no-prefix is enabled, the user is developer-authorized, or the configured prefix is empty/<code>none</code>. Ignores ordinary conversation.</li>
        </ol>
      </section>

      <section className="glass-panel space-y-3 rounded-2xl p-6">
        <h2 className="text-xl font-semibold text-cyan-300">Developer Workflow (`cargo xtask`)</h2>
        <pre className="overflow-x-auto rounded-xl bg-navy-950 p-4 font-mono text-xs text-sky-200">
{`cargo xtask setup            # Verify tools, copy .env, install dashboard deps
cargo xtask migrate          # Apply PostgreSQL SQLx migrations
cargo xtask deploy-commands  # Register slash commands (guild-scoped in dev)
cargo xtask dev              # Launch Bot, API (:4000), Dashboard (:3000)
cargo xtask test             # Run Rust workspace tests
cargo xtask lint             # Run rustfmt, clippy (-D warnings), eslint
cargo xtask health           # Probe API, Bot, and Dashboard health`}
        </pre>
      </section>

      <section className="glass-panel space-y-3 rounded-2xl p-6">
        <h2 className="text-xl font-semibold text-cyan-300">OpenAPI &amp; Type Generation</h2>
        <p className="text-sm text-slate-300">
          The Rust Axum API serves the canonical OpenAPI 3.1 schema at{" "}
          <code className="font-mono text-cyan-300">/api/v1/openapi.json</code>. Regenerate dashboard types anytime with{" "}
          <code className="font-mono text-cyan-300">pnpm --dir apps/dashboard gen:types</code>.
        </p>
      </section>
    </article>
  );
}
