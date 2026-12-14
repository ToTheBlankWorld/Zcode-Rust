# Architecture

See `docs/EXPERIMENT` flows in `docs/EXECUTION_FLOWS.md` and decisions in
`docs/ARCHITECTURE_DECISIONS.md`. Layering (dependencies point inward):

```text
frontend (React) ──HTTP/SSE/WS──▶ zcode-server (Axum)
apps/desktop (Tauri) ─embeds──▶ zcode-server
zcode-cli ───────────────▶ zcode-agent ──▶ zcode-provider (mock/OpenAI/Anthropic)
                              │   └───────▶ zcode-tools (fs/bash/git, confined)
                              └───────────▶ zcode-persistence (SQLite)
zcode-core ◀── shared types/config/errors for every crate above
zcode-terminal (PTY) ──▶ zcode-server
zcode-mcp (stdio MCP client) ──▶ zcode-tools bridge + zcode-server
zcode-extensions (plugin/skill discovery) ──▶ zcode-agent prompt + zcode-server
```

No crate depends on a higher layer; `zcode-core` has no internal deps.
