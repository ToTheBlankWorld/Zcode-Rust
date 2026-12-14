# Parity Matrix

Acceptance view of `docs/FEATURE_INVENTORY.md`. "Verified" means an automated
test or a built artifact exercises it in this repository.

| Capability | Status | Evidence |
| --- | --- | --- |
| Streaming chat (mock provider) | Verified | `mock_streams_and_echoes`, server `health_and_mock_chat` |
| Agent tool loop (write → continue → answer) | Verified | `tool_loop_writes_file_then_final` |
| Permission denial becomes tool result | Verified | `denied_tool_becomes_tool_result_not_crash` |
| Workspace path confinement | Verified | `write_and_read_confined` |
| Unique-edit guard | Verified | `edit_requires_unique` |
| SQLite session/settings round-trip | Verified | `crud_roundtrip` |
| HTTP sessions/chat/SSE | Verified | server integration test |
| CLI run/chat/serve/sessions/tools/doctor | Verified (manual + build) | `cargo run -p zcode-cli -- --help`, `--prompt` smoke run |
| Frontend production build | Verified | `npm --prefix frontend run build` |
| Tauri desktop build | Verified (cargo check) | `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml` passes; full installer build needs the Tauri CLI (see apps/desktop/README) |
| Interactive PTY terminals | Planned | Only one-shot `bash` tool today |
| Plugins / MCP / skills | Planned | Not implemented |
| Remote relay with replay/leases | Planned | Basic WS chat only |
| Account/OAuth/keyring | Unsupported | Env API keys only |
