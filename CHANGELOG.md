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

### Added in this cycle (M2–M10)

- Interactive PTY terminals (`zcode-terminal`, xterm.js UI, WebSocket streaming).
- Tool approval system with risk classification and persisted history.
- MCP stdio client + server management and bridge tools.
- Plugin/skill discovery (`zcode-extensions`) with enable/disable.
- Git checkpoints/restore/commit/checkout/worktrees.
- Subagent orchestration with bounded concurrency and worktree isolation.
- Remote host registry with leases and acknowledged replay log.
- Context compaction, provider complete/health helpers, file watcher.

### Known limitations

See `docs/KNOWN_LIMITATIONS.md`.
