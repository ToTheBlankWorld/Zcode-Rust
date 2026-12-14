# Original ZCode Architecture (investigation notes)

Source inspected read-only at `E:\Projects\ZCode-Original`
(remote `https://github.com/zai-org/ZCode`, branch `main`, commit `82a618d4`
"chore: sync ZCode source v4.2.0"). No files in the original were modified.

## Shape of the original

A pnpm TypeScript monorepo (~7,680 `.ts` + ~1,113 `.tsx` files) with two apps
(`apps/zcode-cli`, `apps/dev-docs`) and ~20 packages:

| Package | Role (from source layout) |
| --- | --- |
| `packages/shared` | Shared domain types, `zcode-protocol` (agent↔host protocol over stdio), platform service surface (`window.zcode`), session/task types |
| `packages/rpc` | Channel RPC with serialization, proxy channels, persistent protocol, `ISocket` transport |
| `packages/services` | The service layer (~578 TS files): `zcode-agent`, `zcode-session`, `terminal`, `git`, `fs`/`fileWatcher`, `model-provider`/`providers`, `plugins`, `skills`, `mcp-sync`, `storage`, `session`, subagents, bots, telemetry |
| `packages/provider` + `provider-node` | Provider registry/config, model selection, account provider resolution (`packages/provider/src/config/*`, `registry.ts`, `resolver.ts`) |
| `packages/client` | Agent client SDK; WebSocket + MessagePort transports; web remote-control relay protocol |
| `packages/server` | Hono HTTP + WebSocket server (`http.ts`, `entry-http.ts`, stdio entry `entry-stdio.ts`), host capability checks, remote/source-server support |
| `packages/desktop` | Electron main/preload/host/renderer (435 TS files), auto-updater, scheduler, browser views, preinstalled tools |
| `packages/ui` | React UI (~872 TSX files): app shell, chat input toolbar, Zustand stores in `src/store/`, hooks in `src/hooks/` |
| `packages/web`, `web-share`, `share-ui` | Browser app served by `packages/server`; share viewers |
| `packages/zcode-cua` | Computer-use agent over MCP (`@modelcontextprotocol/sdk`) |
| `packages/plugin-api`, `session-control`, `design-runtime`, `stream-animate`, `model-option-map` | Plugin API (zod schemas), session admission control, design tokens, streaming animation, model option mapping |

## Key flows observed in source

- Desktop main spawns the agent host over stdio; `packages/shared/src/zcode-protocol`
  defines the message protocol. Window-scoped Local Host per workspace; remote
  hosts attach over relay/WebSocket with `desktop-continuous` vs
  `web-remote-replayable` stream modes, snapshots and acknowledged queues
  (`packages/client/src/webRemoteControl*`).
- Session admission: busy/running state, `CommandInbox`, renderer optimistic
  overlay, host owner/lease checks to reject stale runs (`AGENTS.md` in original).
- Workspace identity is distinct from the workspace path
  (`workspaceIdentity?.trim() || workspacePath`); remote sessions carry
  `remoteSessionId`.
- Providers: bundled builtin provider config in
  `packages/server/src/bundledZCodeBuiltinProviderConfig.ts`; account/provider
  resolution, API-key credential store (OS keyring via `@napi-rs/keyring`),
  OAuth (`services/oauth`, `services/credential`), coding-plan subscriptions.
- Terminal: `@lydell/node-pty` platform binaries; git service with checkpoints
  and managed worktrees (`services/git/gitCheckpointService.ts`,
  `services/managed-worktree-tasks`).
- Plugins: `plugin.json` manifests (commands/agents/skills/hooks/mcpServers/
  userConfig), official marketplace `zcode-plugins-official`, CDN plugins with
  sha256 zip digests, personal git/URL sources (`CONTEXT.md` in original).

## License

Apache-2.0 (see original `LICENSE`). This repository keeps the Apache-2.0
license text and attributes the original project in `NOTICE.md`. No original
source code was copied into this repository; the Rust implementation is a
clean-room reimplementation informed by the architecture above.
