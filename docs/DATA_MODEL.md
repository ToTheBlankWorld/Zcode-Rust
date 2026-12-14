# Data Model

## Session (persisted as JSON payload in SQLite)

```text
Session { id, title, workspace, model, messages[], created_at, updated_at, total_usage }
Message { id, role(system|user|assistant|tool), content, tool_calls[], tool_call_id?, name?, usage?, created_at }
ToolCall { id, name, arguments(JSON) }
Usage { prompt_tokens, completion_tokens, total_tokens }
```

## SQLite schema (version 1, `PRAGMA user_version=1`)

- `sessions(id TEXT PK, title, workspace, model, created_at, updated_at, payload TEXT)`
  with index on `updated_at DESC`. `payload` is the full serialized `Session`,
  which keeps history/tool results intact across restarts.
- `settings(key TEXT PK, value TEXT, updated_at INTEGER)` — JSON values.

Migrations run idempotently on open (`Store::migrate`). The database lives at
`<data_dir>/zcode-rust.db` where `data_dir` defaults to `%APPDATA%\zcode-rust`
(Windows) or `~/.zcode-rust` (Linux/macOS), overridable with `ZCODE_DATA_DIR`.

## Config

`AppConfig` (workspace, data_dir, provider kind, model, base_url, api_key_env,
permission_mode, max_turns, tool_timeout_secs, temperature, max_tokens) loads
from environment first, then `<data_dir>/config.json` if present
(`zcode-rust init` writes it). API keys are never persisted.
