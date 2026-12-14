# Feature Inventory (original → Zcode-Rust status)

Status key: **Implemented** (working here, tested) · **Partial** (core works,
advanced behavior missing) · **Planned** (designed, not implemented) ·
**Unsupported** (out of scope for this codebase).

| Original capability | Zcode-Rust status | Notes |
| --- | --- | --- |
| Agent chat with streaming | Implemented | Mock + OpenAI-compatible + Anthropic streaming; SSE & WS & CLI |
| Multi-turn tool calling loop | Implemented | Bounded by `max_turns`, cancellation token, persisted each turn |
| File read/write/edit tools | Implemented | Workspace-confined, atomic writes, unique-edit guard |
| Directory listing / glob / grep | Implemented | Simple `*`/`?` glob; grep over common text extensions |
| Terminal execution | Partial | One-shot commands with timeout (`bash` tool); no interactive PTY session manager yet |
| Git status/log/diff/branch | Partial | Read-only inspection ops; no checkpoints/worktrees/commit generation |
| Session persistence & history | Implemented | SQLite (rusqlite), schema v1, settings K/V |
| Model provider registry/config | Partial | Env/file config; no account/team-plan resolution, no OS keyring |
| Model discovery (`/models`) | Implemented (OpenAI-compat) | `list_models` on OpenAI-compatible provider |
| Desktop app (Electron) | Partial | Tauri 2 shell embedding same Rust server; not feature-equal to Electron host |
| Web app | Implemented (basic) | React/Vite frontend: sessions, chat streaming, tools panel, provider settings |
| CLI TUI (`zcode`) | Partial | Interactive REPL + `--prompt`; no full TUI |
| WebSocket remote control | Partial | `/ws/chat` JSON streaming; no relay/acknowledged queues, replay or leases |
| Plugins / plugin store | Planned | Manifest concept documented; no loader/sandbox |
| Skills / MCP sync | Planned | No MCP client in Rust build yet |
| Subagents / bots | Unsupported | Out of scope |
| CUA (computer use) | Unsupported | Out of scope |
| Voice input, browser-use, document preview (docx/pptx) | Unsupported | Out of scope |
| Auto-update | Planned | Tauri updater not wired |
| OAuth / account login | Unsupported | API-key env auth only |
| Permissions / approvals | Partial | Permission modes (ask/read-only/workspace-write/full) + per-tool approval set; no interactive approval UI |

See `docs/PARITY_MATRIX.md` for the acceptance view and `docs/KNOWN_LIMITATIONS.md`.
