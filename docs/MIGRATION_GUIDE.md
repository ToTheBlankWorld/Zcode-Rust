# Migration Guide (from original ZCode)

You do not migrate data automatically: the original stores sessions in its
own formats under the user's ZCode data directory, which this project neither
reads nor modifies. To move:

1. Export/copy important prompts or patch files from the original workspace.
2. Create a fresh Zcode-Rust workspace (`--workspace <path>`); sessions and
   settings are stored in `<data_dir>/zcode-rust.db` (SQLite, schema v1).
3. Reconfigure providers with environment variables (`docs/CONFIGURATION.md`)
   — original account/OAuth credentials are not imported.
4. Use `--permission-mode workspace_write` only in directories you trust the
   agent to modify; `ask` is the safe default.

Known gaps vs the original are listed in `docs/FEATURE_INVENTORY.md`.
