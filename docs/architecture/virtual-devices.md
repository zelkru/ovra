# Virtual Devices

Ovra exposes two kinds of virtual device to the operating system:

| Kind | Seen by the OS as | Fed by | Example names |
|---|---|---|---|
| Virtual input | Playback device | Applications (browser, Spotify, Discord) | "Ovra System", "Ovra Communication" |
| B bus | Recording device (microphone) | Ovra's mix | "Ovra Stream Mic", "Ovra Class Mic" |

Device names follow strip and bus names. A disabled bus is removed from the
OS, not merely silenced, which makes the privacy guarantee structural.

## Linux: native PipeWire nodes (M3)

The engine registers one `pw_stream` per virtual device:

- Virtual inputs: `media.class = Audio/Sink`, `node.virtual = true`.
- B buses: `media.class = Audio/Source`, low `priority.session` so WirePlumber
  never selects them as the default microphone.
- `node.latency` follows the latency profile.

These nodes are clocked by the engine; no resampling is involved. They exist
while Ovra runs. A systemd user unit (`ovra --headless`) provides always-on
devices for users who want them.

## Windows

### MVP: existing virtual cables

Windows has no user-mode API for creating endpoints. The MVP uses cables the
user already has (VB-CABLE, VAC, Voicemeeter VAIO devices): virtual strips
reference the cable's capture side, B buses reference the playback side of a
second cable. Ovra recognizes common cable names and labels them in the
device picker. Ovra does not redistribute third-party drivers.

### M3: application capture

Per-application strips through process loopback capture (Windows 11): a strip
can follow "Spotify" or "Discord" directly without any cable.

### M5: Ovra virtual audio driver

A small WaveRT (ACX or SysVAD-derived) driver in C/C++ under `drivers/windows/`:

- A configurable number of render endpoints (virtual inputs) and capture
  endpoints (B buses), with friendly names set by Ovra.
- No DSP in the driver. Each endpoint is a shared-memory ring mapped into the
  engine process with an event for signalling. The engine is clock master.
- Endpoints are enabled and disabled as buses are created and removed.
- Distribution: EV certificate plus Partner Center attestation signing, installed
  by the Ovra installer with `pnputil`. Development uses test signing.

See [ADR 0005](../adr/0005-windows-virtual-driver.md) for the decision record.
