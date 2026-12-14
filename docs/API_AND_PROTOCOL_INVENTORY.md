# API and Protocol Inventory

## Zcode-Rust HTTP API (implemented)

| Method & path | Purpose |
| --- | --- |
| `GET /health` | `{status, service, version}` |
| `GET /api/config` | Effective config (no secrets) + `has_api_key` |
| `GET/PUT /api/settings` | Persisted UI settings (API--key fields are dropped on write) |
| `GET/POST /api/sessions` | List / create sessions |
| `GET/DELETE /api/sessions/:id` | Load / delete a session (full message history) |
| `POST /api/sessions/:id/chat` | Run one agent turn; SSE stream of `AgentEvent` JSON |
| `POST /api/sessions/:id/cancel` | Cancel the in-flight run for a session |
| `GET /api/tools` | Tool specs (name, description, JSON schema) |
| `POST /api/tools/execute` | Direct tool execution (permission-checked, workspace-confined) |
| `WS /ws/chat` | JSON `{session_id, text}` in, `AgentEvent` JSON out |

Auth: when `ZCODE_RUST_TOKEN` is set on the server, chat endpoints require
`Authorization: Bearer <token>` (or `?token=` for WebSocket). The server binds
`127.0.0.1` by default — see `docs/SECURITY_MODEL.md`.

## AgentEvent wire format

Tagged JSON: `text_delta{text}`, `tool_call_start{id,name,arguments}`,
`tool_result{id,name,output,success}`, `usage{usage}`, `done{turns}`,
`error{message}`.

## Original protocols (for reference)

- `packages/shared/src/zcode-protocol` — stdio agent↔host protocol.
- `packages/rpc` — channel RPC (`ISocket`, proxy channels, persistent protocol).
- `packages/client` web-remote-control relay protocol (acknowledged batches).
- Server remote info / compatibility manifest (`SERVER_REMOTE_PROTOCOL_VERSION`).

Zcode-Rust deliberately uses plain HTTP/SSE/WS + JSON instead of porting the
channel-RPC stack; see `docs/ARCHITECTURE_DECISIONS.md` (ADR-004).
