# Live Model Tests — OpenRouter / Muse Ember 1.1

Executed against the **real OpenRouter API** (no mocks) from Zcode-Rust
(CLI + server), using the credential already configured in the user's
existing ZCode installation (`~/.zcode/v2/provider_config.json`,
provider `openrouter`), transferred into the OS keyring
(Windows Credential Manager, service `zcode-rust`, user `openai`) without
printing it. Model identifier discovered from that configuration:
**`meta/muse-ember-1.1:free`**, endpoint **`https://openrouter.ai/api/v1`**
(verified against the installed ZCode runtime template
`baseUrl: https://openrouter.ai/api`).

Approx. live requests used: ~20 (free-tier model).

| Test | Result | Evidence |
|---|---|---|
| A Connectivity | ✅ | `provider doctor`: auth ok, **434 models** listed incl. `meta/muse-ember-1.1:free`; credential from keyring only |
| B Conversation | ✅ | CLI streamed reply "Hello, I'm Muse Ember, running as Zcode-Rust." (usage reported) |
| C Multi-turn (3 msgs) | ✅ | REPL session remembered "favorite color is teal" across turns; model also spontaneously used list_dir/grep/read/glob tools correctly |
| D Code generation | ✅ | `reverse_words.py` written via tool, ran: output `olleh`/`dlrow` verified on disk |
| E Tool calling + F Bug fixing | ✅ | Temp repo `main.py` with `total -= price*qty` bug: model listed files, read, grepped `calculate_total`, diagnosed precisely, `edit_file` fixed to `+=`, ran `python test_main.py` → ALL TESTS PASS (independently re-run by the harness) |
| G Approvals (live) | ✅ | Server Ask mode: `write_file` triggered `approval_requested` (risk medium) over SSE; **allow_once → file created with exact content**; **deny → file absent** |
| H Streaming + cancellation | ✅ after fix | First live attempt exposed a defect: cancel did not stop an in-flight stream (38 s). Fixed by aborting the provider future (regression test `cancellation_aborts_inflight_stream`, 0.22 s). Re-test live: cancel at 9.26 s → stream ended 9.34 s with `cancelled` error event |
| I Invalid credentials | ✅ | Disposable invalid key: clean `401 Unauthorized` error, marker string verified **absent** from output |
| Rate limit / network interruption | ✅ via fake server | 429→retry success tested against local fake OpenAI server (`openai_retry_and_passthrough_fields`); no live rate-limit was provoked |

Capability notes for `meta/muse-ember-1.1:free` via OpenRouter:
streaming SSE ✅, OpenAI-style tool calls ✅ (multiple sequential calls),
usage reporting ✅. `reasoning_effort`/`response_format` are passed
through when configured (untested against this model specifically — not
required for the flows above).
