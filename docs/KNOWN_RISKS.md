# Known Risks

- **Provider API drift**: OpenAI-compatible and Anthropic streaming parsers
  follow the documented SSE shapes; minor protocol changes in upstream APIs
  can break tool-call reassembly. Mitigation: tolerant parsing + mock tests.
- **Windows path semantics**: canonicalization (`\\?\` prefixes) is handled
  by comparing canonical workspace prefixes; unusual junction/symlink setups
  should be re-tested on each platform.
- **Shell differences**: the `bash` tool uses `cmd /C` on Windows and `sh -c`
  elsewhere; commands are not portable across platforms.
- **SQLite concurrency**: a single `Mutex<Connection>` serializes access; fine
  for a local agent, not for multi-process writers.
- **No PTY yet**: long-running interactive commands (REPLs, TUIs) are not
  supported; one-shot commands have hard timeouts.
- **Token auth only**: suitable for localhost/trusted LAN use; do not expose
  the server to the public internet without a TLS-terminating proxy.
