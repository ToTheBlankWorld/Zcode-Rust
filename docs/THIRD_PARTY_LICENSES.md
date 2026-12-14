# Third-Party Licenses

This project is licensed under Apache-2.0 (see `LICENSE`). It is a clean-room
Rust reimplementation inspired by the architecture of the original ZCode
project (also Apache-2.0); no original source code is included. See
`NOTICE.md`.

Runtime dependencies are permissively licensed (MIT / Apache-2.0 / BSD / ISC /
Unicode-3.0):

- Rust crates: tokio, serde, serde_json, thiserror, anyhow, tracing,
  tracing-subscriber, uuid, async-trait, reqwest, futures-util, clap,
  rusqlite (bundled SQLite amalgamation, public domain), axum, tower,
  tower-http, hyper/rustls stack, tauri 2 (desktop shell only).
- Frontend: react, react-dom, vite, typescript, @vitejs/plugin-react.

Exact versions are recorded in `Cargo.lock` and `frontend/package-lock.json`.
Run `cargo about` / review upstream LICENSE files for the full texts.
