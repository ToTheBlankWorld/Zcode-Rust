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
| F4 | Medium | MCP streamable-HTTP transport missing (stdio only). | Milestone C |
| F5 | Medium | Plugins metadata-only (no execution path, not even permissioned subprocess tools). | Milestone D (restricted subprocess tools) |
| F6 | Medium | Credentials only from environment; no OS keyring. | Milestone E |
| F7 | Low | Provider has no retry, structured-output/reasoning pass-through, or health endpoint. | Milestone F |
| F8 | Low | Remote relay is single-server registry only; no cross-host execution routing. | Milestone G |
| F9 | Low | No browser tool; no CLI TUI; no light theme. | Milestones H/I/K |
| F10 | Info | Installer/signing/auto-update not built (needs Tauri CLI + cert). | Milestone J (documented) |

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
