# Contributing to Zcode-Rust

Thanks for your interest. Zcode-Rust is a single-maintainer project, so
focused, well-tested changes land best. Please open an issue first for
anything larger than a small fix so we can agree on direction.

## Prerequisites

- Rust (stable) via [rustup](https://rustup.rs)
- Node.js 20+ and npm
- Windows: the [Tauri prerequisites](https://tauri.app/start/prerequisites/)
  (WebView2, MSVC build tools) for desktop builds

## Development commands

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features        # 81 tests
npm --prefix frontend install
npm --prefix frontend run build
cargo run -p zcode-cli -- serve --port 3030 --frontend frontend/dist
cargo run -p zcode-cli -- provider doctor
cargo run -p zcode-cli -- mcp doctor
cd apps/desktop/src-tauri
npx --yes @tauri-apps/cli@^2 build --bundles nsis   # installer
```

Releases are cut only through `scripts/release.py` (signed build → smoke →
tag → GitHub Release → verification). Do not bump versions or edit release
checksums by hand — see `docs/RELEASE_PROCESS.md`.

## Conventions

- **Conventional Commits** (`feat(...)`, `fix(...)`, `docs(...)`,
  `test(ui):`, `build(desktop):`, …). One logical change per commit.
- Behavior changes need tests: Rust unit/integration tests for core logic,
  and a genuine capture under `screenshots/` for UI changes.
- Keep docs honest: if a feature is partial, say so in
  `docs/KNOWN_LIMITATIONS.md` in the same change.
- Never commit API keys, tokens, or screenshots that expose them.
  Credentials are resolved from the environment/OS keyring at runtime.
- Match the surrounding code style; run `cargo fmt` and the clippy gate
  above before pushing.

## Pull requests

1. Branch from `main`, keep the diff focused.
2. Fill in the PR template checklist — all gates green.
3. Describe what you verified (commands run, screenshots, live checks),
   not just what you changed.
