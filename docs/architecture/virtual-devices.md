# Virtual Devices

Ovra exposes two kinds of virtual device to the operating system:

| Kind | Seen by the OS as | Fed by | Example names |
|---|---|---|---|
| Virtual input | Playback device | Applications (browser, Spotify, Discord) | "Ovra System", "Ovra Communication" |
| B bus | Recording device (microphone) | Ovra's mix | "Ovra Stream Mic", "Ovra Class Mic" |

Device names follow strip and bus names. A disabled bus is removed from the
OS, not merely silenced, which makes the privacy guarantee structural.

## Linux: native PipeWire nodes

The engine creates nodes through `ovra-vdev` when it starts:

- Each virtual strip without a device becomes a sink named after the strip
  ("Ovra System"): `media.class = Audio/Sink`, `node.virtual = true`.
- Each virtual bus without a device becomes a source named after the bus
  ("Ovra Stream Mic"): `media.class = Audio/Source/Virtual` with
  `priority.session` and `priority.driver` set low, so WirePlumber never picks
  it as the default microphone.
- Node names are `ovra.<id>`; `node.latency` requests 128 frames.

One thread owns the PipeWire main loop. Each node is a `pw_stream` whose
process callback only moves samples between the node buffer and an SPSC ring,
and counts xruns. All nodes and the clock device sit in the same PipeWire
graph and share its driver clock, so no rate correction is needed: sinks are
read through a link at ratio 1 that absorbs scheduling jitter, and sources are
written directly, with pushes skipped while more than 1024 frames are queued.

A closed privacy bus has no node. Opening it creates the node; closing it
removes the node, so applications lose the device instead of hearing silence.

`ovra-vdev` also generates a PipeWire configuration fragment and a systemd
user unit (`ovra --headless`) for users who want the devices to exist while
the interface is closed.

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
