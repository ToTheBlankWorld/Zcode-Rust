<p align="center">
  <img src="apps/desktop/src-tauri/icons/icon.png" width="128" alt="Zcode-Rust icon" />
</p>

<h1 align="center">🦀 Zcode-Rust</h1>

<p align="center">
  <strong>A Rust-native AI coding workspace</strong><br/>
  The original ZCode experience — re-engineered in Rust.
</p>

<p align="center">
  <a href="https://github.com/ToTheBlankWorld/Zcode-Rust/actions/workflows/ci.yml"><img src="https://github.com/ToTheBlankWorld/Zcode-Rust/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache%202.0-blue.svg" alt="License: Apache 2.0" /></a>
  <img src="https://img.shields.io/badge/Rust-stable-orange" alt="Rust" />
  <img src="https://img.shields.io/badge/Tauri-2-FFC131" alt="Tauri 2" />
  <img src="https://img.shields.io/badge/Version-0.1.0--rc51-red" alt="Version 0.1.0-rc51" />
</p>

<p align="center">
  🌐 <a href="https://totheblankworld.github.io/Zcode-Rust/"><strong>totheblankworld.github.io/Zcode-Rust</strong></a>
</p>

<p align="center">
  🤖 Agent runtime &nbsp;·&nbsp; 🔌 OpenRouter live-verified &nbsp;·&nbsp; 🛠️ Real tool calling<br/>
  🖥️ Tauri desktop &nbsp;·&nbsp; 🔐 OS-keyring credentials &nbsp;·&nbsp; ✅ 80 tests passing
</p>

---

## ✨ Highlights

| | |
|---|---|
| 🦀 **Rust-native core** | Agent runtime, providers, tools, persistence, server & PTY — all Rust, one shared core for desktop, web & CLI |
| 🤖 **Live-verified AI** | Connected to the real **OpenRouter `meta/muse-ember-1.1:free`** — streaming, multi-turn memory, tool calls, bug fixing, approvals & cancellation all exercised live |
| 🎨 **ZCode-identical UI** | Same layout, spacing, typography & palette as the original (measured at the same 1936×1096 window size) — with Rust-orange accents |
| 🖼️ **Original Z icon** | The genuine ZCode Z glyph on a black→Rust-orange gradient |
| 🔐 **Secure by default** | Workspace-confined tools, expiring approvals, SSRF guards, credentials only in env/OS keyring |
| ⚡ **Fast & light** | ~18 ms CLI startup · ~34 MB idle desktop footprint |

## 📸 Screenshots

| | |
|---|---|
| ![Main window](screenshots/01-main-window.png) | ![Chat interface](screenshots/02-chat-interface.png) |
| *Main window — empty state, composer with project / permission / model selectors* | *Live conversation — Muse Ember via OpenRouter, with tool execution* |
| ![Model settings](screenshots/12-settings-models.png) | ![Terminal workspace](screenshots/08-terminal-workspace.png) |
| *Model settings — official Z.ai + custom providers, live model lists* | *Integrated PTY terminal — real cmd.exe session* |
| ![Git changes](screenshots/11-git-changes.png) | ![Boot splash](screenshots/12-boot-splash.png) |
| *Git changes panel — status, diff, stage/commit, checkpoints* | *Boot splash opening animation* |
| ![Light theme](screenshots/03-light-theme.png) | ![Installed application](screenshots/installed-live.png) |
| *Light theme (persisted across restarts)* | *Installed app with persisted live session* |

More captures: [desktop-main](screenshots/desktop-main.png) ·
[windows-desktop](screenshots/windows-desktop.png) ·
[windows-release](screenshots/windows-release.png) ·
[app icon](screenshots/app-icon.png)

## 🚀 Features

- 🤖 **Agent runtime** — bounded multi-turn loop, streaming, mid-stream
  cancellation, context compaction, usage accounting, per-turn persistence
- 🔌 **Providers** — mock · OpenAI-compatible (OpenRouter ✅ live) · Anthropic;
  profiles, model discovery, `provider doctor`, retry on 429/5xx
- 🔑 **Credentials** — environment → OS keyring (Windows Credential Manager
  verified live); presence-only APIs, never in SQLite/config/logs
- 🛠️ **Tools** — confined read/write/edit/list/glob/grep · bash · full git
  (checkpoints + restore, commit, checkout, worktrees) · SSRF-guarded browser fetch
- ✅ **Approvals** — risk classification (low→critical), expiring requests,
  allow once / allow for session / deny, persisted history + audit log
- 🖥️ **Terminal** — real PTY sessions (ConPTY) in xterm.js; ratatui TUI for the CLI
- 🧩 **MCP** — stdio + Streamable HTTP client with tools, prompts & resources
- 🧱 **Plugins & skills** — discovery, enable/disable, capability gates
  (default-deny `exec`/`net`), restricted subprocess tools with audit
- 🤝 **Subagents** — bounded-concurrency delegation, read-only by default,
  optional git-worktree isolation
- 🌐 **Remote** — host registry, leases, heartbeat, acknowledged replay log,
  authenticated cross-host execution
- 📏 **Workspace instructions** — `AGENTS.md` + `.zcode/rules/*.md` loaded into every prompt
- 💾 **Persistence** — SQLite sessions/settings/approvals with migrations;
  filesystem watcher streamed to the UI

> Partial/unsupported items (remote marketplace catalog, account/OAuth,
> multi-hop relay, Authenticode signing) are listed
> honestly in [docs/KNOWN_LIMITATIONS.md](docs/KNOWN_LIMITATIONS.md).

## 🏗️ Architecture

```text
🦀 Tauri desktop ─embeds──┐
⌨️ CLI (REPL/TUI) ────────┼─▶ 🤖 zcode-agent ──▶ 🔌 zcode-provider (mock/OpenAI/Anthropic)
🌐 React web UI ─HTTP/SSE─▶ 🖧 zcode-server ──▶ 🛠️ zcode-tools (fs/bash/git/browser/MCP/plugin)
                                                └─▶ 💾 zcode-persistence (SQLite)
        zcode-terminal (PTY) · zcode-mcp (stdio+HTTP) · zcode-extensions (plugins/skills)
        zcode-core ◀── shared types/config/errors for every crate
```

## 🧰 Technology stack

| Layer | Tech |
|---|---|
| 🦀 Backend | Rust · Tokio · Axum · Tower · rusqlite (SQLite) · reqwest/rustls · portable-pty · notify · keyring |
| 🖥️ Desktop | Tauri 2 (embedded Rust backend, NSIS installer) |
| 🎨 Frontend | React 18 · Vite · TypeScript · Tailwind CSS (shadcn-style) · Radix UI · Lucide · xterm.js |
| 🧪 Quality | cargo fmt/clippy `-D warnings` · 80 tests · cargo audit · npm audit · GitHub Actions |

## 📥 Installation (Windows)

1. Run the installer — `Zcode-Rust_0.1.0-rc51_x64-setup.exe` (unsigned;
   SmartScreen → *More info → Run anyway*):
   `apps/desktop/src-tauri/target/release/bundle/nsis/`
2. Launch **Zcode-Rust** — the embedded backend starts automatically.
3. ⚙️ **Settings** (gear, bottom-left): kind `openai-compatible`, base URL
   `https://openrouter.ai/api/v1`, model `meta/muse-ember-1.1:free`.
4. 🔑 Paste your API key under **API key (OS keyring)** → *Store key* →
   *Save as profile & activate*.
5. 💬 Start a task and chat. Data lives in `%APPDATA%\zcode-rust\` and
   survives upgrades/uninstalls.

Full guide + troubleshooting: [docs/INSTALLATION.md](docs/INSTALLATION.md) ·
verify anytime with `zcode-rust provider doctor` 🩺

## 👨‍💻 Development

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features            # 80 tests
npm --prefix frontend install
npm --prefix frontend run build
cargo run -p zcode-cli -- serve --port 3030 --frontend frontend/dist
cargo run -p zcode-cli -- provider doctor        # binary: zcode-rust
cd apps/desktop/src-tauri
npx --yes @tauri-apps/cli@^2 build --bundles nsis   # installer
```

## 🔒 Security

Untrusted model output is contained: validated tool arguments,
workspace-confined paths, permission gates with expiring approvals,
timeout-bounded commands, SSRF-guarded fetching, loopback-bound server
with optional bearer token, and credentials that never touch disk files,
logs, or API responses. Details: [docs/THREAT_MODEL.md](docs/THREAT_MODEL.md) ·
[docs/PLUGIN_SECURITY.md](docs/PLUGIN_SECURITY.md) ·
[docs/FINAL_SECURITY_AUDIT.md](docs/FINAL_SECURITY_AUDIT.md)

## 📚 Documentation

[✨ Features](docs/FEATURES.md) ·
[📥 Installation](docs/INSTALLATION.md) ·
[🏗️ Architecture](docs/ARCHITECTURE.md) ·
[🔍 Parity audit](docs/ORIGINAL_ZCODE_PARITY_AUDIT.md) ·
[🎨 UI parity report](docs/UI_PARITY_REPORT.md) ·
[🤖 Live model tests](docs/LIVE_MODEL_TESTS.md) ·
[🚀 Release process](docs/RELEASE_PROCESS.md) ·
[⚠️ Known limitations](docs/KNOWN_LIMITATIONS.md) ·
[📝 Changelog](CHANGELOG.md)

## 📁 Project structure

```text
🦀 crates/   zcode-core · zcode-provider · zcode-tools · zcode-persistence
             zcode-agent · zcode-server · zcode-cli · zcode-terminal
             zcode-mcp · zcode-extensions
🖥️ apps/desktop/  Tauri 2 shell (src-tauri)
🎨 frontend/      React + Vite UI
📚 docs/          architecture, audits, guides, release docs
📸 screenshots/   genuine captures from the installed application
```

## 📦 Release status

- **Current:** `v0.1.0-rc51` — live-verified against OpenRouter/Muse Ember 1.1
- **Installer:** unsigned Authenticode (no signing certificate in this
  environment); signed in-app updates are live since rc18 via GitHub Releases
- **Attribution:** Apache-2.0 ([LICENSE](LICENSE), [NOTICE.md](NOTICE.md)) —
  an independent clean-room reimplementation inspired by the original
  ZCode project (also Apache-2.0); no original source code is included,
  the app icon is a recolored derivative of the original artwork.

---

<p align="center">🦀 Built in Rust · 🖥️ Tauri · 🤖 Muse Ember via OpenRouter · 🔐 Secure by default</p>
