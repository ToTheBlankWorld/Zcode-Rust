# Known Limitations

- **Live provider verification** covers OpenAI-compatible streaming/tool
  calls against a real OpenRouter model; Anthropic and other endpoints are
  verified against wire-compatible fake servers (SSE streaming, tool calls,
  retries), not live accounts.
- **Plugin subprocess network access is not isolated** (no netns/seccomp):
  enforced limits are argv-no-shell, scrubbed env, plugin-dir cwd, timeout
  kill, output cap, approval gate, audit log. Only enable plugins you trust
  with network access. Install is from a local folder (Settings → Plugins);
  there is no remote marketplace catalog.
- **MCP Streamable HTTP**: POST-based client with session-id handling and
  SSE-response parsing; server-initiated GET streams/reconnect are not
  maintained (requests still work). Stdio is the primary transport.
- **Remote routing is point-to-point**:-register a host (with the bearer
  token forwarded to its `/api/remote/execute-local`), execute read-only
  subagent tasks there. No multi-hop relay, discovery, or owner-lease
  session admission like the original. Servers should stay on loopback/LAN
  with `ZCODE_RUST_TOKEN` set when exposed beyond localhost.
- **Browser tool** fetches and strips HTML to text (no JS execution, no
  screenshots, no form interaction, no cookie sessions). **Computer Use**
  is Windows-only (GDI screenshot + gated mouse/keyboard input); other
  platforms report unsupported.
- **CLI approvals** are interactive: the REPL/one-shot CLI prompts on a TTY
  (`y` once / `a` for session / anything else denies) and the TUI resolves
  with `y`/`a`/`n` keys; non-TTY stdin fails closed (deny). TUI falls back
  to the REPL when stdout is not a TTY.
- **Desktop**: debug builds load the Vite dev URL (run
  `npm --prefix frontend run dev`); release builds embed the frontend.
  NSIS installer is **unsigned** (no Authenticode certificate in this
  environment); in-app signed auto-update is live since rc18. User data lives in
  `%APPDATA%\zcode-rust` and survives uninstall/upgrade by design.
- **Providers**: OpenAI-compatible + Anthropic + mock. Anthropic ignores
  `reasoning_effort`/`response_format`. No account/team-plan resolution.
- **Git restore** does not delete files created after the checkpoint; the
  restore dialog previews those untracked files before you confirm.
- **Glob** supports `**`, `*`, `?`, and character classes; bare patterns
  match file names at any depth. Grep caps at 200 hits.
