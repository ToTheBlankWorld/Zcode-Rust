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
| Plugin permissions enforced | ⏳ H2 |
| Plugin network isolation | 🚫 OS-level isolation not available; capability default-deny (H2) + documented residual risk |
| Credential storage (OS keyring) | ✅ Windows CM verified |
| CLI interactive approvals | ⏳ H4 |
| Remote execution authenticated + tested | ⏳ H3 (401 tests) |
| Browser safely bounded (SSRF, redirects) | ⏳ H3 (redirect revalidation) |
| Installer install/upgrade/uninstall + data preservation | ⏳ H6 (fresh install ✅ previously) |
| Update signatures validated | ⏳ H5 (test-key pipeline; production key = external) |
| Release automation (CI build + checksums) | ⏳ H5 |
| Signed installer | 🚫 no Authenticode cert in env |
| Security checks (fmt/clippy/audit CI) | ✅ locally; audit in CI |
| Documentation accurate | ⏳ H7 |
| GitHub == local HEAD, clean tree | ⏳ final |

Decision rule: `v0.1.0-rc1` may be tagged when all non-blocked rows are ✅.
Stable `v0.1.0` requires the two 🚫 rows resolved by the release owner.
