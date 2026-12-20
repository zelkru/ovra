# User Interface

## Stack

egui on eframe with the wgpu backend, plus `ovra-ui`, a design-system crate
that owns every color, metric, typeface, and custom widget. Rationale in
[research/ui-framework.md](../research/ui-framework.md).

## Design language

**Calm, precise, luminous.** A near-black canvas, surfaces separated by
elevation rather than borders, and color reserved for signal and state.

### Color tokens

| Token | Value | Use |
|---|---|---|
| `bg.canvas` | `#0B0D10` | Window background |
| `bg.surface` | `#12151A` | Strip and bus panels |
| `bg.raised` | `#1A1E25` | Controls, popovers |
| `line.subtle` | `#232833` | Dividers, fader tracks |
| `text.primary` | `#E8ECF2` | Labels, values |
| `text.secondary` | `#8A93A3` | Units, captions |
| `accent` | `#7C9CFF` | Selection, focus, active routing |
| `signal.low` | `#3DDC97` | Meter, below -18 dBFS |
| `signal.mid` | `#F5C451` | Meter, -18 to -6 dBFS |
| `signal.high` | `#FF5D5D` | Meter, above -6 dBFS, clip |
| `state.mute` | `#FF5D5D` at 85% | Mute |
| `state.solo` | `#F5C451` | Solo |
| `state.privacy` | `#B48CFF` | Privacy bus badge |

All text meets WCAG AA contrast on its surface. A light theme is derived from
the same token set in M5.

### Typography and metrics

- Inter for interface text, JetBrains Mono for numeric readouts (tabular figures).
- 4 px spacing grid. Strip width 84 px at 100% scale, compact 64 px.
- Corner radius 10 px on panels, 6 px on controls.
- All metrics scale with the system DPI and a user zoom (75% to 200%).

## Layout

```text
┌ Header: scene name · snapshot picker · profile · latency readout · CPU · privacy badges ┐
├─────────────────────── Inputs ──────────────────────┬────────── Buses ─────────────────┤
│ ┌Mic──┐ ┌Mic 2┐ ┌Line─┐  ┌System┐ ┌Comms┐          │ ┌A1─┐ ┌A2─┐ ┌A3─┐ ┌B1─┐ ┌B2🔒┐  │
│ │dev  │ │     │ │     │  │      │ │     │          │ │   │ │   │ │   │ │   │ │    │  │
│ │chain│ │     │ │     │  │      │ │     │          │ │EQ │ │   │ │   │ │   │ │    │  │
│ │pan  │ │     │ │     │  │      │ │     │          │ │   │ │   │ │   │ │   │ │    │  │
│ │▮▮ ┃ │ │     │ │     │  │      │ │     │          │ │▮▮┃│ │   │ │   │ │   │ │    │  │
│ │A1A2A3│ │     │ │     │  │      │ │     │          │ │M  │ │   │ │   │ │   │ │    │  │
│ │B1 B2│ │     │ │     │  │      │ │     │          │ └───┘ └───┘ └───┘ └───┘ └────┘  │
│ │M S Ø│ │     │ │     │  │      │ │     │          │                                  │
│ └─────┘ └─────┘ └─────┘  └──────┘ └─────┘          │                                  │
├──────────────────────────────── Detail drawer (selected strip) ────────────────────────┤
│  Gate │ EQ curve with draggable nodes │ Compressor curve │ Insert slots │ Plugin browser │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

### Responsive behavior

| Width | Behavior |
|---|---|
| ≥ 1440 px | Full strips, detail drawer docked at the bottom |
| 1024 to 1439 px | Compact strips, drawer as overlay |
| < 1024 px | Inputs and buses as tabs; strips scroll horizontally |
| Mini mode | A single row: per-strip meter, mute, and fader for each strip and bus. Always on top, optional |

## Signature widgets

- **Meter.** Dual-channel, 60 dB scale with a perceptual taper, peak-hold tick
  (1.5 s hold, 20 dB/s release), clip latch, RMS body behind the peak line.
- **Fader.** Long throw, fine adjustment with Shift, double-click to unity,
  scroll to nudge 0.5 dB, value bubble while dragging.
- **Routing row.** A1 to Bn as pill toggles directly on the strip, the
  Voicemeeter gesture users already know.
- **EQ editor.** Live analytic curve from `magnitude_db`, draggable band nodes,
  scroll to change Q, optional real-time spectrum behind the curve.
- **Privacy badge.** Lock glyph in the bus header and in the window title bar;
  opening a privacy bus requires a press-and-hold of 600 ms.

## Interaction principles

- Every control is reachable by keyboard; AccessKit exposes all widgets.
- Every change is undoable (Ctrl+Z), including routing and plugin moves.
- Values are typed directly by double-clicking any readout.
- No modal dialogs in the mixing surface.

## Performance budget

- 144 Hz while meters move; on-demand repaint when all meters are below
  -90 dBFS or the window is hidden.
- UI under 1% CPU when idle; frame time under 4 ms on integrated GPUs.
- The UI never blocks on the engine: it reads meters from atomics and sends
  commands through the session.
