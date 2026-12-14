# Architecture Decisions (ADRs)

- **ADR-001 Rust core, React frontend.** All agent/provider/tool/persistence
  logic lives in Rust crates; the UI stays React+TypeScript (Vite) because the
  original UI investment is there and Tauri hosts it well. No Lisp-style
  "everything in Rust" rewrite of the frontend.
- **ADR-002 One server, three surfaces.** CLI, web, and Tauri desktop all sit
  on the same `zcode-server` Axum router / `zcode-agent` runtime, so behavior
  cannot drift between surfaces.
- **ADR-003 SQLite via bundled rusqlite.** Zero system dependencies on
  Windows/macOS/Linux; single-file DB with `user_version` migrations.
- **ADR-004 HTTP/SSE/WS instead of porting channel-RPC.** The original
  `packages/rpc` + `zcode-protocol` stack is Electron/stdio-specific. Plain
  JSON-over-HTTP with SSE streaming is simpler, debuggable with curl, and
  sufficient for the current feature set. Remote-relay semantics (leases,
  replayable queues) are future work, tracked in the parity matrix.
- **ADR-005 Provider trait with streaming callback channel.** Providers push
  `StreamChunk`s over an mpsc channel and return the assembled response;
  this unifies mock/OpenAI/Anthropic and keeps backpressure simple.
- **ADR-006 Fail-closed tools.** Unknown tools, missing permissions, and
  escaping paths are errors surfaced to the model as tool results; the agent
  loop never crashes on a bad tool call.
- **ADR-007 Workspace exclusion for Tauri.** `apps/desktop/src-tauri` is
  excluded from workspace `default-members` so CI stays headless; it builds
  explicitly with the Tauri CLI.
