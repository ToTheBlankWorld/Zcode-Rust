# Release Process

Versioning: workspace version in root `Cargo.toml` (`workspace.package`),
mirrored by `frontend/package.json` and `apps/desktop/src-tauri/Cargo.toml`.
`CHANGELOG.md` follows Keep-a-Changelog headings under "Unreleased".

Release checklist:

1. `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features` — all green.
2. `npm --prefix frontend ci && npm --prefix frontend run build` — green.
3. `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml` — green (build `frontend/dist` first).
4. Bump versions, update `CHANGELOG.md`, commit `chore(release): vX.Y.Z`, push.
5. Tag `vX.Y.Z` and create the GitHub release with notes from the changelog.
6. Optional binaries: `cargo build --release -p zcode-cli`; desktop installer via the Tauri CLI (`cargo tauri build --manifest-path apps/desktop/src-tauri/Cargo.toml`).
7. Verify a fresh-clone build + smoke run before announcing.

Database safety: schema migrations are forward-only and idempotent
(`PRAGMA user_version`); never edit a released migration in place — add the
next version. Back up `zcode-rust.db` before major upgrades.
