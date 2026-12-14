# Testing

Automated suites (all run by `cargo test --workspace`):

| Suite | Covers |
| --- | --- |
| `zcode-core` | Provider-kind parsing |
| `zcode-provider` | Mock streaming/echo, OpenAI message shaping |
| `zcode-tools` | Confined write/read, traversal rejection, ask-mode denial, unique-edit guard |
| `zcode-persistence` | SQLite session/settings CRUD round-trip |
| `zcode-agent` | Tool loop writes a file then answers; denied tool becomes a tool result |
| `zcode-server` | Real HTTP server: `/health`, session create, SSE chat with mock provider |

Frontend: `npm --prefix frontend run build` must pass (type-check via the
bundled `tsconfig.json` / editor; Vite build in CI). Manual smoke:
start `zcode-rust serve`, open the UI, send a message with the mock
provider, check a tool call card appears in `workspace_write` mode.
