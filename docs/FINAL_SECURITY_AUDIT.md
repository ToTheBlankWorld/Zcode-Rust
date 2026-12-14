# Final Security Audit (2026-12-14, post-live-testing)

## Dependency audit — remediated this pass
- `cargo audit`: **clean (exit 0)** after upgrades:
  - `libsqlite3-sys` 0.30.1 → 0.41.0 via rusqlite 0.44 (RUSTSEC-2026-0459 patched)
  - `lru` 0.12.5 → 0.18.5 via ratatui 0.30 (RUSTSEC-2026-0002/0253 patched)
  - unmaintained `paste` warning cleared by the same upgrade
- `npm audit`: **0 vulnerabilities** after upgrading vite/@vitejs/plugin-react to latest (esbuild ≤0.24.2 / vite ≤6.4.3 advisories patched).

## Code audit highlights (re-checked this pass)
- No `unsafe` blocks in workspace crates (`git grep unsafe` empty).
- Filesystem tools canonicalize-prefix confined; terminal cwd confined;
  skill reads restricted to discovered paths.
- Stream cancellation defect found live (Test H) and fixed with a
  regression test; provider future is now aborted on cancel.
- Credentials: env → OS keyring only; APIs return presence booleans;
  settings endpoint drops key-like fields; MCP views expose env/header
  **keys** only; doctor prints no secrets (verified with marker key).
- CORS scoped to Tauri/localhost dev origins (release desktop fix).
- Browser fetch: per-hop SSRF revalidation incl. redirects; file:// rejected.
- Plugin subprocess: capability gates + default-deny network (see
  PLUGIN_SECURITY.md for the honest residual: no OS network isolation).
- Remote execute endpoints honor bearer token when configured; loopback
  bind by default.

## Residual risks (unchanged, documented in THREAT_MODEL.md)
Plugin network access is not OS-isolated; DNS-rebinding TOCTOU in SSRF
checks; single shared bearer token (no per-user authZ); SQLite at rest is
plaintext (protect the data directory); installer unsigned pending owner
certificate.

## Regression coverage
See `docs/SECURITY_TESTING.md` for the test-by-test mapping (confinement,
approvals/expiry, SSRF, plugin gates/timeout, credential leak, remote auth).
