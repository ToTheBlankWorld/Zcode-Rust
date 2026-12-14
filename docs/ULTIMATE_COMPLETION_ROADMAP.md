# Ultimate Completion Roadmap

| # | Task | Status |
|---|------|--------|
| 1 | Baseline verify (60 tests, fmt/clippy) | ✅ |
| 2 | Discover existing OpenRouter/Muse Ember config | ✅ `meta/muse-ember-1.1:free`, base `https://openrouter.ai/api/v1`, key in `~/.zcode/v2/provider_config.json` (len 73, never printed) |
| 3 | Transfer credential into Zcode-Rust OS keyring (in-memory only) + CLI keyring resolution | In progress |
| 4 | Provider doctor against OpenRouter (connectivity/models) | Pending |
| 5 | Live tests A–I (chat, multi-turn, codegen, tools, bugfix, approvals, cancel, errors) | Pending |
| 6 | Fresh security audit + fixes | Pending |
| 7 | Rebuild installer, install, launch installed app, live re-test, perf measure | Pending |
| 8 | Final gates, docs, commit/push, release decision | Pending |

Exact next action: transfer credential via local server credentials endpoint into Windows Credential Manager (service `zcode-rust`, user `openai`), then `provider doctor`.
