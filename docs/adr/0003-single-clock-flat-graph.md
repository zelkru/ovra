# ADR 0003: Single clock, flat graph, routing mask

- Status: Accepted
- Date: 2026-12-19

## Context

A console mixer's topology is fixed in shape: strips feed buses, buses feed
devices. A general node graph adds scheduling cost and complexity without
enabling any target workflow.

## Decision

- The graph is two flat arrays (strips, buses) processed in order within the
  callback of one clock device.
- Routing is a `u32` bitmask per strip; summing iterates set bits only.
- Structural edits build a new `Mixer` off-thread and swap it in (SES-2);
  parameter edits are commands applied in place.

## Consequences

- Constant, predictable per-block cost; trivial to reason about.
- At most 32 buses per scene.
- Parallel processing (v1) parallelizes strips, then buses, without a general
  scheduler.
