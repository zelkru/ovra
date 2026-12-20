# Research: User Interface Framework

Status: current as of 2026-12-19 (versions from crates.io).

| Framework | Version | Verdict |
|---|---|---|
| egui / eframe | 0.38 | **Selected.** Immediate mode with a full custom painter, AccessKit accessibility, redraw on demand, largest and most active ecosystem. Polish requires a dedicated design-system layer. |
| Slint | 1.19 | Strong alternative: declarative markup, designer tooling, animations. Licensing (GPLv3, royalty-free with attribution, or commercial) is a constraint for an MIT project. |
| iced | 0.14 | Elm architecture, reactive rendering. Slow release cadence; accessibility in progress. |
| Vizia | 0.5 | Audio-oriented widgets, CSS styling. Small community, pre-1.0 churn. |
| Xilem | 0.5 | Research grade. |
| Tauri / Dioxus | 2.13 / 0.7 | Webview latency for 144 Hz meters, weak WebKitGTK performance on Linux, no native child windows. Rejected. |

## Rationale for egui

1. A meter-heavy mixer redraws continuously while audio flows; immediate mode
   costs nothing extra there, and `request_repaint_after` keeps idle CPU near zero.
2. Faders, knobs, VU/PPM meters, EQ curves with draggable nodes, and the routing
   matrix are straightforward with the `Painter` API.
3. Plugin editors live in separate native windows (see
   [plugin-hosting.md](plugin-hosting.md)), so the toolkit choice does not
   constrain plugin support.
4. The UI talks to the engine only through the control protocol, which bounds
   the cost of changing toolkit later.

## Meter transport

- Peaks and RMS: `AtomicU32` with `f32` bits per channel. Non-negative floats
  order like their bit patterns, so `fetch_max` accumulates a "peak since last
  frame" and the UI reads with `swap(0)` and never misses a transient.
- Spectra and gain-reduction histories: `triple_buffer`.
- Ballistics (peak hold, 20 dB/s release, dB conversion) in the UI thread.
- Repaint at display rate only while any meter is above -90 dBFS.

Test at 125% and 150% scaling on X11 and Wayland, where most scaling defects appear.
