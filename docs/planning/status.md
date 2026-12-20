# Project Status and Handoff Log

This is the single entry point for resuming work, on any machine, by any
contributor or automated agent. Read it top to bottom, then continue with
**Next actions**. Update it at the end of every working session.

## How to resume

1. Read [00-master-brief.md](../00-master-brief.md) (intent and non-negotiables).
2. Read this file (state, next actions, open questions).
3. Skim [roadmap.md](roadmap.md) for task definitions and acceptance criteria.
4. Set up the toolchain: [development/building.md](../development/building.md).
5. Run `cargo test` and `cargo clippy --all-targets -- -D warnings`; both must pass
   before new work starts.
6. Pick the first unchecked item in **Next actions**. Record decisions in
   [decisions.md](decisions.md) and, for architectural ones, add an ADR.

## Current state

**Milestone:** M1 (engine foundation), functionally complete; QA tasks open.
**Last updated:** 2026-12-19.

| Area | State |
|---|---|
| `ovra-dsp` | Biquads, 8-band EQ, gate, compressor, smoother, meters (peak via `fetch_max`, reset on read). 19 tests. |
| `ovra-scene` | Model, validation, TOML, atomic save, default console (B2 privacy). 5 tests. |
| `ovra-control` | Command and event types. 1 test. |
| `ovra-graph` | Mixer with routing mask, solo, mute ramps, privacy, safety clip. 8 tests. |
| `ovra-engine` | cpal engine: clock device runs graph, follower rings, trimming, events. Verified on Windows 11 with real devices (WASAPI shared, about 100 callbacks/s at 48 kHz, no underruns after startup). |
| `ovra-cli` | `devices`, `init`, `check`, `run` with live meters and mute/open commands. |
| Docs | Brief, vision, feature matrix, architecture (7 documents), research (5), roadmap, ADRs. |
| CI | GitHub Actions: fmt, clippy `-D warnings`, tests on Windows and Ubuntu. Green. |

### Task checklist (M1)

- [x] DSP-1 to DSP-6
- [x] SCN-1 to SCN-3
- [x] GRF-1 to GRF-3
- [x] ENG-1 to ENG-4
- [x] CLI-1
- [x] QA-1 CI workflow (Windows and Linux), green on first run
- [ ] QA-2 loopback latency harness
- [ ] QA-3 allocation guard

## Next actions

In order. Each item references a roadmap task.

1. [x] **QA-1** Add `.github/workflows/ci.yml`: fmt, clippy `-D warnings`, test on
   `windows-latest` and `ubuntu-latest` (install `libasound2-dev`,
   `libpipewire-0.3-dev`, `libclang-dev` on Linux).
2. [ ] **QA-3** Wrap `ClockState::render` in `assert_no_alloc` for debug builds and
   add an engine-level test that drives `ClockState` offline.
3. [x] **UI-2 prerequisite** Switch `MeterTap` peak publication to `fetch_max`
   with `swap(0)` on read; update `SharedMeter::read` semantics and tests.
4. [ ] **SES-1** Introduce `Session` in `ovra-engine` (scene ownership, id to
   index translation, autosave). The CLI moves onto it.
5. [ ] **UI-1** Create `ovra-ui` and `ovra-app` crates with eframe 0.38 and the
   design tokens; render static strips from the scene.
6. [ ] **QA-2** `ovra latency` subcommand: impulse out, detect in, report round trip.
7. [ ] **DRF-1** Adaptive resampling for follower links.

## Open questions

| Question | Owner | Notes |
|---|---|---|
| Brand and domain for "Ovra" | Product | Name chosen 2026-12-19; trademark search pending before 1.0 |
| ASIO distribution model | Engineering | Proprietary Steinberg agreement for an MIT app; keep as opt-in build feature |
| EV certificate and Partner Center account | Product | Needed for M5 driver signing |
| Noise suppression model licensing | Engineering | RNNoise is BSD; evaluate alternatives in M3 |

## Known limitations of the current build

- Devices at different sample rates are reported but not converted
  (DRF-2). Example seen during QA: "CABLE Output" at 44.1 kHz with all other
  devices at 48 kHz.
- Device loss is reported, not recovered (REC-1).
- Processing is stereo; inputs with more than two channels use the selected pair.
- Windows uses WASAPI shared mode with the default 10 ms period (WIN-2).

## Session log

### 2026-12-19: Project inception

- Wrote the master brief and product vision.
- Ran four parallel research tracks (audio I/O, plugin hosting, virtual devices,
  interface framework plus Voicemeeter inventory); results in `docs/research/`.
- Key findings: VST3 SDK is MIT since 2025-10-29; cpal 0.18 has a native
  PipeWire host; Windows virtual endpoints require a kernel driver; egui 0.38
  selected for the interface.
- Built the M1 workspace: six crates, 32 unit tests, clippy clean with
  `-D warnings`.
- Verified the engine on real hardware (Windows 11, WASAPI shared).
- Development machine needed Rust (rustup via winget) and Visual Studio 2022
  Build Tools (C++ workload) for the MSVC target.
- Named the project **Ovra** and published the repository.
