# Known Limitations

- No interactive PTY sessions; `bash` runs one-shot commands with timeouts.
- Git tool is read-only inspection (status/log/diff/branch); no checkpoints,
  worktrees, commit/PR generation.
- Providers: mock, OpenAI-compatible, Anthropic only; no account/team-plan
  resolution, coding-plan subscriptions, or OS keyring storage.
- No plugins, MCP servers, skills, subagents, bots, CUA, voice, browser-use,
  or document previews.
- Remote support is a single WebSocket chat endpoint — no relay queues,
  replay, owner leases, or multi-window host model from the original.
- Desktop is a Tauri shell around the web UI, not a port of the Electron
  host (no auto-update, scheduler, browser views, or preinstalled tools).
- Permission approvals are mode/setting based; there is no interactive
  per-call approval prompt in the UI yet (chat `ask` mode denies writes).
- Glob supports `*`/`?` only (no `**` brace expansion); grep scans common
  text extensions with a 200-hit cap.
- Server auth is a single optional bearer token; bind loopback is the default.
