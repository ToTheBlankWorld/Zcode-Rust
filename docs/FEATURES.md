# Features

Implemented and verified (tests + live runs; see `docs/PARITY_MATRIX.md`):

- Rust-native agent runtime: multi-turn streaming conversations, tool
  calling, context compaction, cancellation (aborts in-flight streams),
  usage accounting, per-turn persistence.
- Providers: mock, OpenAI-compatible (OpenRouter live-verified with
  `meta/muse-ember-1.1:free`), Anthropic; provider profiles, model
  selection, health checks (`provider doctor`), retry on 429/5xx.
- Credentials: environment → OS keyring (Windows Credential Manager
  verified live); presence-only APIs; never in SQLite/config/logs.
- Tools: confined read/write/edit/list/glob/grep, bash with timeout,
  git (status/log/diff/branch, checkpoints+restore, commit, checkout,
  worktrees), SSRF-guarded browser_fetch, plugin subprocess tools,
  MCP bridge tools.
- Approvals: risk classification, expiring requests, allow once /
  allow for session / deny, persisted history + audit log.
- Interactive PTY terminal (ConPTY) with xterm.js, resize, kill.
- MCP client: stdio + Streamable HTTP, server management, discovery.
- Plugins & skills: discovery, enable/disable, capability gates
  (default-deny `exec`/`net`), restricted subprocess execution.
- Subagents: bounded concurrency, read-only allowlist by default,
  optional git-worktree isolation, ordered aggregation.
- Remote: host registry, leases, heartbeat, acknowledged replay log
  with dedup, authenticated cross-host execution.
- Persistence: SQLite sessions/settings/approvals (schema v2 migrations).
- Surfaces: Tauri desktop (embedded backend autostart), web UI with
  original-style layout (nav sidebar, grouped tasks, composer with
  project/permission/model selectors, right pane tabs, dark/light
  themes), CLI REPL + ratatui TUI + one-shot mode.
- Installer: Windows NSIS (unsigned), upgrade-safe data handling,
  signed in-app updater live since rc18 (production Ed25519 keypair,
  GitHub Releases endpoint; rc18→rc19→rc20 upgrades exercised).

Partial / unsupported: see `docs/KNOWN_LIMITATIONS.md` and
`docs/ORIGINAL_ZCODE_PARITY_AUDIT.md` (marketplace, automations,
account/OAuth, browser automation/CUA, multi-hop relay, signed releases).
