# Parity Matrix

"Verified" = automated test or built artifact in this repo.

| Capability | Status | Evidence |
| --- | --- | --- |
| Streaming chat (mock) | Verified | `mock_streams_and_echoes`, server `health_and_mock_chat` |
| Agent tool loop | Verified | `tool_loop_writes_file_then_final` |
| Approval flow (allow/deny/session/expire) | Verified | tools `approval_*`, agent `approval_event_allows_write_in_ask_mode`, persistence approvals |
| Risk classification | Verified | `risk_classification` (critical/high/medium/low) |
| Path confinement | Verified | `write_and_read_confined` |
| Unique-edit guard | Verified | `edit_requires_unique` |
| SQLite round-trip + v2 approvals | Verified | `crud_roundtrip` |
| Context compaction | Verified | `compaction_omits_middle_and_never_starts_with_tool_result` |
| Interactive PTY echo/kill/confinement | Verified | `interactive_echo_round_trip`, `cwd_escape_rejected` |
| Terminal HTTP lifecycle | Verified | server `health_and_mock_chat` (create/list/input/kill) |
| MCP stdio handshake/list/call | Verified | `stdio_handshake_list_and_call` (fake python server), `loads_original_style_configs` |
| Plugins/skills discovery | Verified | `discovers_plugins_skills_and_diagnostics`, `disabled_items_are_marked` |
| Git checkpoint/restore/worktree | Verified | `git_checkpoint_and_restore` (temp repo) |
| Subagent orchestration + concurrency cap | Verified | `subagents_bounded_parallel_echo`, `subagent_read_only_denies_writes` |
| Remote lease/heartbeat/replay/ack | Verified | `remote_lease_heartbeat_replay_ack` |
| File watcher events | Verified | `file_watcher_emits_events` |
| Subagent HTTP endpoints | Verified | `subagent_endpoints_mock` |
| Frontend production build | Verified | `npm --prefix frontend run build` |
| Tauri desktop compile | Verified | `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml` |
| Provider health/complete | Verified (trait defaults) | mock `list_models`/`health` paths in provider tests |
| Plugins code execution / marketplace | Unsupported | By design (trust model) — discovery only |
| Account/OAuth/keyring | Unsupported | Env keys only |
| CUA/browser/voice/bots | Unsupported | Out of scope |
