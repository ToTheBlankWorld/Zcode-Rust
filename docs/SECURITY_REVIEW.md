# Security Review (initial pass)

Findings addressed in the current implementation:

1. **Path traversal** — every filesystem tool resolves paths through
   `confine_path`/`confine_existing`, which canonicalize the longest existing
   prefix (resolving `..` and symlinks) and require the result to stay under
   the canonical workspace root. Covered by
   `write_and_read_confined` test (`../secret.txt` is rejected).
2. **Permission model** — write/bash tools fail closed under `ask` and
   `read_only` modes; `workspace_write`/`full` or an explicit per-tool
   approval is required. Denials surface as tool results, not crashes.
3. **Command execution** — commands run via the platform shell with a hard
   timeout (default 120s, capped 600s), `kill_on_drop`, and output truncation.
4. **Network exposure** — server binds `127.0.0.1` by default; optional bearer
   token (`ZCODE_RUST_TOKEN`) gates chat endpoints; secrets are read from the
   environment only and are stripped from `PUT /api/settings`.
5. **Resource bounds** — `max_turns`, tool timeouts, 512 KiB read limit,
   32 KiB tool-output truncation, 500-path glob cap, 200-hit grep cap.
6. **Atomic writes** — file writes go to a same-directory temp file then rename.

Open items (tracked in `docs/KNOWN_LIMITATIONS.md`): no interactive PTY yet,
no OS keyring integration, bearer-token auth is the only remote-auth mechanism,
tool approval UI is not implemented, and dependency auditing
(`cargo audit`) is not yet in CI.
