# Quality Assurance

## Gates on every change

1. `cargo fmt --all --check`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test --all` on Windows and Linux
4. No new allocation, lock, or I/O on the real-time path (reviewed; enforced by
   `assert_no_alloc` from QA-3)

## Checks on resource-constrained workstations

Run one build at a time. In PowerShell, set `$env:CARGO_BUILD_JOBS = "1"`
and `$env:RUST_TEST_THREADS = "1"` for the current shell. Avoid running
release linking, containers and debug builds together. Use hosted CI for
the full platform matrix. After an interrupted build, check Git status,
inspect the diff, and verify the exact revision before relying on old logs.

## Test strategy

| Level | Scope | Where |
|---|---|---|
| Unit | DSP math against analytic expectations; scene validation; graph routing | each crate's `tests` module |
| Offline engine | `ClockState` driven without devices, deterministic input and output | `ovra-engine` (QA-3) |
| Hardware smoke | `ovra run` on real devices; counters stable after startup | manual, recorded in status.md |
| Latency | Loopback impulse measurement per profile | `ovra latency` (QA-2) |
| Soak | 24 h run with two independent devices; zero underruns after warmup, zero clicks | lab machine (QA-4) |
| Plugin | Scanner fuzzing with crashing and hanging fixtures | `ovra-plugin` (PLG-1) |

## Performance budgets

| Metric | Budget |
|---|---|
| Engine CPU, reference scene, no plugins, 48 kHz | under 2% of one core |
| UI CPU when idle or hidden | under 1% |
| UI frame time on integrated GPU | under 4 ms |
| Round trip, Balanced profile | under 10 ms |
| Round trip, Performance profile | under 5 ms |

## Manual QA checklist (per release)

- [ ] Fresh install: default scene starts, routes audio within 60 s
- [ ] Privacy bus is muted after restart even if saved open
- [ ] Unplug and replug headset during playback
- [ ] Change Windows default device while running
- [ ] Sleep and resume
- [ ] Two devices at different sample rates
- [ ] Load scene from the other operating system
- [ ] 125%, 150%, 200% scaling (Windows, X11, Wayland)
- [ ] Keyboard-only operation of every control
