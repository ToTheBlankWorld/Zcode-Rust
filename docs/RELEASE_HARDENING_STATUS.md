# Release Hardening Status

| Milestone | Status |
|---|---|
| Baseline (52 tests, fmt/clippy, builds) | ✅ Verified at `4223997` |
| H1 Provider doctor + gated real tests | ✅ Done (`provider doctor`, gated real tests skip visibly) |
| H2 Plugin capabilities | ✅ Done (default-deny exec/net, audit fields, PLUGIN_SECURITY.md) |
| H3 Profiles / remote auth / browser redirects | ✅ Done (profiles CRUD+activate, 401 tests, redirect revalidation) |
| H4 CLI interactive approvals | ✅ Done (stdin + TUI y/a/n, fail-closed non-TTY) |
| H5 Updater + signing pipeline + release workflow | ✅ Done (plugin wired, disabled until owner pubkey; throwaway-key sign round-trip verified locally; release.yml with checksums) |
| H6 Installer upgrade test | ✅ Done (reinstall preserves session+settings; uninstall preserves DB; shortcuts verified) |
| H7 Final gates + rc tag | ✅ Done (see RELEASE_ACCEPTANCE.md) |

External blockers: live provider credentials (absent), Authenticode
certificate (absent). See `docs/RELEASE_ACCEPTANCE.md`.
