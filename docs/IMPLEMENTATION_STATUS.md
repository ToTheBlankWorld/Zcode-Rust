# Implementation Status

Updated by milestone (see `docs/ROADMAP.md`). All rows below are exercised
by automated tests in `cargo test --workspace` unless noted as build-only.

| Subsystem | Status |
|---|---|
| Agent runtime (multi-turn, streaming, cancel, budgets, compaction) | Implemented |
| Providers (mock/OpenAI-compat/Anthropic, complete/health, `/models`) | Implemented |
| Tools (fs/glob/grep/bash/git incl. checkpoint/commit/checkout/worktree) | Implemented |
| Interactive PTY terminal (ConPTY/PTY, WS, xterm.js) | Implemented |
| Tool approvals (risk, expiry, allow once/session/deny, history) | Implemented |
| MCP client (stdio JSON-RPC, manager, discovery, bridge tools) | Implemented |
| Plugins & skills discovery (no arbitrary code exec) | Implemented (metadata/prompt level) |
| Git checkpoints & worktrees | Implemented |
| Subagent orchestration (bounded concurrency, read-only default, worktree option) | Implemented |
| Remote relay (host registry, leases, heartbeat, ack/replay log) | Implemented (single-server scope) |
| File watcher (notify → WS broadcast) | Implemented |
| Persistence (SQLite sessions/settings/approvals, schema v2) | Implemented |
| Server/CLI/frontend/Tauri | Implemented; Tauri verified by `cargo check` |

Remaining gaps vs the original Electron product are tracked in
`docs/KNOWN_LIMITATIONS.md` (account/OAuth, CUA/browser automation,
marketplace/plugin code execution, multi-host relay routing).
