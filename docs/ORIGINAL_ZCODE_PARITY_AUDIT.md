# Original ZCode Parity Audit

Method: inspected the original source (`packages/ui`, `packages/desktop`,
`packages/services`, `packages/server`, `DESIGN.md`, `styles.css` tokens),
launched the installed original app (v4.2.0) and captured its main window
(1936×1096, kept outside the repo), and compared against Zcode-Rust running
from its installed build. Classifications: **MATCHED** (works equivalently),
**PARTIALLY**, **MISSING**, **DIFFERENT** (works, different mechanism),
**N/A**.

## Visual / layout (measured from screenshots)

| Aspect | Original | Zcode-Rust (after this pass) | Class |
|---|---|---|---|
| Window shell | Near-black page, inset rounded main panel + sidebar panel, 10px gaps | Same structure: `--bg` page, 10px shell padding/gaps, 12px-radius sidebar/main/pane panels | MATCHED |
| Sidebar width | ~290px / 1936 (≈15%) | 288px fixed (22% at 1296px window) | PARTIALLY (proportion at small windows) |
| Sidebar top | Logo + back/forward | Z logo box + back/forward (session history) | MATCHED |
| Nav | New task (Ctrl+N), Automations, Plugin Marketplace | New task (Ctrl+N ✓), Files, Plugins & skills, MCP servers, Terminal (Automations/Marketplace approximated by Plugins tab) | PARTIALLY |
| Task list | Grouped by project, search/filter icons, relative times (`7d`) | Grouped by workspace with folder icons, search input, relative times (`5m`, `7d`) | MATCHED |
| Sidebar footer | User chip + layout icon + gear | Connection dot + "Local server", theme toggle, gear (opens Settings pane) | PARTIALLY (no account chip — local-first) |
| Empty state | Centered greeting, faint Z watermark, suggestion chips | Time-of-day greeting, chips (Repo tour/Bug fix/Review/Checkpoint fill composer); watermark attempted and removed (rendered as blocks) | PARTIALLY |
| Composer | Card with "Select project" row, textarea, `+`, permission selector ("Ask before changes"), model selector, mic, circular send | Card with workspace select row, textarea, `+` (opens Files), permission select, model input w/ profile datalist, circular send/cancel. No mic/attachments | PARTIALLY |
| Chat rendering | Markdown (streamdown/KaTeX), tool cards, diffs | Minimal safe Markdown (fences/bold/code/headings, React nodes only), tool cards; no diff view/KaTeX | PARTIALLY |
| Right side pane | Animated resizable side pane (terminal, browser, plan, subagents…) | Fixed 372px tabbed pane: Files/Terminal/Tools/MCP/Plugins/Settings/Updates | PARTIALLY |
| Settings | Full-page settings (providers, account, coding plan…) | Settings tab: provider kind/model/base URL, profiles activate, OS-keyring credentials, workspace + permission persisted | PARTIALLY |
| Colors/type | Zai Light/Dark tokens, `text-ui-*` scale, dense calm | Near-black zinc palette matching measured screenshots; CSS-variable light/dark themes; 14px base UI text | PARTIALLY (no Zai variants, no token system) |
| Icons | Lucide set | Inline SVG icon set (same visual language, stroke style) | MATCHED (subset) |
| Window controls | Custom overlay (Win/Linux) | Native Tauri decorations | DIFFERENT |

## Core functionality

| Feature | Original location | Rust status |
|---|---|---|
| Agent loop, streaming, multi-turn, cancellation | `packages/services/zcode-agent` | MATCHED (state machine, abort-mid-stream proven live) |
| Sessions/tasks grouped by project, persistence | `packages/services/session`, `zcode-session` | MATCHED (SQLite; grouping/search/rename/delete in UI) |
| Providers + model selection | `packages/provider`, `server/bundled…` | PARTIALLY (OpenAI-compat incl. OpenRouter live-verified, Anthropic, mock; profiles; no account/team-plan resolution) |
| API keys | OS keyring (`@napi-rs/keyring`) | MATCHED (env → OS keyring; presence-only APIs) |
| File tools / search | `services/fs`, `fileWatcher` | MATCHED (confined read/write/edit/list/glob/grep + watcher WS) |
| Terminal | `services/terminal` + xterm | MATCHED (real PTY, resize, kill; xterm.js) |
| Git + checkpoints + worktrees | `services/git` | PARTIALLY (status/log/diff/branch/checkpoint/restore/commit/checkout/worktree tools; no dedicated Git UI panel beyond Tools tab) |
| Approvals | composer permission modes + dialogs | MATCHED at engine level (risk, expiry, allow once/session/deny, persisted history) + UI cards; original's richer mode switch approximated by composer select |
| MCP | `services/mcp-sync`, official MCP | MATCHED for stdio + Streamable HTTP client/manager (original also syncs config files — we read the same locations) |
| Plugins | `packages/plugin-api`, marketplace, extension host | PARTIALLY (discovery/metadata/enable-disable + permissioned subprocess tools; **no marketplace, no code-install, no UI plugins**) |
| Skills | `services/skills` | PARTIALLY (SKILL.md discovery + prompt listing + on-demand read; no auto-matching) |
| Subagents | `services/subagents` | PARTIALLY (bounded orchestration API + read-only allowlist + worktree isolation; no directory UI) |
| Remote hosts/relay | `packages/client` relay, server remote | PARTIALLY (registry/leases/heartbeat/replay/dedup + cross-host execute; no multi-hop relay or owner-lease admission) |
| Browser use / CUA | `packages/zcode-cua`, browser-use in ui | MISSING (only SSRF-guarded `browser_fetch` text tool; no JS automation/screenshots/OS control) |
| Automations (cron etc.) | `services/session/automation*` | MISSING |
| Account/OAuth/coding plans | `services/oauth`, `coding-plan-subscription` | MISSING (by design: local-first, API-key profiles) |
| Notifications/toasts | ui store | PARTIALLY (status line + inline errors; no toast system) |
| Keyboard shortcuts | New task Ctrl+N etc. | PARTIALLY (Ctrl+N, Esc cancel, Enter send; no command palette) |
| Updates | desktop autoUpdater | IMPLEMENTED (signed updater live since rc18, upgrades exercised; installer unsigned) |

## Prioritised remaining work (not done here)
1. Markdown/diff depth (syntax highlighting, diff viewer) — PARTIALLY now.
2. Git changes panel UI (diff/status view) using existing git tools.
3. Marketplace/installable plugins with the existing capability gate.
4. Remote UI (hosts list/routing controls) over existing APIs.
5. Authenticode certificate for the installer (owner secret). Production updater keypair + endpoint already live since rc18.
