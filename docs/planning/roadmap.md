# Roadmap

Work is organized as **milestones → epics → tasks**. Every task has an id, an
owner crate, and acceptance criteria. Task state is tracked in
[status.md](status.md); this file defines the work.

Epics are scoped to a crate or module so independent epics can run in parallel.

## Milestone overview

| Milestone | Theme | Outcome |
|---|---|---|
| **M1** | Engine foundation | Headless engine routes real devices through strips and buses with DSP. CLI front end. |
| **M2** | Desktop experience | The Ovra application: interface, tray, low-latency Windows backend, drift compensation, snapshots. |
| **M3** | Virtual devices and resilience | Native PipeWire devices, per-application capture, hot-plug recovery. |
| **M4** | Plugins and integration | CLAP and VST3 inserts, remote API, MIDI, recorder. |
| **M5** | Ovra driver and release | Signed Windows virtual driver, installers, v1.0. |

```text
M1 ──▶ M2 ──▶ M3 ──▶ M4 ──▶ M5 (v1.0)
        │      ▲
        └──────┘  E-UI and E-WIN run in parallel; E-PW can start during M2
```

---

## M1: Engine foundation

### E-DSP: DSP primitives (`ovra-dsp`)
| Id | Task | Acceptance |
|---|---|---|
| DSP-1 | Biquad designs (7 shapes), TDF-II | Analytic gain within 0.05 dB of design at center frequency |
| DSP-2 | 8-band parametric EQ, Broadcast Voice preset | Combined response equals sum of bands in dB |
| DSP-3 | Gate with hysteresis and hold | Closes on -60 dBFS noise, opens within attack time |
| DSP-4 | Soft-knee compressor | Steady-state reduction within 0.2 dB of transfer curve |
| DSP-5 | Smoother and level conversions | 99% convergence within configured time |
| DSP-6 | Lock-free meters | Peak exact, RMS within 0.02 of analytic |

### E-SCN: Scene model (`ovra-scene`)
| Id | Task | Acceptance |
|---|---|---|
| SCN-1 | Data model, TOML round trip | Default scene round-trips losslessly |
| SCN-2 | Validation | Duplicate ids, unknown routes, ranges, clock bus rejected with clear messages |
| SCN-3 | Atomic save | Temporary file plus rename |

### E-GRF: Mixing graph (`ovra-graph`)
| Id | Task | Acceptance |
|---|---|---|
| GRF-1 | Strips, buses, routing mask, process loop | Routing, solo, mute, privacy tests pass |
| GRF-2 | Command application | All commands applied without allocation |
| GRF-3 | Bus safety clipper | Output never exceeds -0.1 dBFS |

### E-ENG: Engine (`ovra-engine`)
| Id | Task | Acceptance |
|---|---|---|
| ENG-1 | Device enumeration and lookup | Exact match preferred over substring |
| ENG-2 | Clock device runs graph, followers via rings | Runs on real devices; no underruns after startup |
| ENG-3 | Latency bound by trimming | Ring fill never exceeds three blocks |
| ENG-4 | Event channel for device errors and rate mismatches | Mismatch reported at start |

### E-CLI: Command line (`ovra-cli`)
| Id | Task | Acceptance |
|---|---|---|
| CLI-1 | `devices`, `init`, `check`, `run` with live meters | Usable end to end on Windows |

### E-QA1: Quality gates
| Id | Task | Acceptance |
|---|---|---|
| QA-1 | CI: fmt, clippy `-D warnings`, tests on Windows and Linux | Green on every push |
| QA-2 | Loopback latency harness (`ovra-cli latency`) | Measures round trip through a physical or virtual loop with ±0.5 ms accuracy |
| QA-3 | Allocation guard in debug (`assert_no_alloc`) around the clock callback | Test suite runs with the guard enabled |

---

## M2: Desktop experience

### E-UI: Interface (`ovra-ui`, `ovra-app`)
| Id | Task | Acceptance |
|---|---|---|
| UI-1 | eframe shell, design tokens, fonts, DPI and zoom | Tokens from [user-interface.md](../architecture/user-interface.md) applied everywhere |
| UI-2 | Meter widget with ballistics; `fetch_max`/`swap` publication | No missed transient at 30 fps; 144 fps smooth |
| UI-3 | Fader, knob, toggle, routing pills | Keyboard and AccessKit operable |
| UI-4 | Strip and bus panels, responsive layout | Breakpoints behave as specified |
| UI-5 | Detail drawer: gate, EQ curve editor, compressor curve | EQ nodes draggable; curve matches DSP |
| UI-6 | Device picker with virtual cable recognition | VB-CABLE, VAC, Voicemeeter devices labeled |
| UI-7 | Privacy badge and press-and-hold open | B2 cannot open on a single click |
| UI-8 | Tray, autostart, mini mode, global hotkeys | Runs hidden under 1% CPU |
| UI-9 | Undo and redo across all edits | Every command reversible |

### E-SES: Session (`ovra-engine::session`)
| Id | Task | Acceptance |
|---|---|---|
| SES-1 | Session owns scene, id to index translation, debounced autosave | Edits survive crash after 1 s |
| SES-2 | Structural changes by off-thread graph rebuild and swap | Adding a strip causes no dropout |
| SES-3 | Snapshots | Recall changes mix parameters only, under 1 block |
| IMP-1 | Voicemeeter Banana settings import (`ovra import-vm`) | Reference installation imports, validates, and routes as in Voicemeeter |

### E-WIN: Windows low-latency backend (`ovra-engine::backend::wasapi`)
| Id | Task | Acceptance |
|---|---|---|
| WIN-1 | Backend trait; cpal backend behind it | Engine code backend-agnostic |
| WIN-2 | `wasapi` crate backend, event-driven, MMCSS Pro Audio | Balanced profile under 10 ms round trip on HDAudio |
| WIN-3 | IAudioClient3 small periods with fallback | Falls back cleanly on drivers reporting 10 ms only |
| WIN-4 | Exclusive mode per device (Performance profile) | Under 6 ms round trip on a USB interface |

### E-DRF: Drift and rate conversion (`ovra-engine::link`)
| Id | Task | Acceptance |
|---|---|---|
| DRF-1 | PI-controlled polyphase resampler per device link | 24 h soak with two independent devices, zero clicks |
| DRF-2 | Mixed nominal rates (44.1 kHz and 48 kHz) | Correct pitch, no drift |

### E-DSP2: Processing additions
| Id | Task | Acceptance |
|---|---|---|
| DSP-7 | De-esser | Reduces 6 kHz sibilance by configured amount |
| DSP-8 | True-peak lookahead bus limiter | No inter-sample overs above ceiling |
| DSP-9 | Delay line | Sample-accurate alignment |
| DSP-10 | Criterion benchmarks and CI regression gate | Fails CI above 10% regression |
| DSP-11 | FTZ/DAZ at callback entry | No denormal slowdowns on silence after loud input |

---

## M3: Virtual devices and resilience

| Id | Task | Acceptance |
|---|---|---|
| PW-1 | Native PipeWire backend for physical devices | Quantum follows profile, locked while running |
| PW-2 | Virtual input nodes (`Audio/Sink`) and B bus nodes (`Audio/Source`) | Visible in pavucontrol, Discord, OBS |
| PW-3 | WirePlumber-friendly properties, systemd user unit | B buses never become default mic |
| APP-1 | Windows process loopback strips | A strip follows a chosen application |
| REC-1 | Device watcher and hot-plug recovery | Unplug and replug headset: audio returns, no restart |
| REC-2 | Clock failover | Engine resumes on fallback within 250 ms |
| ASIO-1 | Optional ASIO build feature | Performance profile under 5 ms round trip |

## M4: Plugins and integration

| Id | Task | Acceptance |
|---|---|---|
| PLG-1 | Out-of-process scanner, cache, blocklist | Crashing plugin never affects Ovra |
| PLG-2 | CLAP hosting via clack | Reverb plugin processes on a strip |
| PLG-3 | VST3 hosting via `vst3` bindings | Same, for VST3 |
| PLG-4 | Insert chain UI, plugin browser, editor windows | Reverb on the mic in two clicks |
| PLG-5 | Plugin state in scenes | Reload restores plugin sound exactly |
| PLG-6 | Latency reporting and path alignment | Parallel paths phase-aligned |
| API-1 | Local IPC remote API | Stream Deck style client toggles mute |
| MIDI-1 | MIDI learn with feedback | Bind fader and mute in under 5 s |
| REC-3 | Multitrack recorder (WAV/FLAC) | Records any strips and buses in sync |

## M5: Ovra driver and release

| Id | Task | Acceptance |
|---|---|---|
| DRV-1 | WaveRT/ACX driver with configurable endpoints | Endpoints appear with Ovra names |
| DRV-2 | Shared-memory transport, engine as clock | Under 5 ms added latency, no resampling |
| DRV-3 | Signing pipeline (EV, attestation) | Installs on Secure Boot machines |
| REL-1 | Installers: MSI (Windows), Flatpak and AppImage (Linux) | Clean install and uninstall |
| REL-2 | Auto-update channel | Signed updates |
| REL-3 | User guide and migration guide from Voicemeeter | A Banana user reproduces their setup unaided |
| QA-4 | 24 h soak, CPU budgets, latency targets in CI lab | All non-negotiables in the master brief met |
