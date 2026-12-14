# Zcode-Rust

A Rust-native AI coding workspace — a clean-room reimplementation of the
original [ZCode](https://github.com/zai-org/ZCode) application with the agent
runtime, model providers, tools, persistence, server, and desktop shell
implemented in Rust (Tauri 2 + React frontend over a shared Rust core).

**Live-verified end to end**: installed Windows build, connected to a real
model (OpenRouter `meta/muse-ember-1.1:free`), real tool calls, edits,
test runs, approvals, and cancellation — see
[docs/LIVE_MODEL_TESTS.md](docs/LIVE_MODEL_TESTS.md). The UI mirrors the
original ZCode layout/palette at matched window sizes, with Rust-orange
accents and a white-on-black Z mark (see `docs/UI_PARITY_REPORT.md`).

> Release status: **v0.1.0-rc3** (unsigned installer; stable requires the
> owner's signing certificate — see [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md)).

## Screenshots

| | |
|---|---|
| ![Main window](screenshots/01-main-window.png) | ![Live chat with Muse Ember](screenshots/02-chat-interface.png) |
| *Main window — empty state, composer with project + permission + model selectors* | *Live conversation — real OpenRouter response with tool execution* |
| ![Light theme](screenshots/03-light-theme.png) | ![Provider settings](screenshots/04-provider-settings.png) |
| *Light theme, persisted across restarts* | *Settings pane — provider profile + OS-keyring credential (empty field)* |
| ![Terminal workspace](screenshots/08-terminal-workspace.png) | ![Installed desktop app](screenshots/installed-live.png) |
| *Integrated PTY terminal (real cmd.exe session)* | *Installed application with persisted live session* |

Earlier captures: [desktop-main](screenshots/desktop-main.png) ·
[windows-desktop](screenshots/windows-desktop.png) ·
[windows-release](screenshots/windows-release.png)

## Features

- **Agent runtime** — bounded multi-turn loop with streaming, tool dispatch,
  cancellation that aborts in-flight streams, context compaction, usage
  accounting, per-turn persistence.
- **Providers** — mock (offline), OpenAI-compatible (OpenRouter verified
  live), Anthropic; profiles, model discovery, health checks
  (`zcode-rust provider doctor`), retry on 429/5xx, reasoning/structured
  output pass-through where supported.
- **Credentials** — environment → OS keyring (Windows Credential Manager
  verified live); secrets never stored in SQLite/config or returned by APIs.
- **Tools** — confined read/write/edit/list/glob/grep, bash, full git
  (checkpoints + restore, commit, checkout, worktrees), SSRF-guarded
  `browser_fetch`, plugin subprocess tools, MCP bridge tools.
- **Approvals** — risk classification (low→critical), expiring requests,
  allow once / allow for session / deny, persisted history and audit log.
- **Interactive terminal** — real PTY sessions (ConPTY) streaming into an
  xterm.js pane; CLI TUI (ratatui) shares the same core.
- **MCP** — stdio + Streamable HTTP client, server management
  (add/enable/disable/remove/ping/discover), permission-gated tools.
- **Plugins & skills** — discovery, enable/disable, capability gates
  (default-deny `exec`/`net`), restricted subprocess execution with audit.
- **Subagents** — bounded-concurrency delegation, read-only allowlist by
  default, optional git-worktree isolation.
- **Remote** — host registry with leases/heartbeats, acknowledged replay
  log with dedup, authenticated cross-host execution.
- **Persistence** — SQLite sessions/settings/approvals with migrations;
  filesystem watcher streaming to the UI.
- **Surfaces** — Windows desktop (embedded backend autostart, NSIS
  installer), web UI, CLI REPL/TUI/one-shot — one shared Rust core.

Partial/unsupported items (marketplace, automations, account/OAuth,
browser automation/CUA, multi-hop relay, signed releases) are listed
honestly in [docs/KNOWN_LIMITATIONS.md](docs/KNOWN_LIMITATIONS.md) and
[docs/ORIGINAL_ZCODE_PARITY_AUDIT.md](docs/ORIGINAL_ZCODE_PARITY_AUDIT.md).

## Architecture

```text
Tauri desktop ─embeds──┐
CLI (REPL/TUI) ────────┼─▶ zcode-agent ──▶ zcode-provider (mock/OpenAI/Anthropic)
React web UI ─HTTP/SSE─▶ zcode-server ──▶ zcode-tools (fs/bash/git/browser/MCP/plugin)
                                        └─▶ zcode-persistence (SQLite)
zcode-terminal (PTY) · zcode-mcp (stdio+HTTP) · zcode-extensions (plugins/skills)
zcode-core ◀── shared types/config/errors for every crate
```

## Technology stack

Rust workspace (Tokio, Axum, rusqlite/SQLite, reqwest/rustls, portable-pty,
notify, keyring) · Tauri 2 desktop · React 18 + Vite + TypeScript frontend ·
xterm.js terminal · GitHub Actions CI (fmt/clippy/tests/audit/builds).

## Installation (Windows)

1. Run the NSIS installer (`Zcode-Rust_0.1.0_x64-setup.exe`, unsigned —
   SmartScreen: *More info → Run anyway*).
2. Launch **Zcode-Rust** — the embedded backend starts automatically.
3. Settings (gear) → provider kind `openai-compatible`, base URL
   `https://openrouter.ai/api/v1`, model `meta/muse-ember-1.1:free`,
   paste your API key under **API key (OS keyring)** → *Store key* →
   *Save as profile & activate*.
4. Start a task and chat. User data lives in `%APPDATA%\zcode-rust\` and
   survives upgrades/uninstalls.

See [docs/INSTALLATION.md](docs/INSTALLATION.md) for troubleshooting and
development setup.

## Development

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features        # 61 tests
npm --prefix frontend install
npm --prefix frontend run build
cargo run -p zcode-cli -- serve --port 3030 --frontend frontend/dist
cargo run -p zcode-cli -- provider doctor    # binary: zcode-rust
```

Desktop release build:
```powershell
cd apps/desktop/src-tauri
npx --yes @tauri-apps/cli@^2 build --bundles nsis
```

## Security

Model output is untrusted: tool arguments are validated, paths confined to
the workspace, writes/shell/network gated by permission modes + expiring
approvals, commands timeout-bounded, SSRF-guarded fetching, loopback-bound
server with optional bearer token, credentials only in env/OS keyring.
Threat model and residual risks: [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md),
[docs/PLUGIN_SECURITY.md](docs/PLUGIN_SECURITY.md),
[docs/FINAL_SECURITY_AUDIT.md](docs/FINAL_SECURITY_AUDIT.md).

## Documentation

[Features](docs/FEATURES.md) ·
[Installation](docs/INSTALLATION.md) ·
[Architecture](docs/ARCHITECTURE.md) ·
[Parity audit](docs/ORIGINAL_ZCODE_PARITY_AUDIT.md) ·
[UI parity report](docs/UI_PARITY_REPORT.md) ·
[Live model tests](docs/LIVE_MODEL_TESTS.md) ·
[Release process](docs/RELEASE_PROCESS.md) ·
[Known limitations](docs/KNOWN_LIMITATIONS.md) ·
[Changelog](CHANGELOG.md)

## Project structure

```text
crates/  zcode-core · zcode-provider · zcode-tools · zcode-persistence
         zcode-agent · zcode-server · zcode-cli · zcode-terminal
         zcode-mcp · zcode-extensions
apps/desktop/   Tauri 2 shell (src-tauri, excluded from workspace defaults)
frontend/       React + Vite UI
docs/           architecture, audits, guides, release docs
screenshots/    genuine captures from the installed application
```

## License & attribution

Apache-2.0 ([LICENSE](LICENSE), [NOTICE.md](NOTICE.md)). Zcode-Rust is an
independent clean-room reimplementation inspired by the original ZCode
project (also Apache-2.0); no original source code is included.
