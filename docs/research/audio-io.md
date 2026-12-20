# Research: Audio I/O Backends

Status: current as of 2026-12-19. Figures marked *typical* are field experience,
not measurements; they must be confirmed by the latency harness (roadmap task QA-2).

## Windows

### WASAPI

| Mode | Notes |
|---|---|
| Shared, default | 10 ms engine period. Round trip typically 20 to 30 ms. |
| Shared, `IAudioClient3` | `InitializeSharedAudioStream` requests small periods. Inbox HDAudio supports 128 to 480 frames (2.67 to 10 ms at 48 kHz). Engine adds about 1.3 ms on render. Vendor drivers often report only 10 ms. The endpoint period is global: another client can lock it (`AUDCLNT_E_ENGINE_PERIODICITY_LOCKED`). |
| Exclusive, event-driven | Bypasses the engine, locks the device for other applications. Offered per device in the Performance profile only. |

Always use event-driven streaming on a dedicated thread registered with MMCSS
(`AvSetMmThreadCharacteristicsW("Pro Audio")` plus `AVRT_PRIORITY_CRITICAL`).
`AUDCLNT_STREAMOPTIONS_RAW` bypasses OEM effects; `MATCH_FORMAT` avoids engine
resampling.

Source: https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio

### Crates

- **cpal 0.18.x** (2026-08). Native PipeWire host on Linux (ranked first), automatic
  default-device rerouting, `realtime` feature for MMCSS. No `IAudioClient3`,
  no exclusive mode control, no shared clock across devices. Adequate for the MVP.
  https://crates.io/crates/cpal
- **wasapi 0.28** (2026-11, HEnquist). Shared and exclusive, event and polled,
  loopback, application loopback, full `IAudioClient3`. No MMCSS helper.
  Requires Rust 1.85 / edition 2024. Basis of the v1 Windows backend.
  https://github.com/HEnquist/wasapi-rs
- **windows** (windows-rs) for MMCSS, device notifications, and anything else.

### ASIO

- cpal `asio` feature: needs MSVC and LLVM/Clang (bindgen). An experimental
  pure-Rust `asio-new` feature supports several drivers.
- License: since October 2025 the ASIO SDK is dual licensed, proprietary
  (royalty-free) or GPLv3. Ovra is MIT, so ASIO support is built against the
  proprietary agreement and remains an optional build feature.
  https://heise.de/-10963451, https://librearts.org/2025/11/steinberg-relicenses-vst3-and-asio/
- One ASIO driver per process: additional devices go through WASAPI.

## Linux

- **PipeWire.** `pipewire` crate 0.10 (docs at
  https://pipewire.pages.freedesktop.org/pipewire-rs/pipewire/). No `pw_filter`
  wrapper: multi-port DSP nodes need `pipewire-sys`.
- Quantum defaults: 1024 frames, min 32, max 8192. A node requests latency with
  `node.latency = "64/48000"`; `node.lock-quantum` freezes it while running.
  https://docs.pipewire.org/page_man_pipewire_conf_5.html
- Virtual devices are cheap: a `pw_stream` with `media.class = Audio/Sink`
  (virtual input) or `Audio/Source` (virtual microphone). See
  [virtual-devices.md](virtual-devices.md).
- **JACK** (`jack` 0.14) is available through pipewire-jack; fallback only.
- **ALSA** direct only on systems without PipeWire.
- Real-time priority via rtkit (cpal `realtime-dbus`) or `rtprio` limits.

## Real-time safety toolkit

| Need | Choice |
|---|---|
| Commands into the audio thread | `rtrb` 0.4 SPSC ring |
| Audio between device callbacks | `rtrb` per device link |
| Scalar parameters and meters | `AtomicU32` holding `f32` bits, relaxed ordering |
| Large state swaps (graph, plugin chains) | Build off-thread, send `Box` through `rtrb`, return the old one for deferred drop (`basedrop` pattern) |
| Snapshot data to UI (spectra) | `triple_buffer` |
| Allocation enforcement | `assert_no_alloc` in debug builds |
| Denormals | FTZ/DAZ (MXCSR `0x8040`) at callback entry, plus explicit flushing in feedback paths |
| Clock drift | Master clock device; PI controller on ring fill drives `rubato` async resampler ratio (within ±1%). Target 1.5 to 2 periods of fill. |

## Latency expectations (48 kHz, round trip, *typical*)

| Backend | Buffer | Round trip |
|---|---|---|
| ASIO, good interface | 32 to 128 frames | 3 to 8 ms |
| WASAPI exclusive | device minimum (about 3 ms) | 6 to 10 ms |
| IAudioClient3 shared, 128 frames | 2.67 ms | 7 to 12 ms |
| WASAPI shared default | 10 ms | 20 to 30 ms |
| PipeWire, quantum 64 to 128 | 1.3 to 2.7 ms | 5 to 10 ms |

Each additional resampled device adds 1 to 2 periods of ring fill plus about
0.5 to 1 ms of resampler filter delay.
