# ADR 0006: Privacy buses

- Status: Accepted
- Date: 2026-12-19

## Context

Users route a bus (for example B2) to a class or meeting application and keep
it muted so an accidental unmute in that application leaks nothing. In
Voicemeeter this relies on the user remembering the state across restarts.

## Decision

A bus flagged `privacy = true`:
- is muted every time the engine starts, regardless of saved state;
- shows a persistent lock badge in the interface and tray;
- opens only through a deliberate action (press-and-hold in the interface, an
  explicit command elsewhere), which emits `PrivacyBusOpened`;
- from M3, its virtual device is absent from the OS while the bus is disabled.

## Consequences

- The guarantee is structural, not a matter of discipline.
- Opening a privacy bus takes one extra deliberate gesture.
