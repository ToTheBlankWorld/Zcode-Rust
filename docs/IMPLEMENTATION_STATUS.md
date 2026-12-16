# Implementation Status

Updated by milestone (see `docs/ROADMAP.md`). "Verified" = automated test
or an actually-launched artifact in this repo.

| Subsystem | Status |
|---|---|
| Agent runtime (multi-turn, streaming, cancel, budgets, compaction) | Implemented, verified |
| Providers (mock/OpenAI-compat/Anthropic, retry, reasoning/structured params, health, `/models`) | Implemented, verified (fake-server tests; no live keys in this env) |
| Credentials (env → OS keyring: Windows Credential Manager verified live) | Implemented, verified |
| Tools (fs/glob/grep/bash/git incl. checkpoints/worktrees) | Implemented, verified (temp-repo E2E) |
| Interactive PTY terminal (ConPTY, WS, xterm.js) | Implemented, verified |
| Tool approvals (risk, expiry, allow once/session/deny, history, audit) | Implemented, verified |
| MCP client — stdio **and Streamable HTTP** | Implemented, verified (fake stdio + fake HTTP servers) |
| Plugins & skills (discovery + permissioned restricted-subprocess tools) | Implemented, verified (exec/timeout/permission-gate tests); network isolation NOT enforced |
| Git checkpoints/worktrees | Implemented, verified |
| Subagent orchestration (bounded, read-only default, worktree isolation) | Implemented, verified |
| Remote relay + multi-host execution routing (register→execute on host B, dedup, leases) | Implemented, verified (two local servers) |
| Browser fetch (SSRF-guarded, text extraction) | Implemented, verified (local server + SSRF block test); no JS/screenshots |
| Computer use (OS automation) | Unsupported (documented) |
| File watcher | Implemented, verified |
| Persistence (SQLite v2: sessions/settings/approvals) | Implemented, verified |
| CLI REPL + **TUI** (ratatui, non-TTY REPL fallback) | Implemented, verified (state tests + live fallback run) |
| Desktop (Tauri): autostart backend, embedded frontend, CORS+absolute API base | Implemented, verified by launching debug **and release** builds + NSIS install/launch/uninstall |
| Installer | NSIS built & lifecycle-tested; **unsigned Authenticode** (no cert in env); signed in-app updater live since rc18 |
| Themes | Dark + light (persisted) |

Remaining gaps vs the original Electron product: account/OAuth flows,
marketplace plugin installs, JS-rendering browser automation, multi-hop
relay, Authenticode signing. See `docs/KNOWN_LIMITATIONS.md`.
