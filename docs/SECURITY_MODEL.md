# Security Model

Trust boundaries:

1. **Model → tools.** Model output is untrusted. Tool arguments are validated
   (typed JSON extraction), paths are confined to the workspace, writes/bash
   require permission, and every call is timeout-bounded. See
   `docs/SECURITY_REVIEW.md`.
2. **Browser → server.** The server binds loopback by default. Setting
   `ZCODE_RUST_TOKEN` requires a bearer token for chat endpoints (and the WS
   query parameter). Do not expose the port publicly without TLS + auth.
3. **Server → providers.** API keys come from the environment only; they are
   never stored in SQLite/settings or echoed by `/api/config`
   (which returns only `has_api_key: bool`).
4. **Desktop shell.** Tauri embeds the same loopback server; the webview is
   the only client. No shell access is exposed to web content beyond the
   tool API's permission checks.

Residual risks are tracked in `docs/KNOWN_RISKS.md`.
