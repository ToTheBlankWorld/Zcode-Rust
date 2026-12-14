# Installation & Setup

## Windows (recommended)
1. Run `Zcode-Rust_0.1.0_x64-setup.exe` (unsigned — Windows SmartScreen may
   warn; choose "More info → Run anyway" for this release candidate).
2. Launch **Zcode-Rust** from the Start Menu. The embedded Rust backend
   starts automatically; no separate server or Vite dev server is needed.
3. User data lives in `%APPDATA%\zcode-rust\` (SQLite DB + config) and
   survives upgrades/uninstalls.

## Provider setup (2 minutes)
1. Open **Settings** (gear, bottom-left) → *Provider & model*.
2. Kind `openai-compatible`, Base URL `https://openrouter.ai/api/v1`
   (for OpenRouter), Model e.g. `meta/muse-ember-1.1:free`.
3. Under **API key (OS keyring)**, paste your key → **Store key**.
   It goes to Windows Credential Manager — never to disk files or the UI.
   (Env vars `OPENAI_API_KEY`/`ANTHROPIC_API_KEY` override the keyring.)
4. **Save as profile & activate**, then start a new task and chat.

## Verify your setup
```powershell
zcode-rust provider doctor   # connectivity + models, no secrets printed
zcode-rust --prompt "Say hello"
```

## Troubleshooting
- **UI says "offline"**: the embedded backend failed to start — check no
  other process holds port 3030 (`ZCODE_DESKTOP_PORT=3031 zcode-desktop.exe`
  to move it), then relaunch.
- **401 from provider**: key missing/invalid — re-store it in Settings →
  API key, or set the env var and restart. `provider doctor` shows
  presence (env/keyring) without values.
- **Writes denied**: permission mode is "Ask before changes" — approve the
  card in chat, choose "Allow for session", or switch the composer
  selector to "Auto-approve edits" in a trusted workspace.
- **Terminal shows C:\Windows**: cwd + verbatim-path issue is fixed in
  current builds; set `ZCODE_TERMINAL_SHELL` (e.g. `powershell.exe`) if desired.

## Development setup
Prereqs: Rust stable, Node 20+. 
```powershell
cargo test --workspace --all-features
npm --prefix frontend install; npm --prefix frontend run build
cargo run -p zcode-cli -- serve --port 3030 --frontend frontend/dist
# desktop dev: npm --prefix frontend run dev  (then cargo tauri dev / run the debug exe)
```
