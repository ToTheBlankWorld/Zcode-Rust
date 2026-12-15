# Parity Matrix

"Verified" = automated test or an actually-launched artifact in this repo.

| Capability | Status | Evidence |
| --- | --- | --- |
| Streaming chat (mock) | Verified | `mock_streams_and_echoes`, server tests |
| Agent tool loop + compaction | Verified | agent tests incl. `compaction_*` |
| E2E coding workflows (understand/feature/bugfix/approval/git/recovery/subagent) | Verified | `crates/zcode-agent/tests/e2e_workflows.rs` (7 scenarios, temp repos) |
| Approval flow (allow/deny/session/expire/risk) | Verified | tools + agent + E2E tests |
| Path confinement / unique-edit | Verified | tools tests |
| Interactive PTY echo/resize/kill/confinement | Verified | terminal tests (real ConPTY shell) |
| Terminal HTTP lifecycle | Verified | server test |
| MCP stdio handshake/list/call + manager | Verified | fake python server tests |
| MCP Streamable HTTP handshake/list/call + session header | Verified | fake Axum server test `http_transport_handshake_list_and_call` |
| MCP URL validation (metadata/creds) | Verified | `http_url_validation_blocks_metadata_and_credentials` |
| Plugin discovery + permissioned subprocess exec/timeout | Verified | extensions + tools tests |
| Unpermissioned plugin tools dropped | Verified | `unpermissioned_plugin_tools_are_dropped` |
| Git checkpoint/restore/worktree/commit | Verified | temp-repo tests |
| Subagents + concurrency cap + read-only | Verified | agent tests + server endpoints test |
| Remote lease/heartbeat/replay/ack + dedup | Verified | server tests |
| Multi-host execution routing A→B + dead-host 502 | Verified | `multi_host_routing_and_dedup` (two real servers) |
| Browser fetch + SSRF block | Verified | `browser_fetch_local_and_ssrf_block` |
| File watcher events | Verified | `file_watcher_emits_events` |
| Credentials: memory/env resolution | Verified | provider credential tests |
| Credentials: real Windows Credential Manager | Verified (gated) | `ZCODE_TEST_KEYRING=1 cargo test -p zcode-provider keyring_roundtrip` passes on Windows |
| Provider retry + reasoning/structured passthrough | Verified | fake OpenAI server test (429→200) |
| CLI TUI state machine + non-TTY fallback | Verified | cli tests + live fallback run |
| Desktop debug launch (window/backend/shutdown) | Verified | launched `zcode-desktop.exe`; screenshot `screenshots/windows-desktop.png` |
| Desktop release launch (embedded UI, server ok) | Verified | launched release exe; `screenshots/windows-release.png` |
| NSIS install → launch → uninstall | Verified | silent install/uninstall exit 0, installed app healthy |
| Frontend production build | Verified | `npm run build` |
| Live provider round-trip | **Unverified** | No credentials in this environment (mock used) |
| Plugin network isolation | Unsupported | Subprocess tools have env/timeout/cwd limits; network NOT isolated |
| Account/OAuth/keyring-login flows | Unsupported | Env/keyring-held API keys only |
| CUA / browser screenshots / voice / bots | Unsupported | Out of scope |
| Signed installer / auto-update | Partial | NSIS unsigned (no Authenticode cert); signed auto-update live since rc18 (Ed25519; upgrades exercised) |
