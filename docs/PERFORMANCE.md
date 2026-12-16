# Performance Notes

Methodology: measure with the real binary on the development machine
(Windows, Rust 1.100 stable, debug builds unless noted). Numbers below are
from this session's executions — re-measure before quoting elsewhere.

- Test suite: full `cargo test --workspace --all-features` — 78 tests pass
  on this machine. PTY/watcher tests are the slowest individual cases.
- CLI startup: release `zcode-rust doctor` — 14 ms wall-clock (median of
  5 direct binary runs, this session).
- Server startup: `zcode-rust serve` binds within ~1s of launch (debug);
  `/health` then answers immediately.
- Streaming: mock-provider deltas are forwarded over an mpsc channel with
  bounded capacity (64–1024); agent events use bounded channels (128).
- Browse/search: glob caps at 500 matches, grep at 200 hits, file reads at
  512 KiB, tool output truncation at 32 KiB — deliberate resource bounds.
- Subagent concurrency is capped (clamp 1..=16) with ordered aggregation.

Known hot spots to profile before optimizing: prompt-sized message cloning
in the agent loop (full history each turn), single-Mutex SQLite access
(serializes concurrent subagent persistence), and per-request MCP tool
rediscovery on chat turns (cached tools are reused when already connected).

## Release measurements (2026-12-15, this machine, Windows, rc28 portable)

- Release desktop: embedded backend `/health` OK **0.53 s** after launch
  (polled every 150 ms); idle working set **34.2 MB**, idle CPU delta
  **0.000 s over 5 s**. Frontend main chunk is ~390 KB since rc42
  (Terminal/xterm, Settings, and side-pane panels are lazy-loaded).
- Release CLI (`zcode-rust doctor`): **14 ms** wall-clock (median of 5).
- Installer (final source build): `Zcode-Rust_0.1.0-rc48_x64-setup.exe`
  5,671,330 bytes, SHA-256
  `8B308EBF0172CCE020A0686FC7208DCA177F65B24F7FF8F949C3AD877F8EA0EC`
  (unsigned; verify with `Get-FileHash`). Installed-app live re-test:
  window+backend healthy, idle working set 33.6 MB, idle CPU ~0 over 5 s.
