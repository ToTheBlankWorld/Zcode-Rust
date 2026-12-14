# Execution Flows

## Agent turn (implemented)

1. User text appended to the session; title derived from first message.
2. System prompt (workspace-aware) + session messages build a `ChatRequest`
   with tool specs from the registry.
3. Provider streams `StreamChunk`s; text deltas are forwarded as
   `AgentEvent::TextDelta` while the stream is consumed.
4. Tool calls are validated against the registry, checked against the
   permission mode, and executed sequentially by `ToolContext` (timeout +
   cancellation). Results are appended as `role=tool` messages — failures
   become tool results, never crashes (see agent test
   `denied_tool_becomes_tool_result_not_crash`).
5. Loop continues until the model answers without tool calls, `max_turns` is
   reached, or cancellation fires. The session is persisted after every turn.

## Server chat (SSE)

`POST /api/sessions/:id/chat` spawns the agent run, bridges `AgentEvent`s to
an mpsc channel, and serves them as Server-Sent Events (`event: agent`).
`POST /api/sessions/:id/cancel` trips the per-session `CancelToken`.

## CLI

`zcode-rust --prompt "..."` runs one turn; `chat` runs a stdin REPL;
`serve` starts the same Axum router used by the desktop shell.

## Original flows not yet reproduced

stdio agent-host protocol (`zcode-protocol`), window-scoped local hosts,
relay with acknowledged replayable queues, owner/lease admission, and
managed-worktree checkpoints. See `docs/MIGRATION_STRATEGY.md`.
