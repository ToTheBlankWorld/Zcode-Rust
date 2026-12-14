# Zcode-Rust Desktop (Tauri)

The desktop shell is a Tauri 2 application. It starts the Rust backend
(`zcode-server`, Axum on `127.0.0.1:3030`) in-process and loads the React
frontend built from `frontend/`.

```powershell
# from repository root
npm --prefix frontend install
npm --prefix frontend run build
cargo tauri dev --manifest-path apps/desktop/src-tauri/Cargo.toml   # requires the Tauri CLI + WebView2
# or: cargo tauri build --manifest-path apps/desktop/src-tauri/Cargo.toml
```

The `src-tauri` crate is intentionally excluded from the root workspace
`default-members` so headless CI can run `cargo test --workspace` without a
WebView toolchain. See `docs/ARCHITECTURE.md`.
