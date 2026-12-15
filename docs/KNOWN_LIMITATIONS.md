# Known Limitations

- **Live provider round-trip unverified in this environment** — no API
  credentials were available; providers are verified against fake servers
  implementing the same wire protocols (SSE streaming, tool calls, retries).
- **Plugin subprocess network access is not isolated** (no netns/seccomp):
  enforced limits are argv-no-shell, scrubbed env, plugin-dir cwd, timeout
  kill, output cap, approval gate, audit log. Only enable plugins you trust
  with network access. No marketplace/installer; install = copy a directory
  into `.zcode/plugins/` (or the user plugins root).
- **MCP Streamable HTTP**: POST-based client with session-id handling and
  SSE-response parsing; server-initiated GET streams/reconnect are not
  maintained (requests still work). Stdio is the primary transport.
- **Remote routing is point-to-point**:-register a host (with the bearer
  token forwarded to its `/api/remote/execute-local`), execute read-only
  subagent tasks there. No multi-hop relay, discovery, or owner-lease
  session admission like the original. Servers should stay on loopback/LAN
  with `ZCODE_RUST_TOKEN` set when exposed beyond localhost.
- **Browser tool** fetches and strips HTML to text (no JS execution, no
  screenshots, no form interaction, no cookie sessions). Computer-use/OS
  automation is not implemented.
- **CLI approvals** auto-deny in TUI/REPL (no interactive approver);
  approve via web/desktop UI or use `--permission-mode workspace_write`.
  TUI falls back to the REPL when stdout is not a TTY.
- **Desktop**: debug builds load the Vite dev URL (run
  `npm --prefix frontend run dev`); release builds embed the frontend.
  NSIS installer is **unsigned** (no Authenticode certificate in this
  environment); in-app signed auto-update is live since rc18. User data lives in
  `%APPDATA%\zcode-rust` and survives uninstall/upgrade by design.
- **Providers**: OpenAI-compatible + Anthropic + mock. Anthropic ignores
  `reasoning_effort`/`response_format`. No account/team-plan resolution.
- **Git restore** does not delete files created after the checkpoint.
- **Glob** supports `*`/`?` only; grep caps at 200 hits.
