# Feature Matrix

Parity with Voicemeeter Banana and beyond, by milestone. Milestones are defined
in [roadmap.md](../planning/roadmap.md).

Legend: ✅ done · 🔶 partial · ⬜ planned

| Capability | Banana | Ovra | Milestone | State |
|---|---|---|---|---|
| Hardware input strips | 3 | Configurable (up to 64) | M1 | ✅ |
| Virtual input strips | 2 | Configurable | M1 (cables), M3 (Linux native), M5 (Windows driver) | 🔶 |
| Physical buses A1 to A3 | 3 | Configurable | M1 | ✅ |
| Virtual buses B1, B2 | 2 | Configurable | M1 (cables), M3, M5 | 🔶 |
| Routing matrix | ✅ | ✅ 32-bit mask per strip | M1 | ✅ |
| Gain, pan, mute, solo, mono | ✅ | ✅ click-free ramps | M1 | ✅ |
| Gate | One knob | Full gate with hysteresis and hold | M1 | ✅ |
| Compressor | One knob | Soft-knee compressor, full controls | M1 | ✅ |
| Strip EQ | 3-band (virtual only) | 8-band parametric on every strip | M1 | ✅ |
| Bus EQ | 6 cells | 8-band parametric | M1 | ✅ |
| Privacy buses | ⬜ | ✅ muted at start | M1 | ✅ |
| Scene files | XML | TOML, validated, atomic save | M1 | ✅ |
| Undo and redo | ⬜ | Every edit, coalesced per control | M2 | ✅ |
| Import Voicemeeter settings | n/a | `ovra import-vm` | M2 | ✅ |
| Latency measurement | ⬜ | `ovra latency` round trip | M1 | ✅ |
| Desktop interface | Fixed size | Responsive GPU interface | M2 | 🔶 |
| Drift compensation | ⬜ | Adaptive resampling, mixed 44.1 and 48 kHz | M2 | ✅ |
| Low-latency Windows backend | WDM/KS/ASIO | IAudioClient3 (2.67 ms on VAIO), exclusive; ASIO later | M2, M3 | 🔶 |
| De-esser, limiter | Limiter only | De-esser, true-peak lookahead limiter | M2 | ✅ |
| Snapshots | ⬜ | Named mix recalls | M2 | ✅ |
| Device hot-plug recovery | Manual restart | Automatic | M3 | ⬜ |
| Per-application capture | ⬜ | Windows 11 process loopback | M3 | 🔶 |
| Native PipeWire devices | n/a | Sinks and sources per virtual strip and bus | M3 | ✅ |
| Plugin inserts (CLAP, VST3) | Via external host | Native, state saved in the scene | M4 | 🔶 |
| Remote API | DLL | Local IPC, JSON | M4 | ⬜ |
| MIDI learn | ✅ | ✅ with feedback | M4 | ⬜ |
| Recorder | Tape deck | Multitrack WAV/FLAC recorder | M4 | ⬜ |
| Own Windows virtual driver | ✅ | ✅ signed | M5 | ⬜ |
| Tray, autostart, hotkeys | ✅ | ✅ | M2 | ⬜ |
| Bus modes (surround up/down mix) | 12 | Stereo and mono | Deferred | ⬜ |
| Network audio (VBAN) | ✅ | Deferred | Post v1 | ⬜ |
