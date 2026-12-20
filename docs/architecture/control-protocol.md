# Control Protocol

## Principles

- One protocol for every client: interface, CLI, MIDI, hotkeys, remote API.
- Commands describe intent (`SetStripMute`), never implementation.
- Commands into the audio thread are `Copy`, fixed size (at most 64 bytes),
  and travel through a 4096-slot lock-free queue.

## Layers

```text
Client ──(stable ids: "mic-1", "B2")──▶ Session ──(indices)──▶ rtrb ──▶ Mixer::apply
Client ◀──────────── Event stream ◀──── Session ◀── engine events / device watcher
```

The **session** (control thread) owns the authoritative `Scene`. It validates
each request, updates the scene, translates stable ids into indices, pushes the
command, and marks the scene dirty for debounced autosave.

## Commands (`ovra-control`)

| Command | Target |
|---|---|
| `SetStripGain`, `SetStripPan`, `SetStripMute`, `SetStripSolo`, `SetStripMono` | strip |
| `SetRoute { strip, bus, enabled }` | routing matrix cell |
| `SetStripGate`, `SetStripCompressor` | strip dynamics |
| `SetStripEqEnabled`, `SetStripEqBand` | strip EQ |
| `SetBusGain`, `SetBusMute`, `SetBusMono` | bus |
| `SetBusEqEnabled`, `SetBusEqBand` | bus EQ |

Structural changes (adding strips or buses, changing devices, loading plugins)
are not commands; the session builds a new graph off-thread and swaps it in
(M2, see the roadmap).

## Events

`Started`, `Stopped`, `Xrun`, `DeviceLost`, `DeviceRestored`,
`PrivacyBusOpened`, `Rejected`.

## Remote API (M4)

A local IPC endpoint (named pipe `\\.\pipe\ovra` on Windows, Unix socket
`$XDG_RUNTIME_DIR/ovra.sock` on Linux) carrying JSON messages that mirror the
commands with stable ids:

```json
{ "op": "set", "path": "strip/mic-1/mute", "value": true }
{ "op": "get", "path": "bus/B2" }
{ "op": "subscribe", "topics": ["meters", "events"] }
```

Paths are a stable public contract, versioned with the scene format. Stream
Deck, Touch Portal, and scripting integrations build on this endpoint. Access is
restricted to the current user by OS permissions on the pipe or socket.

## MIDI (M4)

MIDI learn binds any CC or note to any path. Feedback is sent for motorized
faders and LED buttons. Bindings live in the scene.
