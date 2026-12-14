# Development

- Format/lint/test gate (same as CI):
  `cargo fmt --all -- --check` ·
  `cargo clippy --workspace --all-targets -- -D warnings` ·
  `cargo test --workspace`
- Frontend: `npm --prefix frontend run dev` (Vite proxies `/api` to
  `127.0.0.1:3030`); start the server with
  `cargo run -p zcode-cli -- serve`.
- Offline sanity loop without any API key: use `--provider mock`
  (see `docs/PROVIDER_GUIDE.md`). The mock provider echoes input and can be
  scripted in tests with `ScriptedResponse`.
- Keep `docs/PARITY_MATRIX.md` honest: every feature in
  `docs/FEATURE_INVENTORY.md` has a status; update it with the change.
