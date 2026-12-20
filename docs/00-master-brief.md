# Master Brief

> Internal engineering brief. This is the canonical statement of intent that every
> design decision, task, and review in this repository traces back to.

## Mission

Build **Ovra**, a real-time audio mixing console for Windows and Linux that replaces
Voicemeeter Banana for streamers, educators, podcasters, and remote workers. Ovra must
deliver everything a Banana power user does today, with lower latency, higher stability,
first-class plugin hosting, and an interface that is a pleasure to look at for hours.

Ovra is written in Rust. The audio path is real-time safe by construction. The user
interface is GPU-rendered, dark by default, responsive from a laptop panel to an
ultrawide monitor, and idle-cheap when nothing moves.

## The user we build for

A single reference user anchors every trade-off:

- Two or more physical microphones, at least one headset, one pair of monitors.
- Two virtual inputs: one for system and media audio, one for communication apps.
- Two virtual output buses used as separate "microphones" for different apps.
  Example: the online class listens to **B2**; B2 is muted by default, so an
  accidental unmute in the class application leaks nothing.
- A broadcast-quality voice chain on the main microphone: high-pass, gate,
  compressor, de-esser, parametric EQ, and a reverb plugin for singing.
- Today this requires Voicemeeter Banana plus Cantabile (an external VST host)
  wired through Patch Insert. Ovra removes the second application entirely.

## Non-negotiable outcomes

1. **Feature parity with Banana** for the workflows above: hardware strips,
   virtual strips, A buses (physical outputs), B buses (virtual microphones),
   per-strip routing matrix, gain, pan, mute, solo, mono, gate, compressor, EQ,
   bus EQ, presets, tray operation, and a remote control surface.
2. **Native plugin hosting.** CLAP and VST3 effects load directly into any strip
   or bus insert slot. Open the editor, tweak, save the preset with the scene.
   No external host, no virtual ASIO patching.
3. **Latency.** Round-trip under 10 ms on commodity hardware in the default
   profile, under 5 ms in the performance profile with exclusive or ASIO devices.
   Zero audible dropouts during a 24 hour soak test at the default profile.
4. **Efficiency.** Audio engine under 2% of one core at 48 kHz with the reference
   scene and no third-party plugins. UI under 1% CPU when hidden or static.
5. **Cross-platform.** Windows 10 22H2+ and Windows 11; Linux with PipeWire.
   Identical scene files on both.
6. **Beauty.** A dark, calm, precise interface with physically convincing
   meters, tactile faders and knobs, and a layout that adapts to any window size.
7. **Safety by default.** Buses that feed communication apps can be armed as
   "privacy buses": they start muted, show a persistent indicator, and require an
   explicit action to open.

## Engineering principles

- **The audio thread never waits.** No locks, no allocation, no syscalls, no
  logging on the real-time path. Communication uses lock-free queues and atomics.
  This is enforced in debug builds, not merely documented.
- **One graph, compiled.** The routing configuration compiles into a flat,
  pre-ordered processing schedule. Edits produce a new schedule that is swapped
  atomically between blocks.
- **The engine is headless.** The UI is one client of the engine. The same
  control protocol drives the UI, the CLI, MIDI, and the remote API.
- **Measured, not claimed.** Every performance claim has a benchmark or a
  telemetry counter behind it. Regressions fail CI.
- **Platform code lives at the edges.** DSP, graph, scene model, and control
  protocol are platform-agnostic and fully unit-testable without audio hardware.
- **Professional finish.** Naming, copy, documentation, and error messages read
  like a shipped product.

## Scope boundaries

In scope for v1: everything above, plus a recorder, scene snapshots, MIDI learn,
per-device sample-rate conversion, and automatic device recovery.

Explicitly deferred: network audio (VBAN-compatible transport), macOS, mobile
remote app, surround bus modes beyond stereo and mono, VST2.

## How work is organized

- `docs/` is the source of truth. Architecture changes start as an ADR in
  `docs/adr/`.
- Work is decomposed in [`docs/planning/roadmap.md`](planning/roadmap.md) into
  milestones, epics, and tasks with explicit acceptance criteria.
- Each epic owns a crate or a well-bounded module, so work can proceed in
  parallel without merge contention.
