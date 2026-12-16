# Feature Inventory (original → Zcode-Rust status)

Status key: **Implemented** · **Partial** · **Planned** · **Unsupported**.
Evidence for Implemented rows is in `docs/PARITY_MATRIX.md`.

| Original capability | Zcode-Rust status | Notes |
| --- | --- | --- |
| Agent chat with streaming | Implemented | Mock/OpenAI-compat/Anthropic; SSE + WS + CLI |
| Multi-turn tool calling | Implemented | `max_turns` bound, cancellation, per-turn persistence |
| Context management/compaction | Implemented | Char-budget compaction, orphan-tool-safe, `context_compacted` event |
| File read/write/edit tools | Implemented | Workspace-confined, atomic writes, unique-edit guard |
| Directory listing / glob / grep | Implemented | `*`/`?` glob; grep over common text extensions (200-hit cap) |
| Terminal execution (one-shot) | Implemented | `bash` tool w/ timeout + approval gating |
| Interactive terminal (PTY) | Implemented | `zcode-terminal` (portable-pty/ConPTY), WS streaming, xterm.js UI, resize, kill |
| Git status/log/diff/branch | Implemented | Read-only inspection ops |
| Git checkpoints / restore | Implemented | `refs/zcode-rust/checkpoints/*` via temp index; restore needs Full/approval |
| Git commit / checkout / worktrees | Implemented | commit, checkout (approval-gated), worktree create/list |
| Managed worktree tasks (auto) | Partial | Manual worktree creation incl. subagent isolation; no background task manager |
| Session persistence & history | Implemented | SQLite schema v2 (sessions, settings, approvals) |
| Tool approvals (preview/risk) | Implemented | Risk classification, expiring requests, allow once/session/deny, persisted history |
| Model providers (registry/config) | Partial | Env/file config + settings; no account/team-plan resolution |
| Model discovery / health | Implemented | `/models` (OpenAI-compat), provider `health()` |
| Desktop app | Implemented | Tauri shell w/ embedded server; signed auto-update live since rc18 |
| Web app | Implemented | React UI: sessions, streaming, approvals, MCP/plugins panels, terminal |
| CLI | Implemented | REPL + one-shot + ratatui TUI; interactive approvals (TTY stdin prompt / TUI `y`/`a`/`n` keys, fail-closed deny on non-TTY); `provider doctor` + `mcp doctor` diagnostics |
| MCP client + config sync | Implemented | stdio JSON-RPC client; `.zcode/config.json` (`mcp.servers`) + `.agents/mcp.json` (`mcpServers`) discovery; enable/disable/remove; bridge tools `mcp__server__tool` |
| MCP streamable HTTP /codex configs | Planned | stdio transport only |
| Plugins (manifest/discovery) | Partial | Discovery + enable/disable + diagnostics from `plugin.json`; no code execution, no marketplace, no CDN installs |
| Skills | Partial | SKILL.md discovery, prompt listing, on-demand reads; no auto-trigger matching |
| Subagents / orchestration | Implemented | Bounded concurrency orchestration, read-only default allowlist, optional git-worktree isolation, ordered results |
| Bots / CUA / browser-use / voice | Unsupported | Out of scope (documented) |
| Remote hosts / relay | Partial | Host registry + leases + heartbeat + acknowledged replay log on one server; no multi-hop relay/owner-lease routing like the original |
| File watching | Implemented | notify → broadcast WS `/ws/files` |
| WebSocket remote control | Partial | `/ws/chat` + `/ws/terminals/:id` + `/ws/files`; no acknowledged relay queue semantics for chat |
| OAuth / account login / keyring | Unsupported | Env API keys only |
| Permissions modes | Implemented | ask/read-only/workspace_write/full + approvals |
| Auto-update | Implemented | Tauri updater, Ed25519-signed, GitHub Releases endpoint; upgrades rc18→rc19→rc20 exercised |
