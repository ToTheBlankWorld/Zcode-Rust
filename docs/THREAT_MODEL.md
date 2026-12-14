# Threat Model

## Assets
Provider API keys, workspace files, session history, local server control
(agent can read/write/run within permission boundaries).

## Actors & trust boundaries
| Boundary | Trust | Controls |
|---|---|---|
| Model output → tools | **Untrusted** | Typed argument validation, workspace confinement (canonical prefix), permission gates + approvals, timeouts, output caps |
| Browser UI → local server | Trusted user, untrusted network peers | Loopback bind, optional bearer token on chat/terminal/credential/MCP-mutating/remote-exec endpoints |
| MCP servers (stdio/http) | Semi-trusted (user-configured) | Tools exposed only as `mcp__*` behind bash-level approval; schemas treated as data; HTTP URLs validated (no embedded creds, no cloud-metadata endpoints) |
| Plugins | Untrusted until declared | Metadata-only by default; subprocess tools require declared `permissions`, run argv-no-shell with scrubbed env, cwd=plugin dir, timeout+kill, output cap, approval gate, audit log. **Network is not isolated** (residual risk, see below) |
| Browser fetch (model-driven) | Untrusted target | SSRF guard: resolve-then-check every IP, block private/loopback/link-local/CGNAT unless `ZCODE_BROWSER_ALLOW_PRIVATE=1`; 1 MB cap; approval gate |
| Remote hosts | Authenticated peers | Bearer token forwarding, lease expiry, dead-host 502s, prompt content never written to audit (length only) |
| Credentials | Secret | OS keyring (Windows Credential Manager/macOS Keychain/Linux Secret Service) or env; never in SQLite/config/logs/API responses (presence booleans only) |

## Key abuse cases & mitigations
- **Path traversal / symlink escape**: canonical-prefix confinement for all
  fs tools, terminal cwd, skill reads; tested (`write_and_read_confined`).
- **Command injection**: no shell string interpolation for plugin/MCP tools
  (argv arrays); the `bash` tool is approval-gated and timeout-bounded.
- **Approval races/stale approvals**: oneshot resolution + expiry purge;
  a decided/expired id can never execute later (tested).
- **SSRF via browser_fetch/MCP URL**: IP-blocklist + metadata-host block;
  residual DNS-rebinding TOCTOU documented.
- **Secret leakage**: env/keyring only; settings endpoint drops key-like
  fields; MCP views expose env/header *keys* only; doctor prints booleans.
- **Resource exhaustion**: max_turns, tool timeouts, read/grep/glob caps,
  PTY broadcast bounds, audit-log cap, subagent concurrency clamp.
- **Unauthenticated remote execution**: server binds loopback by default;
  remote execute endpoints honor the same bearer token when configured.

## Residual risks (accepted, documented)
1. Plugin subprocesses inherit OS network access (no netns/seccomp
   isolation); treat plugin permissions as "may phone home" — only enable
   plugins you trust with network access.
2. DNS rebinding between SSRF check and connect (TOCTOU) — mitigated by
   short timeouts + redirect limits; full pinning would need IP-level dialing.
3. Single bearer token is not per-user authN/Z; suitable for local/LAN.
4. SQLite file is plaintext (sessions may contain code snippets) — protect
   the data directory with OS permissions.
