# ADR 0004: egui for the user interface

- Status: Accepted
- Date: 2026-12-19

## Context

The interface is dominated by custom, continuously animated widgets (meters,
faders, EQ curves) and must be beautiful, responsive, accessible, and cheap
when idle on Windows and Linux (X11 and Wayland). Candidates: egui, Slint,
iced, Vizia, Xilem, webview toolkits. Evidence in
[research/ui-framework.md](../research/ui-framework.md).

## Decision

egui 0.38 on eframe with the wgpu backend, with all visual decisions owned by an
`ovra-ui` design-system crate. Plugin editors use separate native windows.

## Consequences

- Full control over rendering; the polished look is our responsibility.
- Accessibility through AccessKit.
- Slint remains the fallback if declarative tooling becomes more valuable; the
  control protocol limits switching cost.
