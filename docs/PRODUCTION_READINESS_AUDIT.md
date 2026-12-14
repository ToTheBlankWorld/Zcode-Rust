# Production Readiness Audit

Baseline verified at commit `603e495` (2026 session):

- `cargo fmt --all -- --check` ✅
- `cargo clippy --workspace --all-targets --all-features -- -D warnings` ✅
- `cargo test --workspace --all-features` ✅ **28 passed, 0 failed**
- `npm --prefix frontend run build` ✅
- `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml` ✅

## Findings (baseline)

| # | Severity | Finding | Status |
|---|----------|---------|--------|
| F1 | **High** | Desktop app never started its embedded backend: the frontend made no Tauri IPC call and the shell had no startup hook, so the UI loaded but every API call failed with "server offline" unless the user ran `zcode-rust serve` separately. | Fixed in Milestone A (setup-hook autostart + idempotent guard + frontend health retry) |
| F2 | Medium | `start_backend` workspace defaulted to `"."` relative to the process cwd (unreliable for GUI apps). | Fixed: falls back to `current_dir()` |
| F3 | Medium | `start_backend` backend errors were swallowed (`let _ =`). | Fixed: logged |
| F4 | Medium | MCP streamable-HTTP transport missing (stdio only). | **Fixed (C)**: Streamable HTTP client + fake-server test |
| F5 | Medium | Plugins metadata-only. | **Fixed (D)**: permissioned restricted-subprocess tools; network isolation remains a documented residual risk |
| F6 | Medium | Credentials only from environment; no OS keyring. | **Fixed (E)**: keyring crate (platform-native), Windows CM round-trip verified |
| F7 | Low | Provider retry/params/health missing. | **Fixed (F)**: retry, reasoning_effort/response_format, `/api/providers/health` |
| F8 | Low | No cross-host execution routing. | **Fixed (G)**: A→B execute-local routing + dedup, tested with two servers |
| F9 | Low | No browser tool/TUI/light theme. | **Fixed (H/I/K)**: SSRF-guarded browser_fetch, ratatui TUI, persisted light/dark theme |
| F10 | Info | Installer/signing/auto-update. | **Partially fixed (J)**: NSIS built + install/launch/uninstall verified; unsigned (no cert), no auto-update |

## Milestone A — desktop launch results (verified by execution)

Built `apps/desktop/src-tauri/target/debug/zcode-desktop.exe` with
`cargo build` and launched it on Windows:

- Window opens titled "Zcode-Rust", responding, UI loads (debug builds use
  the Vite dev URL per Tauri convention; the release build embeds
  `frontend/dist`).
- Embedded backend auto-starts from the Tauri setup hook: `GET
  /api/remote/hosts` n/a — `GET /health` returns ok and `POST
  /api/sessions` succeeds against the desktop-spawned server without any
  separately running `zcode-rust serve`.
- Screenshot: `screenshots/windows-desktop.png` (PrintWindow capture of the
  real Tauri window; CopyFromScreen renders WebView2 black due to GPU
  acceleration, PrintWindow with PW_RENDERFULLCONTENT works).
- Clean shutdown: closing the window exits the process and frees port 3030.
- Frontend now retries `/health` for ~6s on startup (backend bind latency)
  and defensively invokes `start_backend` over Tauri IPC when present.

Real-provider desktop test: **unverified** — no provider credentials are
configured in this environment; the mock provider was used. Configure a key
via env/settings and repeat to verify a live model round-trip.

## Verification method

All claims in this audit were produced by executing the commands above and
by launching the actual Tauri binary (Milestone A records the results).
