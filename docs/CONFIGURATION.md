# Configuration

Precedence: CLI flags > environment variables > `config.json` > defaults.

| Setting | Flag | Env | Default |
| --- | --- | --- | --- |
| Workspace | `--workspace` | — | `.` |
| Provider | `--provider` | `ZCODE_PROVIDER` | `mock` |
| Model | `--model` | `ZCODE_MODEL` | provider default (`gpt-4o-mini`, `claude-3-5-sonnet-latest`, `mock-1`) |
| Base URL | `--base-url` | `ZCODE_BASE_URL` | OpenAI/Anthropic public API |
| Permission mode | `--permission-mode` | `ZCODE_PERMISSION_MODE` | `ask` |
| Data dir | — | `ZCODE_DATA_DIR` | `%APPDATA%\\zcode-rust` / `~/.zcode-rust` |
| Server auth token | — | `ZCODE_RUST_TOKEN` | unset (localhost trust) |

`zcode-rust init` writes `<data_dir>/config.json`. API keys are read from
`OPENAI_API_KEY` / `ANTHROPIC_API_KEY` (or the configured `api_key_env`) and
are never written to disk or returned by the API.
