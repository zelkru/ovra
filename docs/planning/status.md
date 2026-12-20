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

**Milestone:** M1 complete. M2 engine, session, Windows backend, and DSP work
complete; desktop interface in progress. M3 PipeWire virtual devices and M4
CLAP/VST3 hosting implemented ahead of schedule.
**Last updated:** 2026-12-20.

| Area | State |
|---|---|
| `ovra-dsp` | Biquads, 8-band EQ, gate, compressor, de-esser, true-peak limiter, delay line, polyphase resampler, smoother, meters. 41 tests; criterion benchmarks. |
| `ovra-scene` | Model, validation, TOML, atomic save, default console (B2 privacy), snapshots, insert slots (built-in and plugin, with state), Voicemeeter Banana importer. 26 tests. |
| `ovra-control` | Commands, events, scene and snapshot recall command lists. 8 tests. |
| `ovra-graph` | Mixer with routing mask, solo, mute ramps, privacy, safety clip, insert chains, plugin requests, graph rebuild options. 12 tests. |
| `ovra-backend` | Native WASAPI (shared, `IAudioClient3` low latency, exclusive, process loopback, MMCSS) and cpal fallback. 14 tests; probe example. |
| `ovra-engine` | Backend streams, clock device runs graph, drift-compensated device links, graph hot swap with graveyard, `Session` (undo, snapshots, autosave, privacy enforcement), plugin host with state capture, PipeWire virtual nodes on Linux. 14 tests plus 1 ignored real-plugin test. |
| `ovra-plugin` | CLAP and VST3 hosting, file description, out-of-process scanner, cache, blocklist. Verified with TAL-Reverb-4 in both formats. 35 tests. Editor windows in progress. |
| `ovra-vdev` | PipeWire sink and source nodes, rename, removal, config and systemd unit generators. Verified against a real PipeWire daemon in a container. 7 tests. |
| `ovra-cli` | `devices`, `init`, `check`, `run`, `latency`, `import-vm`. 6 tests. |
| `ovra-ui`, `ovra-app` | egui desktop interface on `Session`: in progress. |
| Docs | Architecture, research, ADRs, roadmap, this log; reference installation recorded. |
| CI | fmt, clippy `-D warnings`, tests on Windows and Ubuntu. |

### Task checklist

- [x] M1: DSP-1 to DSP-6, SCN-1 to SCN-3, GRF-1 to GRF-3, ENG-1 to ENG-4, CLI-1
- [x] QA-1 CI, QA-2 latency harness, QA-3 allocation guard
- [x] SES-1 session, SES-2 graph hot swap, SES-3 snapshots
- [x] WIN-1 backend trait, WIN-2 WASAPI backend, WIN-3 `IAudioClient3` with fallback, WIN-4 exclusive mode
- [x] DRF-1 drift control, DRF-2 mixed rates
- [x] DSP-7 de-esser, DSP-8 limiter, DSP-9 delay, DSP-10 benchmarks (CI gate open)
- [x] PW-2 virtual nodes, PW-3 WirePlumber properties and unit generator (live test with applications open)
- [x] PLG-1 scanner, PLG-2 CLAP, PLG-3 VST3, PLG-5 plugin state
- [x] IMP-1 Voicemeeter import
- [ ] UI-1 to UI-9 (in progress)
- [ ] PLG-4 insert UI and editor windows (in progress)
- [ ] DSP-11 FTZ/DAZ, PLG-6 path alignment, REC-1 hot-plug recovery, REC-2 clock failover, APP-1 process loopback strips

## Next actions

In order. Each item references a roadmap task.

**Read [product/user-requirements.md](../product/user-requirements.md) first.** It
lists what the reference user asked for (Simple mode, presets, hear myself,
limiter, any number of outputs, installer and autostart) and overrides
feature breadth.

0. [ ] **UX-1 to UX-7** Simple and Advanced modes, preset picker, hear myself,
   limiter chip. `Scene::starter_console()` for first launch: mic with the
   "fifine-am8-podcaster" preset, routed to A1 (hear myself) and B1.
0. [ ] **CON-1** Add and remove outputs and inputs from the interface.
1. [ ] **UI-1 to UI-9** Integrate the desktop interface, run it against the
   reference installation, and capture screenshots for the docs.
2. [ ] **PLG-4** Native editor windows; "Edit" on a plugin slot opens it.
3. [ ] **REC-1** Rebuild streams after `DeviceLost`; the engine already reports
   backend errors through `poll_events`.
4. [ ] **APP-1** Process loopback strips (backend support exists).
5. [ ] **DSP-11** FTZ/DAZ at clock callback entry.
6. [ ] **QA-4 groundwork** Soak test command (`ovra run --soak`) logging
   underruns, link corrections, and load.

## Open questions

| Question | Owner | Notes |
|---|---|---|
| Brand and domain for "Ovra" | Product | Name chosen 2026-12-19; trademark search pending before 1.0 |
| ASIO distribution model | Engineering | Proprietary Steinberg agreement for an MIT app; keep as opt-in build feature |
| EV certificate and Partner Center account | Product | Needed for M5 driver signing |
| Noise suppression model licensing | Engineering | RNNoise is BSD; evaluate alternatives in M3 |

## Known limitations of the current build

- Device loss is reported, not recovered (REC-1).
- Structural edits re-instantiate plugins from saved state, which cuts reverb
  tails during the edit.
- Processing is stereo; inputs with more than two channels use the selected pair.
- VB-CABLE delivers exclusive-mode events every 15.6 ms; keep it in a shared
  profile.
- On Windows, virtual devices rely on installed cables (VB-CABLE, Voicemeeter
  VAIO) until the Ovra driver (M5).
- PipeWire nodes were verified against a daemon in a container, not yet with
  desktop applications.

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

### 2026-12-20: Engine, backends, plugins, virtual devices

- Inspected the maintainer's live Voicemeeter Banana and Cantabile setup and
  recorded it as the reference installation
  ([research/voicemeeter-banana.md](../research/voicemeeter-banana.md)).
- Engine: polyphase resampler and PI-controlled device links; graph hot swap
  with a graveyard ring; `Session` with undo, snapshots, autosave, and privacy
  enforcement; allocation guard in debug builds.
- Native WASAPI backend: Voicemeeter VAIO devices run at 2.67 ms periods in the
  Balanced profile (previously 10 ms); 5-second smoke run with zero underruns.
- `ovra latency`: 24 ms median round trip through VB-CABLE in shared mode.
- CLAP and VST3 hosting verified with TAL-Reverb-4: tail, state save and
  restore through the scene, clean shutdown.
- PipeWire virtual sinks and sources; closed privacy buses have no node.
- `ovra import-vm` imports the reference installation.
- Recorded the reference user's requirements in
  [product/user-requirements.md](../product/user-requirements.md); added voice
  presets (`ovra_scene::presets`) including "Fifine AM8 podcaster".
- Work in progress at the end of the day (committed, may not be finished): Simple
  and Advanced modes in `ovra-app`, native plugin editor windows in `ovra-plugin`.
- Linux build and tests verified in a `rust:latest` container with
  `libpipewire-0.3-dev`.
