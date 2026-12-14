# Account & Identity Architecture

Self-hosted-first: Zcode-Rust works fully without any Zcode account.
Identity is modeled as **provider profiles** (not user accounts):

```json
{ "id": "...", "name": "work", "kind": "openai", "model": "gpt-4o-mini",
  "base_url": "", "auth_method": "api_key", "credential_user": "openai" }
```

- Profiles live in SQLite settings (`provider_profiles`); the active
  profile id (`active_profile`) overrides kind/model/base_url for new
  agent runtimes (`AppState::effective_config` in `zcode-server`).
- Credentials are referenced by `credential_user` and stored only in the
  OS keyring / environment — profiles never contain secrets.
- API: `GET/POST /api/profiles`, `DELETE /api/profiles/:id`,
  `POST /api/profiles/:id/activate`.
- Rotation = `POST /api/credentials` again (replaces keyring entry);
  logout = `DELETE /api/credentials/:provider`.
- **OAuth is not implemented** (`auth_method != "api_key"` is rejected
  with a clear error) — no invented flows. If a provider ships an official
  OAuth/device flow later, it would slot in as a second `auth_method`
  behind the same `CredentialStore` abstraction, storing access+refresh
  tokens in the keyring with expiry metadata in the profile.
- Multiple profiles can be configured simultaneously; switching is
  activation, not reconfiguration. Local mock mode needs no profile.
