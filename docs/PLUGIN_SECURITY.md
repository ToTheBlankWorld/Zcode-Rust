# Plugin Security

## Model
Plugins are discovered from `plugin.json` manifests (workspace
`.zcode/plugins/<id>/`, user `<data>/plugins/`). Discovery alone executes
nothing. A manifest may declare `tools[]` (argv commands) which become
agent tools named `plugin__<plugin>__<tool>` **only if** capability gates
pass. Skills (`SKILL.md`) are prompt instructions only.

## Capabilities (default-deny)
Known capabilities: `exec`, `fs:read`, `fs:write`, `net`, `env`, `mcp`,
`workspace`. Unknown entries are dropped with a diagnostic.

Registration gate per tool (`zcode_extensions::tool_gate`):
1. Manifest must declare `exec`.
2. Tools declaring `"network": true` additionally require the `net`
   capability **and** explicit user opt-in `ZCODE_PLUGIN_ALLOW_NETWORK=1`.
   Without either, the tool is not registered (diagnostic recorded).

## Execution isolation actually enforced
- argv execution, **no shell** (argv[0] metacharacters rejected at discovery)
- environment scrubbed (`PATH` + `SystemRoot` on Windows only)
- cwd confined to the plugin directory
- stdin = JSON arguments, stdout capped at 64 KiB, stderr capped
- timeout (10 s default) with kill-on-drop
- normal approval gate (`plugin__*` = High risk) before every run
- audit record per execution: plugin, tool, requested/granted
  capabilities, network flag, result, approximate duration, timestamp
  (`GET /api/plugins/audit`; no argument secrets are logged)

## Not enforced (residual risk)
**Network isolation is not provided by the OS sandbox.** We evaluated
Windows AppContainer/Job Objects, Linux namespaces/seccomp/Landlock, and
macOS sandbox-exec: robust cross-platform enforcement is not available in
this codebase's dependency set without substantial unsafe/platform code.
Therefore network-capable tools are **default-deny at registration** and
even opted-in tools can reach the network — only enable plugins you trust
with network access. Filesystem writes are bounded by the plugin cwd for
the subprocess's *starting* directory, but a malicious binary can still
access absolute paths the user account can read; the approval prompt is
the control. Treat `exec` as full trust in that binary.

## Installation / removal
Installing a plugin = copying its directory into a plugins root (no code
runs), then enabling it in the UI (`POST /api/extensions/toggle`).
Removal = delete the directory; audit history remains in memory only.
No marketplace, auto-download, or auto-update of plugins exists.
