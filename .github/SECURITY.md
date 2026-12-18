# Security Policy

## Reporting a vulnerability

Please **do not** open a public issue for security vulnerabilities.

Use GitHub's private vulnerability reporting:

**https://github.com/ToTheBlankWorld/Zcode-Rust/security/advisories/new**

Include a description of the issue, affected version (latest release
candidate recommended), steps to reproduce, and the impact you observed.
This is a personal open-source project maintained in spare time — expect an
acknowledgement within a few days, not an SLA.

## Supported versions

Only the latest release candidate receives security fixes. There is no
stable release line yet.

## Scope notes for reporters

- Credentials live only in the environment or the OS credential store
  (Windows Credential Manager / macOS Keychain / Linux Secret Service).
  They are never written to SQLite, config files, logs, or API responses.
  Reports involving secret leakage through any of those paths are in scope.
- The NSIS installer is currently **unsigned** (Authenticode pending).
  In-app updates are signed with a production Ed25519 keypair and served
  over HTTPS from GitHub Releases. The updater private key never leaves the
  release machine.
- Plugin subprocesses are capability-gated (default-deny `exec`/`net`),
  argv-no-shell, with scrubbed environment, timeouts, output caps, and an
  audit log — but they are **not** OS-network-isolated. Only enable plugins
  you trust. See `docs/PLUGIN_SECURITY.md`.
- The local server binds loopback by default, enforces a Host-header
  allowlist, and supports an optional bearer token (`ZCODE_RUST_TOKEN`)
  for LAN exposure. See `docs/THREAT_MODEL.md`.
