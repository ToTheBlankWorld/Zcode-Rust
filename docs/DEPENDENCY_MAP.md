# Dependency Map

## Original (pnpm workspace, selected)

- Runtime: Node 24, pnpm 10 (`mise.toml` pins versions; `.nvmrc`).
- Server: `hono`, `@hono/node-server`, `@hono/node-ws`, `ws`.
- PTY: `@lydell/node-pty-*` per-platform binaries.
- Keyring: `@napi-rs/keyring`. MCP: `@modelcontextprotocol/*`.
- UI: React 18, Zustand, Radix/shadcn-style components, `lucide-react`.
- Validation: `zod` everywhere (`packages/shared`, `provider`, `session-control`).

## Zcode-Rust (Cargo workspace)

| Crate | Key dependencies |
| --- | --- |
| `zcode-core` | serde, serde_json, thiserror, uuid |
| `zcode-provider` | reqwest (rustls, stream, json), futures-util, async-trait, tokio |
| `zcode-tools` | tokio (process/fs/time), async-trait |
| `zcode-persistence` | rusqlite (bundled SQLite) |
| `zcode-agent` | tokio mpsc channels, tracing |
| `zcode-server` | axum 0.7 (ws), tower-http (fs), futures-util |
| `zcode-cli` | clap 4 (derive), tracing-subscriber |
| `apps/desktop/src-tauri` (excluded from default workspace) | tauri 2 |
| `frontend/` | react 18, vite 5, typescript 5 |

Rationale: rustls avoids native OpenSSL on Windows; bundled rusqlite avoids a
system SQLite dependency; axum 0.7 was chosen for its stable `Router`/SSE/WS
API at implementation time. Full resolved versions are pinned in `Cargo.lock`
and `frontend/package-lock.json`.
