# Architecture Overview

## System context

```text
                ┌──────────────────────────────────────────────┐
  Microphones ─▶│                                              │─▶ Headphones (A1)
  Interfaces  ─▶│                    Ovra                      │─▶ Speakers   (A2)
                │                                              │
  Apps (media)─▶│  Virtual inputs           Virtual outputs    │─▶ B1 "Stream Mic"  ─▶ OBS, Discord
  Apps (chat) ─▶│  (OS playback devices)    (OS capture devs)  │─▶ B2 "Class Mic"   ─▶ Zoom, Teams
                └──────────────────────────────────────────────┘
                     ▲                ▲               ▲
                 Interface         CLI / MIDI      Remote API
```

## Process and thread model

```text
┌──────────────────────────── ovra process ─────────────────────────────┐
│                                                                        │
│  Main thread            Control thread            Real-time threads    │
│  ───────────            ──────────────            ─────────────────    │
│  UI (egui/wgpu)  ───▶   Session                   Clock callback       │
│  Plugin editors         - scene ownership  ──▶    - Mixer::process     │
│  Tray, hotkeys          - id → index map  rtrb    - plugin process()   │
│                         - persistence             Device callbacks     │
│                         - device watcher  ◀──     - ring I/O only      │
│                                          events                         │
│                                                                        │
│  Scanner (child process, on demand): plugin discovery with timeout     │
└────────────────────────────────────────────────────────────────────────┘
```

- **Real-time threads** run device callbacks. Exactly one, the clock callback,
  runs the mixing graph. All others only move samples through rings.
- **Control thread** owns the authoritative scene, translates user intent into
  commands, persists changes, and watches devices.
- **Main thread** renders the interface and hosts plugin editor windows, as
  required by every plugin format.

## Crate map

| Crate | Responsibility | Real-time code | Platform code |
|---|---|---|---|
| `ovra-dsp` | Filters, dynamics, smoothing, meters | yes | no |
| `ovra-scene` | Scene model, validation, TOML persistence | no | no |
| `ovra-control` | Commands and events | data only | no |
| `ovra-graph` | Strips, buses, routing, process loop | yes | no |
| `ovra-engine` | Devices, clocking, rings, engine lifecycle | yes | yes |
| `ovra-cli` | Headless front end | no | no |
| `ovra-plugin` *(M4)* | CLAP and VST3 hosting, scanner | yes | yes |
| `ovra-vdev` *(M3)* | Virtual devices: PipeWire nodes, Windows driver client | yes | yes |
| `ovra-ui` *(M2)* | Interface, design system, widgets | no | windowing |
| `ovra-app` *(M2)* | Desktop binary: UI plus engine plus tray | no | yes |

Dependency direction is strictly downward: `app → ui, engine → graph → dsp`,
with `scene` and `control` shared. Nothing below `engine` touches the OS.

## Signal flow inside the graph

```text
strip input ─▶ mono? ─▶ gate ─▶ EQ ─▶ compressor ─▶ [inserts] ─▶ fader·pan ─▶ meter ─┬─▶ bus A1
                                                                                    ├─▶ bus B1
                                                                                    └─▶ ...
bus sum ─▶ mono? ─▶ EQ ─▶ [inserts] ─▶ fader / mute ─▶ safety clip ─▶ meter ─▶ device
```

Plugin inserts (`[inserts]`) arrive in milestone M4. The order of built-in
processors is fixed in the MVP and becomes user-orderable when inserts land.

## Key invariants

1. The audio thread never blocks, allocates, or performs I/O.
2. Every user-visible parameter change is smoothed; no control action clicks.
3. A privacy bus is muted at every engine start.
4. Scene files are the only persisted state; they round-trip losslessly.
5. Losing any device other than the clock device never stops the engine.

## Further reading

- [audio-engine.md](audio-engine.md): clocking, rings, drift, recovery
- [dsp.md](dsp.md): processors and their numerical design
- [plugin-hosting.md](plugin-hosting.md): CLAP and VST3 integration
- [virtual-devices.md](virtual-devices.md): virtual inputs and B buses per OS
- [user-interface.md](user-interface.md): design system and interaction model
- [control-protocol.md](control-protocol.md): commands, events, remote API
- [scene-format.md](scene-format.md): the scene file specification
