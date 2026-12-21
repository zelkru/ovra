# Project Status and Handoff Log

This is the single entry point for resuming work, on any machine, by any
contributor or automated agent. Read it top to bottom, then continue with
**Next actions**. Update it at the end of every working session.

## How to resume

1. Check [branching and integration](../development/branching.md), then read [00-master-brief.md](../00-master-brief.md) (intent and non-negotiables).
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
**Last updated:** 2026-12-20 (handoff before reformat).

| Area | State |
|---|---|
| `ovra-dsp` | Biquads, 8-band EQ, gate, compressor, de-esser, true-peak limiter, delay line, polyphase resampler, smoother, meters. 41 tests; criterion benchmarks. |
| `ovra-scene` | Model, validation, TOML, atomic save, default console (B2 privacy), snapshots, insert slots (built-in and plugin, with state), Voicemeeter Banana importer. 26 tests. |
| `ovra-control` | Commands, events, scene and snapshot recall command lists. 8 tests. |
| `ovra-graph` | Mixer with routing mask, solo, mute ramps, privacy, safety clip, insert chains, plugin requests, graph rebuild options. 12 tests. |
| `ovra-backend` | Native WASAPI (shared, `IAudioClient3` low latency, exclusive, process loopback, MMCSS) and cpal fallback. WASAPI padding tests and a device probe. |
| `ovra-engine` | Backend streams, clock device runs graph, drift-compensated device links, graph hot swap with graveyard, `Session` (undo, snapshots, autosave, privacy enforcement), plugin host with state capture, PipeWire virtual nodes on Linux. Includes drift and startup regression tests. |
| `ovra-plugin` | CLAP and VST3 hosting, file description, out-of-process scanner, cache, blocklist. Verified with TAL-Reverb-4 in both formats. 35 tests. Windows editors implemented, other platforms report unsupported. |
| `ovra-vdev` | PipeWire sink and source nodes, rename, removal, config and systemd unit generators. Verified against a real PipeWire daemon in a container. 7 tests. |
| `ovra-cli` | `devices`, `init`, `check`, `run`, `latency`, `import-vm`. 6 tests. |
| `ovra-ui`, `ovra-app` | Voice, Mixer, Advanced and Mini views, Ash theme, monitoring controls and Windows tray. |
| Docs | Architecture, research, ADRs, roadmap, this log; reference installation recorded. |
| CI | Format, strict Clippy and tests on Windows and Ubuntu for feature branches, develop and main. |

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
lists what the reference user asked for (Voice view, presets, hear myself,
limiter, any number of outputs, installer and autostart) and overrides
feature breadth.

1. [ ] **UX-4 / QA-4** Verify the physical Fifine to Corsair path with the
   headset available. Use the same devices, sample rate and processing for
   both measurements. Record the profile, actual periods, dropouts and
   measured delay. The link display excludes device and plugin latency.
2. [ ] **UI-8** Profile hidden CPU use, check restore after Explorer restarts
   and test autostart separately. Exercise Voice at 125%, 150% and 200%.
3. [ ] **CON-1** Add and remove inputs and outputs from Mixer, preserving
   routes, clock selection, plugin chains and private bus state.
4. [ ] **PLG-4** Verify editor reopen, resize and teardown with real plugins.
5. [ ] **REC-1** Rebuild streams after `DeviceLost`; the engine already reports
   backend errors through `poll_events`.
6. [ ] **APP-1** Process loopback strips (backend support exists).
7. [ ] **DSP-11** FTZ/DAZ at clock callback entry.
8. [ ] **QA-4 groundwork** Soak test command (`ovra run --soak`) logging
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

### 2026-12-20: Desktop recovery and monitoring

- The previous main revision failed formatting on both hosted runners.
  Formatting that revision exposed incomplete startup and action handling
  in the desktop shell. The integrated application handles those actions.
  Platform-specific editor state now compiles only on Windows. The plugin
  example is named `plugin_probe` to avoid overwriting the audio probe.
- [Voice](../assets/voice.png) uses the [Ash interface](../architecture/user-interface.md).
  The first hardware strip owns the default microphone. Additional physical
  channels require explicit devices. Existing scenes keep their routes.
  See [voice presets](../architecture/voice-presets.md) for the two tuning paths.
- A Windows smoke test used an isolated scene with output muted. Closing
  hid the window, the Open handler restored it and Quit exited with code 0.
  The Fifine and MSI endpoints negotiated 480 frames at 48 kHz. The Corsair
  output was busy, so no acoustic round-trip result is available.
- The initial 832-frame matched-period experiment was superseded. Keep
  the full input margin at matching periods to handle clock drift. The new
  [queue calculations](../architecture/audio-engine.md) also cover an input
  delivering 480 frames to a 128-frame output. The 1056-frame WASAPI buffer
  targets 720 queued frames at a 480-frame period, a 7 ms reduction in
  requested padding at 48 kHz. This is a buffer calculation only.
- Windows and Linux passed local checks before the last input reserve,
  device label and preset edits. Windows strict Clippy passed again after
  those edits. Use the hosted checks for the final commit. The two tests
  that load external plugins and the live PipeWire test require lab setup.
- Continue from the newest verified feature or develop revision in Git.
  Check the [decision log](decisions.md) before changing routing or tuning.

### 2026-12-20: Tray session and Windows packaging

- The feature/ci-baseline checkpoint passed the hosted Windows and Ubuntu
  matrix at `417691f`. The next branch, `feature/tray-session`, starts there.
- Moved session maintenance out of rendering so that edits can autosave
  after the window hides. The view picker now remembers Mixer too. Regression
  coverage includes closing vs quitting without rendering, old preferences,
  the first hardware input and a custom clock bus.
- The Windows job on develop produces an unsigned [desktop bundle](../development/windows-bundle.md)
  with the scanner and CLI. Use a successful run that matches the target
  commit. The feature and main jobs run the checks without uploading a bundle.
- To verify on hardware, change gain in a disposable scene, close immediately,
  wait two seconds and inspect the saved gain before reopening. Check that
  Open restores the window, Quit exits and a restart recalls the selected
  view. Check CPU independently with the window hidden. No new local
  hardware measurements were taken for this follow-up.

### 2026-12-20: Handoff before the maintainer reformats the PC

State at this point: `main`, `develop` and `feature/tray-session` point at the
same verified revision; everything else listed below is not started. Nothing
important lives only on the old machine except the items under "Restore on a
fresh PC".

**Open items, in priority order**

1. **Hearing yourself feels delayed (UX-4).** Reported by the maintainer after
   comparing with Voicemeeter, which feels instant. Not yet measured. The
   monitoring path is input device period + link queue + output device period.
   Known numbers: the Fifine capture endpoint negotiates 480 frames (10 ms) in
   shared mode; its exclusive minimum is 144 frames (3 ms). The headset output
   could not be opened while Voicemeeter held it, so no round trip was taken.
   Next steps: (a) with Voicemeeter closed, run `ovra latency` on the real
   Fifine to Corsair path and log the actual periods; (b) try the Performance
   profile (exclusive) for the microphone only, which is acceptable because
   other applications will listen to Ovra's own B buses; (c) shrink the link
   target for same-clock paths; (d) consider a direct monitor tap that
   bypasses the device link when input and output share a clock.
2. **Logo and README.** The maintainer asked for a minimal flat logo with matte
   colors and no gradients (a pentagon-like mark was liked), a centered banner,
   and a README in the style of polished indie Windows apps: tagline, flat
   badges, "Why Ovra" bullets, a screenshot, install section. Output to
   `docs/assets/` (logo.svg, banner.svg, screenshot.png) and the app icon in
   `crates/ovra-app/assets/`. No agent finished this; start from scratch.
3. **CON-1.** Add and remove inputs and outputs from the Mixer view (any number,
   not only A1 to A3), preserving routes, clock bus, plugin chains and private
   bus state.
4. **Installer and autostart (DEL-1, DEL-2).** `.exe` installer plus a portable
   build; start with Windows. The Windows bundle job on `develop` already
   produces an unsigned portable bundle.
5. **iCUE presets (DEL-4).** Verify on the headset that Ovra in shared mode
   leaves the iCUE settings intact.
6. Remaining roadmap items are unchanged: PLG-4 verification, REC-1, APP-1,
   DSP-11, QA-4.

**Restore on a fresh PC**

1. Install Rust (rustup, MSVC toolchain) and Visual Studio 2022 Build Tools
   with the C++ workload; see [building.md](../development/building.md).
2. Clone the repository, read this file, run the three CI checks.
3. Back up before reformatting, because these are not in Git:
   - `%APPDATA%\ovra\` (the scene with the maintainer's settings and saved
     plugin state, plus the interface preferences);
   - the TAL-Reverb-4 files (the `.clap` and `.vst3` builds), which came from
     a Downloads folder; they can also be downloaded again from TAL;
   - `Documents\Voicemeeter\VoicemeeterBanana_LastSettings.xml`, which
     `ovra import-vm` can turn into a scene;
   - Corsair iCUE profiles.
4. Install VB-CABLE again if the virtual cable workflow is wanted.
