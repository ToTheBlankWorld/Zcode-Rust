# Release Hardening Plan — v0.1.0

Baseline at `4223997`: fmt/clippy clean, **52 tests pass**, frontend builds,
Tauri check + release NSIS build pass, Windows desktop (debug+release)
launched and verified, installer install/uninstall verified.

Dependency order (each milestone: implement → test → docs/README → commit → push → verify):

| # | Milestone | Acceptance |
|---|-----------|------------|
| H1 | Provider diagnostics (`zcode-rust provider doctor`) + gated real-provider tests | Doctor runs offline-safe, prints no secrets; real tests skip visibly without env keys, run when present |
| H2 | Plugin capability model (default-deny `exec`/`net`, audit fields, PLUGIN_SECURITY.md) | Unpermissioned/net tools dropped; audit carries capability+result; tests pass |
| H3 | Provider profiles/account abstraction + remote auth tests + browser redirect revalidation | Profiles CRUD/activate tested; unauthenticated remote exec = 401 tested; redirect SSRF rechecked |
| H4 | Interactive CLI approvals (stdin prompt + TUI cards, fail-closed non-TTY) | REPL prompt allow/deny works live; TUI y/a/n resolves; unit tests |
| H5 | Secure update pipeline (tauri-plugin-updater, signature-verified, local test-key pipeline test) + release workflow with checksums | Signer round-trip verified locally with throwaway keys (never committed); workflow builds + checksums artifacts |
| H6 | Installer upgrade/downgrade/data-preservation test on Windows | Reinstall over existing install preserves sessions; shortcuts verified |
| H7 | Final regression + perf measurements + acceptance docs + rc tag | All gates green; `v0.1.0-rc1` tag pushed (stable blocked on: real-provider creds, signing cert) |

External blockers (documented, not fabricated): no live provider API keys,
no Authenticode certificate in this environment.
