# Decision Log

Small and medium decisions, newest first. Architectural decisions get a full
record in [`docs/adr/`](../adr/) and a one-line entry here.

| Date | Decision | Why | Link |
|---|---|---|---|
| 2026-12-20 | Own polyphase sinc resampler instead of `rubato` | Fixed cost per frame, no allocation, ratio steerable per block, under -80 dB residual | [audio-engine.md](../architecture/audio-engine.md#device-links) |
| 2026-12-20 | Native WASAPI backend in `ovra-backend`, cpal kept as fallback | 2.67 ms periods on VAIO devices versus 10 ms through cpal | [audio-engine.md](../architecture/audio-engine.md#backends) |
| 2026-12-20 | Balanced profile maps to `IAudioClient3`, Performance to exclusive with shared fallback | One busy device must never stop the console | |
| 2026-12-20 | Structural edits replace the graph; only device changes restart streams | No dropout when adding inserts or changing processors | SES-2 |
| 2026-12-20 | Plugins split into control and audio halves; shutdown through the graveyard | Formats require deactivate and destroy on the main thread | [plugin-hosting.md](../architecture/plugin-hosting.md) |
| 2026-12-20 | Plugin state as opaque base64 in the scene, captured before save, edits, and undo | Reverb settings survive restarts and history | PLG-5 |
| 2026-12-20 | Load plugins straight from a picked file; scanning is optional | Matches how users already choose a plugin DLL | |
| 2026-12-20 | PipeWire nodes share the graph clock: sinks read at ratio 1, sources pushed with a queue cap | No resampling needed inside one PipeWire graph | [virtual-devices.md](../architecture/virtual-devices.md) |
| 2026-12-20 | Closed privacy buses have no PipeWire node | Applications lose the device instead of hearing silence | ADR 0006 |
| 2026-12-20 | Import Voicemeeter Banana XML settings | Migration without rebuilding the console by hand | IMP-1 |
| 2026-12-20 | Minimum Rust 1.85 | `wasapi` 0.28 requires edition 2024 | |
| 2026-12-19 | Project name **Ovra** | Short, invented, available on GitHub, neutral across languages | |
| 2026-12-19 | License MIT | Maximum adoption; compatible with VST3 SDK (MIT) and clack (MIT/Apache) | |
| 2026-12-19 | Scenes in TOML with `deny_unknown_fields` | Readable, diffable, typos fail loudly | [scene-format.md](../architecture/scene-format.md) |
| 2026-12-19 | Routing as a 32-bit mask per strip | Branch-light inner loop; 32 buses is far above any realistic need | ADR 0003 |
| 2026-12-19 | Stereo-only internal processing for v1 | Matches every target workflow; surround bus modes deferred | |
| 2026-12-19 | 8 ms ramps for faders and mutes | Click-free yet perceived as instant | [dsp.md](../architecture/dsp.md) |
| 2026-12-19 | Bus safety clipper at -0.1 dBFS | Hearing and encoder protection before the limiter exists | [dsp.md](../architecture/dsp.md) |
| 2026-12-19 | Exact device-name match before substring match | Avoids "CABLE Input" binding to "CABLE Input 16ch" | |
| 2026-12-19 | Privacy buses forced muted at engine start | Structural guarantee for the class/meeting workflow | ADR 0006 |
| 2026-12-19 | cpal 0.18 for M1, `wasapi` crate for M2 | Fast path to working audio, then full control of Windows latency | ADR 0002 |
| 2026-12-19 | egui 0.38 with a custom design system | Custom widgets, accessibility, activity of the project | ADR 0004 |
| 2026-12-19 | Windows driver in C/C++, DSP in Rust | Driver frameworks lack safe Rust audio bindings; keep the driver minimal | ADR 0005 |
| 2026-12-19 | CLAP and VST3, no VST2, LV2 later | Licensing and ecosystem | ADR 0007 |
| 2026-12-19 | Development builds use the MSVC target | Required for ASIO, VST3, and the `windows` crates without MinGW binutils | [building.md](../development/building.md) |
