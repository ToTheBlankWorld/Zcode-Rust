# Contributing

1. Rust gate: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` — all clean before proposing changes.
2. Frontend gate: `npm --prefix frontend run build`.
3. Update `docs/FEATURE_INVENTORY.md` / `docs/PARITY_MATRIX.md` when behavior changes; never mark a feature implemented without a test or build evidence.
4. Conventional Commits (`feat(tools): ...`, `fix(server): ...`, `docs: ...`).
5. Never commit secrets, API keys, `node_modules/`, `target/`, or local DB files (see `.gitignore`).
