# Decision Log

Small and medium decisions, newest first. Architectural decisions get a full
record in [`docs/adr/`](../adr/) and a one-line entry here.

| Date | Decision | Why | Link |
|---|---|---|---|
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
