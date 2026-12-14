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

### Parity & completion pass (post-rc2)

- UI restructured to match original ZCode layout: inset rounded panels,
  288px nav sidebar (grouped/searchable tasks, rename/delete), centered
  composer empty state with workspace + permission + model selectors,
  right side-pane tabs (Files/Terminal/Tools/MCP/Plugins/Settings/Updates),
  SVG icon set, dark/light themes, minimal Markdown rendering.
- File explorer tab backed by the real tool engine; session rename API.
- Live OpenRouter verification (Muse Ember 1.1) incl. mid-stream
  cancellation fix; dependency audits clean; installer upgrade tested.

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
