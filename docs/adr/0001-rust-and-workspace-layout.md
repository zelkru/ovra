# ADR 0001: Rust and a layered workspace

- Status: Accepted
- Date: 2026-12-19

## Context

Ovra runs a hard real-time audio path next to a rich interface, plugin hosting,
and platform integration on two operating systems. Defects on the audio path are
audible; memory safety defects in plugin and device code crash the whole console.

## Decision

Implement Ovra in Rust as a Cargo workspace of small crates with strictly
downward dependencies. Platform-independent crates (`ovra-dsp`, `ovra-scene`,
`ovra-control`, `ovra-graph`) forbid `unsafe` and are fully testable without
audio hardware. Platform code is confined to `ovra-engine`, `ovra-plugin`,
`ovra-vdev`, and `ovra-app`.

## Consequences

- No garbage collector or runtime pauses; deterministic real-time behavior.
- Ownership makes the lock-free hand-off between threads explicit.
- FFI is required for VST3 (COM), CLAP (C), and OS audio APIs; it is isolated
  behind safe wrappers.
- The Windows driver is the single exception (ADR 0005).
