# Migration Strategy

The original is a ~8,800-file TypeScript monorepo spanning Electron desktop,
web, CLI, a stdio agent host, a channel-RPC stack, plugins/MCP/skills, bots,
CUA, and document/browser features. Zcode-Rust migrates in layers:

1. **Core first** (`zcode-core`): typed messages/sessions/events/config —
   the vocabulary every other subsystem shares.
2. **Providers** (`zcode-provider`): one `ModelProvider` trait with mock,
   OpenAI-compatible, and Anthropic streaming implementations.
3. **Tools** (`zcode-tools`): registry + confined filesystem/terminal/git
   tools with a permission model — the security-critical surface.
4. **Persistence** (`zcode-persistence`): SQLite sessions/settings with
   versioned schema.
5. **Agent runtime** (`zcode-agent`): explicit multi-turn loop with
   cancellation and per-turn persistence.
6. **Surfaces**: Axum server (HTTP/SSE/WS) → React frontend → Tauri desktop
   shell embedding the same server; CLI reuses the runtime directly.

Deliberately not ported initially: the channel-RPC/zcode-protocol stack,
Electron host features, plugin store/MCP sync, subagents/bots/CUA, document
previews, and account/OAuth flows. Each is represented in
`docs/FEATURE_INVENTORY.md` with an explicit status so nothing is silently
dropped. Parity is measured by `docs/PARITY_MATRIX.md`, not by file counts.
