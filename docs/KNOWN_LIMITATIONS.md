# Known Limitations

- **Plugins/skills are metadata-level**: discovery, enable/disable, and
  prompt listing work; plugin code is never executed and there is no
  marketplace/CDN installer. Skills are read on demand by the agent.
- **MCP is stdio-only**: streamable HTTP transport and Codex-config import
  are not implemented. MCP tools require bash-level approval in Ask mode.
- **Remote relay is single-server**: host registry, leases, heartbeat, and
  an acknowledged replay log exist, but there is no multi-hop relay,
  cross-network routing, or the original's owner/lease session admission.
- **CLI approvals**: the CLI has no interactive approver (requests are
  auto-denied); use the web/desktop UI or `--permission-mode workspace_write`.
- **Git restore semantics**: restoring a checkpoint restores files tracked
  at checkpoint time; files created after the checkpoint are not deleted.
  Destructive ops (restore/checkout) require Full mode or approval.
- **Terminal**: default Windows shell is `cmd.exe` (override with
  `ZCODE_TERMINAL_SHELL`); PowerShell works via the frontend xterm.js
  (which answers ConPTY cursor queries). One integrated terminal panel;
  no reconnect-to-detached-session persistence across server restarts.
- **Desktop**: Tauri shell embeds the server and web UI; Electron-era host
  features (auto-update, scheduler, browser views, preinstalled tools) are
  not reproduced. Installer builds need the Tauri CLI.
- **Providers**: OpenAI-compatible + Anthropic + mock. No account/team-plan
  resolution, coding-plan subscriptions, structured-output/reasoning
  parameter pass-through beyond temperature/max_tokens, or OS keyring.
- **Glob** supports `*`/`?` only; grep caps at 200 hits over common text
  extensions.
- **Server auth** is an optional single bearer token; bind loopback is the
  default. Do not expose publicly without TLS termination.
