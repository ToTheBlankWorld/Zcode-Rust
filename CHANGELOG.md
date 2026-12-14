# Changelog

## [Unreleased]

### Added

- Rust workspace: `zcode-core`, `zcode-provider` (mock / OpenAI-compatible /
  Anthropic streaming), `zcode-tools` (confined fs/glob/grep/bash/git),
  `zcode-persistence` (SQLite sessions/settings), `zcode-agent` (bounded
  multi-turn runtime with cancellation), `zcode-server` (Axum HTTP/SSE/WS),
  `zcode-cli` (`zcode-rust` binary).
- React + Vite web frontend (sessions, streaming chat, tool cards, provider
  settings, tools panel) and a Tauri 2 desktop shell embedding the server.
- Documentation set under `docs/` (architecture investigation of the original
  ZCode v4.2.0, feature inventory, parity matrix, security model, guides).
- CI workflow (fmt + clippy `-D warnings` + tests, frontend build).

### Known limitations

See `docs/KNOWN_LIMITATIONS.md`.
