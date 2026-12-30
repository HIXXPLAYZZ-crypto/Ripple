# Contributing to Ripple

1. Ensure Rust stable (with `rustfmt` & `clippy`) and Node.js + `pnpm` are installed.
2. Run `cargo xtask setup` to initialize `.env` and dashboard dependencies.
3. Keep crate boundaries clean (avoid circular dependencies and blocking calls on Tokio executor threads).
4. Never commit `.env`, tokens, passwords, or secrets.
5. Before submitting a PR, verify:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   pnpm --dir apps/dashboard typecheck
   pnpm --dir apps/dashboard lint
   pnpm --dir apps/dashboard build
   ```
