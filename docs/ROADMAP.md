# Engineering Roadmap (dependency-aware)

Baseline verified 2026: core/agent/provider/tools/persistence/server/CLI/
frontend/Tauri from the first delivery (`3e943a4`) all pass
fmt/clippy(`-D warnings`)/test. This roadmap extends that foundation; each
milestone is tested, committed, and pushed before the next begins.

| # | Milestone | Depends on | Acceptance |
|---|-----------|------------|------------|
| M1 | Baseline + roadmap docs | — | Repo/remote/original verified; this file + status doc committed |
| M2 | Interactive PTY terminal (`zcode-terminal`, portable-pty/ConPTY, WS streaming, xterm.js UI) | zcode-core, zcode-server | Real interactive shell session test (echo round-trip), no orphan processes, workspace-confined cwd |
| M3 | Tool approval system (risk classification, approval events w/ expiry, allow-once/session/deny, persisted history) | zcode-tools, zcode-agent | Ask-mode write blocks until approved via API; denied tool never executes; expiry enforced |
| M4 | MCP client (`zcode-mcp` crate, stdio JSON-RPC: initialize/tools/list/tools/call, config management) | zcode-core, zcode-tools, server settings | Fake-stdio-server integration test; servers CRUD + enable/disable; MCP tools exposed with permission checks |
| M5 | Plugins & skills discovery (manifest + SKILL.md walk, enable/disable, diagnostics; no arbitrary code exec) | zcode-core | Discovery test with fixture dirs; disabled items excluded from system prompt |
| M6 | Git checkpoints & worktrees (checkpoint refs, restore w/ approval, worktree create/list) | zcode-tools | Temp-repo test: modify → checkpoint → restore |
| M7 | Subagent orchestration (bounded concurrency, read-only default, worktree isolation option, result aggregation) | zcode-agent | Mock-provider delegation test; concurrency cap enforced |
| M8 | Remote relay basics (host registry, leases, heartbeat, ack/replay event log) | zcode-server | Heartbeat/lease-expiry + replay-since-seq tests |
| M9 | Provider hardening (non-streaming complete, health check, transport retry, context compaction in agent) | zcode-provider, zcode-agent | Compaction unit test; health endpoint test |
| M10 | Filesystem watcher (notify → broadcast WS) | zcode-server | Temp-dir write produces file event within timeout |
| M11 | Frontend integration (terminal, approvals, MCP, plugins, git panels) + screenshots | M2–M10 | `vite build` passes; genuine screenshots of working UI |
| M12 | CI/release hardening (audit job, desktop check, platform note, RELEASE_PROCESS.md) | all | CI yaml updated; release doc accurate |
| M13 | Final regression + parity verification + delivery report | all | Full gates green; remote == local HEAD; clean tree |

Non-goals (documented, not silently dropped): Electron host parity,
account/OAuth flows, CUA/browser automation, voice — see
`docs/FEATURE_INVENTORY.md`.
