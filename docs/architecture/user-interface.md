# User Interface

## Stack

egui on eframe with the wgpu backend, plus `ovra-ui`, a design-system crate
that owns every color, metric, typeface, and custom widget. Rationale in
[research/ui-framework.md](../research/ui-framework.md).

## Design language

Ovra uses Ash. Black is the canvas, neutral grays separate controls and
panels, and color indicates focus, signal and state.

### Color tokens

| Token | Value | Use |
|---|---|---|
| `bg.canvas` | `#000000` | Window background |
| `bg.surface` | `#141414` | Strip and bus panels |
| `bg.raised` | `#181818` | Controls, popovers |
| `line.subtle` | `#292929` | Dividers, fader tracks |
| `text.primary` | `#D8D8D8` | Labels, values |
| `text.secondary` | `#8A8A8A` | Units, captions |
| `accent` | `#82B8C8` | Selection, focus, active routing |
| `signal.low` | `#90A959` | Meter, below -18 dBFS |
| `signal.mid` | `#F4BF75` | Meter, -18 to -6 dBFS |
| `signal.high` | `#D06060` | Meter, above -6 dBFS, clip |
| `state.mute` | `#D06060` at 85% | Mute |
| `state.solo` | `#F4BF75` | Solo |
| `state.privacy` | `#C28CB8` | Privacy bus badge |

The [icon source](../../crates/ovra-app/icon.svg) uses transparent cutouts.
Export it as a 256 px RGBA PNG for the window, header and notification area,
and as a Windows ICO with 16, 24, 32, 48, 64, 128 and 256 px sizes for Explorer.
The [README banner](../assets/ovra.svg) contains outlined lettering.

### Typography and metrics

- Inter for interface text, JetBrains Mono for numeric readouts (tabular figures).
- 4 px spacing grid. Strip width 84 px at 100% scale, compact 64 px.
- Corner radius 10 px on panels, 6 px on controls.
- All metrics scale with the system DPI and a user zoom (75% to 200%).

## Desktop views

Voice opens at 560 by 380 points and shows the first hardware input and the
headphone bus. The view picker also opens Mixer, Advanced and Mini. Mixer
shows routing and voice controls for individual channels. Mini stays on top.

On Windows the notification icon owns the Open and Quit commands. Closing
the main window hides it while audio continues. If the icon cannot be
created, closing the window exits normally. Session maintenance runs in
the eframe logic callback. It schedules a wake every 250 ms even without
a paint pass, so pending saves, retired audio graphs and device events
are serviced while hidden. Active meter redraws are confined to the UI.
The selected view is saved in the per-user preferences. Files written
before the Mixer preference existed default to Voice unless they select
Advanced or Mini.

## Advanced layout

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
