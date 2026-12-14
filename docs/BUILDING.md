# Building

Prerequisites: Rust stable (see `rust-toolchain.toml`), Node 20+ for the
frontend, and (for the desktop shell) the Tauri CLI + WebView2 on Windows.

```powershell
cargo test --workspace
cargo run -p zcode-cli -- --help
npm --prefix frontend install
npm --prefix frontend run build
# run everything:
cargo run -p zcode-cli -- serve --port 3030 --frontend frontend/dist
```

Environment: `ZCODE_PROVIDER` (mock|openai|anthropic), `ZCODE_MODEL`,
`ZCODE_BASE_URL`, `ZCODE_DATA_DIR`, `ZCODE_PERMISSION_MODE`,
`ZCODE_RUST_TOKEN` (optional server auth), plus the provider API key env var
(`OPENAI_API_KEY` / `ANTHROPIC_API_KEY` by default).
