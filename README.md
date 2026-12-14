# Zcode-Rust

A Rust-native coding agent workspace — a clean-room reimplementation of the
original [ZCode](https://github.com/zai-org/ZCode) application with the agent
runtime, model providers, tool execution, persistence, server, CLI, web UI,
and Tauri desktop shell implemented in Rust.

> Status: **working core implementation** — streaming chat, tool calling,
> confined filesystem/terminal/git tools, SQLite sessions, HTTP/SSE/WebSocket
> server, CLI, React web frontend, and Tauri desktop shell are implemented
> and tested. Advanced original features (plugins/MCP, interactive PTY,
> remote relay semantics, account/OAuth, subagents) are tracked honestly in
> [docs/FEATURE_INVENTORY.md](docs/FEATURE_INVENTORY.md) and
> [docs/PARITY_MATRIX.md](docs/PARITY_MATRIX.md).

![Zcode-Rust web interface](screenshots/desktop-main.png)

![Zcode-Rust Windows desktop app (release build)](screenshots/windows-release.png)

## Features

- **Agent runtime** — bounded multi-turn loop with streaming, tool dispatch,
  cancellation, per-turn persistence, and usage accounting
  (`crates/zcode-agent`).
- **Model providers** — offline **mock** provider for development/tests,
  **OpenAI-compatible** streaming provider (OpenAI, DeepSeek, GLM-compatible
  endpoints, Ollama, LM Studio, vLLM, …) with tool calls and `/models`
  discovery, and an **Anthropic** Messages provider
  (`crates/zcode-provider`).
- **Tools** — `read_file`, `write_file`, `edit_file`, `list_dir`, `glob`,
  `grep`, `bash`, and full `git` operations (status/log/diff/branch,
  **checkpoints** with restore, commit, checkout, worktrees). All filesystem
  access is confined to the workspace (`crates/zcode-tools`).
- **Interactive terminal** — real PTY sessions (ConPTY on Windows) streaming
  over WebSocket into an xterm.js panel (`crates/zcode-terminal`).
- **Tool approvals** — risk classification (low→critical), expiring approval
  requests with Allow once / Allow for session / Deny, persisted history.
- **MCP client** — stdio JSON-RPC client with server management (add,
  enable/disable, remove, ping, tool discovery); MCP tools surface to the
  agent as `mcp__server__tool` (`crates/zcode-mcp`).
- **Plugins & skills** — discovery of `plugin.json` manifests and `SKILL.md`
  skills (workspace + user roots) with enable/disable and diagnostics;
  skills are listed in the agent prompt (`crates/zcode-extensions`).
- **Subagents** — bounded-concurrency delegation with read-only tool
  allowlists by default and optional git-worktree isolation.
- **Remote relay basics** — host registry with leases/heartbeats and an
  acknowledged replayable event log (`/api/remote/*`).
- **Context compaction** — char-budget transcript compaction that never
  orphans tool results, plus a filesystem watcher streaming to the UI.
- **Persistence** — SQLite (bundled rusqlite) sessions with full message/tool
  history and a settings store, versioned schema (`crates/zcode-persistence`).
- **Server** — Axum HTTP + Server-Sent Events + WebSocket API with optional
  bearer-token auth, loopback binding by default (`crates/zcode-server`).
- **CLI** — `zcode-rust` binary: interactive chat REPL, one-shot `--prompt`,
  `serve`, `sessions`, `tools`, `doctor`, `init` (`crates/zcode-cli`).
- **Frontend** — React + Vite web UI: session list, streaming chat with tool
  cards, provider settings, and a tools panel (`frontend/`).
- **Desktop** — Tauri 2 shell that auto-starts the embedded Rust server and loads the embedded UI (`apps/desktop/`); Windows NSIS installer builds verified incl. upgrade data-preservation (unsigned — see `docs/RELEASE_PROCESS.md`).
- **CLI TUI** — full-screen ratatui interface (`zcode-rust tui`) sharing the same core, with REPL fallback on non-TTY outputs.
- **Credentials** — API keys resolve from the environment first, then the OS credential store (Windows Credential Manager / macOS Keychain / Linux Secret Service); never stored in SQLite/config or echoed by any API.
- **Browser fetch tool** — SSRF-guarded page fetch returning stripped text.
- **Themes** — persisted dark/light toggle in the UI.

## Architecture

```text
frontend (React) ──HTTP/SSE/WS──▶ zcode-server (Axum)
apps/desktop (Tauri) ─embeds──▶ zcode-server
zcode-cli ───────────────▶ zcode-agent ──▶ zcode-provider (mock/OpenAI/Anthropic)
                              │   └───────▶ zcode-tools (fs/bash/git, confined)
                              └───────────▶ zcode-persistence (SQLite)
zcode-core ◀── shared types / config / errors for every crate
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/ARCHITECTURE_DECISIONS.md](docs/ARCHITECTURE_DECISIONS.md). The
investigation of the original TypeScript monorepo (v4.2.0) is documented in
[docs/ORIGINAL_ARCHITECTURE.md](docs/ORIGINAL_ARCHITECTURE.md).

## Repository structure

```text
crates/
  zcode-core/         shared types, config, errors
  zcode-provider/     model providers (mock, OpenAI-compatible, Anthropic)
  zcode-tools/        tool registry + filesystem/terminal/git tools
  zcode-persistence/  SQLite sessions & settings
  zcode-agent/        multi-turn agent runtime
  zcode-server/       Axum HTTP/SSE/WebSocket server
  zcode-cli/          zcode-rust binary
apps/desktop/         Tauri 2 desktop shell (src-tauri)
frontend/             React + Vite web UI
docs/                 architecture, guides, parity tracking
```

## Prerequisites

- Rust stable (pinned by `rust-toolchain.toml`)
- Node.js 20+ (frontend)
- Tauri CLI + WebView2 only for the desktop shell (optional)

## Quick start

```powershell
# 1. Build & test the Rust workspace
cargo test --workspace

# 2. Run a one-shot prompt with the offline mock provider (no API key)
cargo run -p zcode-cli -- --workspace . --prompt "hello"

# 3. Interactive REPL
cargo run -p zcode-cli -- --workspace . chat

# 4. Build the frontend and serve everything on http://127.0.0.1:3030
npm --prefix frontend install
npm --prefix frontend run build
cargo run -p zcode-cli -- serve --port 3030 --frontend frontend/dist
```

## Model providers

| `--provider` | Endpoint | API key env |
| --- | --- | --- |
| `mock` | offline (deterministic echo) | — |
| `openai` | `--base-url` or `https://api.openai.com/v1` (`/chat/completions`, `/models`) | `OPENAI_API_KEY` |
| `anthropic` | `--base-url` or `https://api.anthropic.com` (`/v1/messages`) | `ANTHROPIC_API_KEY` |

```powershell
$env:OPENAI_API_KEY = "sk-..."
cargo run -p zcode-cli -- --provider openai --model gpt-4o-mini --prompt "review the README"
```

Keys are read from the environment or the OS credential store — never stored
in config/SQLite or returned by the API. **Live-verified against OpenRouter
(`meta/muse-ember-1.1:free`)**: conversation, multi-turn memory, tool calling,
bug fixing, approvals, and cancellation all exercised against the real model
(see [docs/LIVE_MODEL_TESTS.md](docs/LIVE_MODEL_TESTS.md)). See
[docs/PROVIDER_GUIDE.md](docs/PROVIDER_GUIDE.md) and
[docs/CONFIGURATION.md](docs/CONFIGURATION.md).

## Security

Model output is treated as untrusted: tool arguments are validated, file
paths are confined to the workspace (symlink/`..`-aware), writes and shell
execution require `workspace_write`/`full` permission (default: `ask`, which
denies them), commands are timeout-bounded, and the server binds loopback
with optional bearer auth (`ZCODE_RUST_TOKEN`). Details:
[docs/SECURITY_MODEL.md](docs/SECURITY_MODEL.md),
[docs/SECURITY_REVIEW.md](docs/SECURITY_REVIEW.md).

## Testing

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix frontend run build
```

Suites cover the mock provider, tool confinement/permissions, SQLite
round-trips, the agent tool loop, and a real HTTP/SSE server test. See
[docs/TESTING.md](docs/TESTING.md).

## Desktop app

The Tauri shell (`apps/desktop/`) embeds the same Rust server and loads the
built frontend. It is excluded from the default Cargo workspace so headless
CI stays toolchain-light:

```powershell
npm --prefix frontend run build
cargo tauri dev --manifest-path apps/desktop/src-tauri/Cargo.toml
```

## Supported platforms

Windows, Linux, and macOS for the Rust core/CLI/server (the `bash` tool uses
`cmd /C` on Windows and `sh -c` elsewhere). Cross-platform CI runs on Ubuntu;
Windows is the primary development platform for this repository.

## Known limitations

Plugin subprocess tools run with argv-no-shell, scrubbed env, timeouts and
approvals — but network access is not isolated, so only enable plugins you
trust. MCP supports stdio and Streamable HTTP. There is no account/OAuth,
CUA/OS automation, browser screenshots/JS, or voice support; see
`docs/KNOWN_LIMITATIONS.md` for the full list.
The full, honest list is in [docs/KNOWN_LIMITATIONS.md](docs/KNOWN_LIMITATIONS.md)
with per-feature status in [docs/FEATURE_INVENTORY.md](docs/FEATURE_INVENTORY.md).

## Development roadmap

1. MCP streamable-HTTP transport and plugin code execution with a trust sandbox.
2. Multi-host remote relay routing and session owner leases.
3. OS keyring credential storage and account provider resolution.
4. Tauri auto-update and installer packaging (see docs/RELEASE_PROCESS.md).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). The quality gate is
fmt + clippy `-D warnings` + `cargo test --workspace` + frontend build.

## Licensing and attribution

Apache-2.0 — see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). Zcode-Rust is
an independent clean-room reimplementation inspired by the original ZCode
project (also Apache-2.0); no original source code is included. Third-party
dependencies are listed in [docs/THIRD_PARTY_LICENSES.md](docs/THIRD_PARTY_LICENSES.md).
