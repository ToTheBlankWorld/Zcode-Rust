# Security Testing

Automated regression tests (in `cargo test --workspace`):

| Test | Invariant |
|---|---|
| `write_and_read_confined` | `../` traversal rejected; Ask mode denies writes without approver |
| `edit_requires_unique` | Ambiguous edits rejected |
| `approval_allow_once_and_deny`, `approval_manager_decide_and_session_allow`, `approval_timeout_denies` | Denied/expired approvals never execute; stale decide fails |
| `risk_classification` | `rm -rf` → critical, `git push` → high |
| `cwd_escape_rejected` (terminal) | PTY cwd outside workspace rejected |
| `browser_fetch_local_and_ssrf_block` | Loopback fetch blocked by default; scripts stripped when allowed |
| `http_url_validation_blocks_metadata_and_credentials` | MCP URL validation |
| `unpermissioned_plugin_tools_are_dropped` | Plugin tools without declared permissions never register |
| `plugin_tool_timeout_kills` | Hung plugin subprocess is killed at timeout |
| `resolve_env_wins_over_store`, `memory_store_roundtrip`, `keyring_roundtrip_when_enabled` (gated) | Credential resolution order; real Windows Credential Manager round-trip with `ZCODE_TEST_KEYRING=1` |
| `remote_lease_heartbeat_replay_ack`, `multi_host_routing_and_dedup` | Lease expiry prunes hosts; dead hosts 502; event dedup by id |

Dependency audit: CI runs `rustsec/audit-check` on every push.

Manual checks worth repeating per release:
- `zcode-rust doctor` prints credential *presence* only.
- `GET /api/mcp/servers` shows env/header **keys**, never values.
- Server binds `127.0.0.1` unless `--host` is explicitly changed; chat and
  mutating endpoints honor `ZCODE_RUST_TOKEN`.
