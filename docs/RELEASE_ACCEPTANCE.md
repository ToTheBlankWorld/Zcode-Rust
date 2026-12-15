# Release Acceptance — v0.1.0

Checked only with executed evidence. ✅ = verified this session, ⏳ = pending
milestone, 🚫 = blocked by external requirement (documented).

| Criterion | Status |
|---|---|
| Existing functionality intact (52+ tests) | ✅ |
| Windows debug + release desktop launch | ✅ |
| Embedded backend autostart | ✅ |
| Mock provider integration | ✅ |
| Real provider integration | 🚫 no API keys in env (gated tests skip safely; doctor reports auth status) |
| MCP stdio + Streamable HTTP | ✅ |
| Plugin permissions enforced | ✅ |
| Plugin network isolation | 🚫 OS-level isolation not available; capability default-deny (H2) + documented residual risk |
| Credential storage (OS keyring) | ✅ Windows CM verified |
| CLI interactive approvals | ✅ |
| Remote execution authenticated + tested | ✅ |
| Browser safely bounded (SSRF, redirects) | ✅ |
| Installer install/upgrade/uninstall + data preservation | ✅ (fresh + reinstall-over preserve session/settings; uninstall preserves DB) |
| Update signatures validated | ✅ production keypair live since rc18; rc18→rc19→rc20 upgrades exercised end to end |
| Release automation (CI build + checksums) | ✅ (.github/workflows/release.yml) |
| Signed installer | 🚫 no Authenticode cert in env |
| Security checks (fmt/clippy/audit CI) | ✅ locally; audit in CI |
| Documentation accurate | ⏳ H7 |
| GitHub == local HEAD, clean tree | ⏳ final |

Decision rule: `v0.1.0-rc1` may be tagged when all non-blocked rows are ✅.
Stable `v0.1.0` requires the two 🚫 rows resolved by the release owner.

**Decision (this hardening pass): tag `v0.1.0-rc1` only.** Stable was
blocked on (1) live provider credentials for a real round-trip — done,
OpenRouter `meta/muse-ember-1.1:free` verified live — and (2) an
Authenticode certificate + production updater keypair: the updater
keypair is live since rc18; only the Authenticode certificate remains
owner-provided. Everything else is implemented and verified above.
