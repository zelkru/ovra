# Product Vision

## Positioning

Ovra is a software mixing console for people whose computer is their studio,
classroom, and broadcast desk at the same time. It sits between every audio source
and every audio destination on the machine and gives the user total, visible,
low-latency control over what goes where.

| | Voicemeeter Banana | Ovra |
|---|---|---|
| Platforms | Windows only | Windows and Linux |
| Plugin effects | External host through Patch Insert | Native CLAP and VST3 inserts on every strip and bus |
| Engine | Closed, single-threaded, buffer tuning by hand | Real-time safe Rust engine, adaptive buffering, measured latency |
| Device loss | Manual "Restart Audio Engine" | Automatic recovery, hot-plug aware |
| Clock drift between devices | Audible artifacts unless tuned | Per-device adaptive resampling |
| Interface | Fixed-size skeuomorphic panel | Responsive GPU interface, dark by default, scalable |
| Privacy | Buses are always live | Privacy buses: muted at start, persistent indicator |
| Configuration | XML, positional | Human-readable scene files, snapshots, diffable |
| Automation | Remote DLL, MIDI | Typed control protocol over local IPC, MIDI learn, CLI |

## Core concepts

**Strip.** One input channel. A *hardware strip* reads from a physical capture
device (microphone, interface input). A *virtual strip* reads from a virtual
playback device that other applications output into.

**Bus.** One output mix. An *A bus* (A1, A2, A3, ...) is delivered to a physical
playback device such as headphones or speakers. A *B bus* (B1, B2, ...) is exposed
to the operating system as a virtual capture device: other applications use it as
their microphone.

**Routing matrix.** Every strip sends to any combination of buses. The matrix is
always visible as a row of bus buttons on each strip, exactly where a Banana user
expects it.

**Insert chain.** An ordered list of processors on a strip or bus. Built-in
processors (gate, compressor, EQ, de-esser, limiter) and third-party plugins
share one chain model.

**Scene.** The complete state of the console: devices, strips, buses, routing,
chains, plugin states, and layout. Scenes are saved as text files.

**Snapshot.** A named recall of mix parameters inside a scene (fader levels,
mutes, routing) without touching devices. Example: "Class", "Stream", "Singing".

## Signature experiences

1. **First launch in under a minute.** Ovra detects devices, proposes a default
   scene (one hardware strip per microphone, two virtual strips, A1 on the default
   output, B1 and B2 as virtual microphones), and starts processing.
2. **Reverb in two clicks.** Click an empty insert slot on the microphone strip,
   choose a plugin from the searchable browser, the editor opens. Singing with
   reverb no longer requires a second application.
3. **The podcast voice preset.** A built-in "Broadcast Voice" chain (high-pass,
   gate, compressor, de-esser, presence EQ, limiter) tuned with sensible defaults
   and a single "Amount" macro.
4. **Privacy at a glance.** B2 marked as a privacy bus shows a muted lock badge in
   the header and the tray icon. Opening it is a deliberate action.
5. **Never restart the engine.** Unplugging a headset fails over to a configured
   fallback device and returns when it is reconnected.

## Personas

- **Streamer.** Several sources, OBS capture, Discord, music. Needs separate mixes
  for stream and self, sound-quality voice chain, hotkeys.
- **Educator or student.** Joins classes and meetings. Needs a clean voice and an
  ironclad guarantee that the meeting hears only what is intended.
- **Vocalist and podcaster.** Needs reverb, delay, and pitch tools on a live
  microphone with monitoring latency low enough to sing over.
- **Linux power user.** Wants a coherent graphical mixer on top of PipeWire with
  plugin support and persistent virtual devices.

## Success metrics

- Time from install to first routed audio under 60 seconds.
- Monitoring round-trip latency in the default profile under 10 ms.
- Zero dropouts in a 24 hour soak at the default profile.
- Engine CPU under 2% of one core with the reference scene.
- A Banana user can reproduce their existing setup without reading documentation.
