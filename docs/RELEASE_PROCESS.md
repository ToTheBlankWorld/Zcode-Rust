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

## Windows installer (verified)

`powershell
cd apps/desktop/src-tauri
npx --yes @tauri-apps/cli@^2 build --bundles nsis
# -> target/release/bundle/nsis/Zcode-Rust_0.1.0_x64-setup.exe (unsigned)
`

Verified in this environment: silent install (/S, exit 0) to
%LOCALAPPDATA%\Zcode-Rust, installed app launches with a healthy embedded
backend, silent uninstall (uninstall.exe /S, exit 0) removes the program.
User data (%APPDATA%\zcode-rust\zcode-rust.db, config) lives outside the
install directory and survives uninstall/upgrade. The installer is
**unsigned** (no code-signing certificate available here) and no auto-updater
is configured — do not describe it as signed.
