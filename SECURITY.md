# Security Policy

Zcode-Rust treats model output as untrusted input: filesystem tools are
confined to the workspace, write/bash operations fail closed unless the
permission mode allows them, and the server binds loopback by default with an
optional bearer token. See `docs/SECURITY_MODEL.md` and `docs/SECURITY_REVIEW.md`.

To report a vulnerability, open a private security advisory on the GitHub
repository rather than a public issue. Do not include live credentials or
private paths in reports.
