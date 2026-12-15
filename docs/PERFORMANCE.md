# Performance Notes

Methodology: measure with the real binary on the development machine
(Windows, Rust 1.100 stable, debug builds unless noted). Numbers below are
from this session's executions — re-measure before quoting elsewhere.

- Test suite: full `cargo test --workspace --all-features` — 60 tests pass;
  wall-clock ~6.1 s including cargo overhead on this machine (debug build).
  PTY/watcher tests are the slowest individual cases.
- CLI startup: `zcode-rust doctor` (already-built debug binary) completes
  in ~18 ms wall-clock measured with a stopwatch on this machine.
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

## Release measurements (2026-12-14, this machine, Windows)

- Release desktop (`zcode-desktop.exe`, NSIS-built): window + embedded
  backend healthy within ~6 s of launch in the harness (sleep-bounded
  upper estimate); idle working set **29.7 MB**, idle CPU delta **0.00 s
  over 5 s**.
- Release CLI (`zcode-rust doctor`): **~18 ms** wall-clock.
- Installer (final source build): `Zcode-Rust_0.1.0-rc21_x64-setup.exe`
  5,568,634 bytes, SHA-256
  `B599B8FBA9B6CD44745D208A196324F6E4EFF72B3E016F4C5B9F77A7500E5D54`
  (unsigned; verify with `Get-FileHash`). Installed-app live re-test:
  window+backend healthy, idle working set 33.6 MB, idle CPU ~0 over 5 s.
