# Provider Guide

Three provider kinds are built in (`--provider`):

- **mock** — offline deterministic provider. Echoes the last user message,
  emits two text deltas, reports 15 tokens. Tests script it with
  `ScriptedResponse::text` / `::tool`. No key needed; ideal for development.
- **openai** — any OpenAI-compatible `/chat/completions` + `/models` API with
  SSE streaming and tool calls. Works for OpenAI, Azure OpenAI (via base URL),
  DeepSeek, Zhipu GLM-compatible endpoints, Ollama (`/v1`), LM Studio, vLLM,
  etc. Set `--base-url` to the `/v1` root and the key via `OPENAI_API_KEY`.
- **anthropic** — Anthropic Messages API (`/v1/messages`, SSE
  `content_block_delta` text + `tool_use` blocks). Key via `ANTHROPIC_API_KEY`.

Reasoning/tool parameters: OpenAI-compatible requests send `tools` in function
form; Anthropic sends `tools` with `input_schema`. Temperature and max tokens
come from `AppConfig`. Provider errors map to `ProviderError` (HTTP/Auth/
Parse/Io) and surface as agent `error` events.

Adding a provider: implement `ModelProvider` (`name`, `supports_tools`,
`stream`, optional `list_models`) in `crates/zcode-provider/src/lib.rs` and
register it in `build_provider`.
