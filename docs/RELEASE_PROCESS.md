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
**unsigned** (no code-signing certificate available here) — do not describe
it as Authenticode-signed. (The in-app updater *is* signed and live; see
below.)

## Signing (Authenticode) — owner action required

The installer produced by CI/local builds is **unsigned** until the
release owner provides a code-signing certificate. To sign:

1. Export the certificate as `.pfx`, base64-encode it, and set GitHub
   secrets `WINDOWS_CERTIFICATE` + `WINDOWS_CERTIFICATE_PASSWORD`.
2. `release.yml` then decodes it on the runner, runs
   `signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256`
   over the exe + installer, verifies with `signtool verify /pa`, and
   deletes the `.pfx`. Secrets never enter the repo.
3. Verify locally with `Get-AuthenticodeSignature <installer>` before
   publishing. Never ship a self-signed cert claiming production trust.

## Secure auto-updates (Tauri updater)

- Mechanism: `tauri-plugin-updater` — Ed25519 signature verification is
  enforced natively against the configured `pubkey` before any install;
  endpoints must be HTTPS. **Live since rc18**: `tauri.conf.json` ships
  `active: true` with the production pubkey and the GitHub Releases
  `latest.json` endpoint; rc18→rc19→rc20 in-place upgrades have been
  exercised end to end (check → download → verify → install → relaunch).
- Signing builds: set `TAURI_SIGNING_PRIVATE_KEY` to the production
  private key file, which lives **outside the repo**
  (`%USERPROFILE%\.tauri\zcode-rust.key`, passwordless). A second copy is
  kept at `%USERPROFILE%\Documents\Zcode-Rust-Backup\` (created
  2026-12-16, hash-verified identical) — keep an **off-machine** copy too:
  losing the key breaks future signed updates and would require shipping
  a new keypair embedded in a fresh release that existing installs must
  fetch manually. Prefer `python scripts/release.py` (it resolves this
  path by default and refuses non-increasing versions). `createUpdaterArtifacts: true` emits the
  `.sig`; attach installer + `.sig` + `latest.json` (version = bundle
  version, `windows-x86_64` signature + download URL, `pub_date`) to the
  GitHub release. **Bump `version` in `tauri.conf.json` every release**
  (e.g. `0.1.0-rc21`) or the semver comparison will never offer the
  update. The release must be the latest (non-prerelease) so
  `releases/latest/download/latest.json` resolves.
- Channels: stable = `https://…/zcode/latest.json`; preview = a separate
  endpoint file/version line (owner-defined). Rollback = publish a fixed
  higher version; downgrades are rejected by the updater's version check.
- UI: sidebar "Check for updates" drives check → download (progress) →
  install → relaunch; failures surface as text, never silent.
