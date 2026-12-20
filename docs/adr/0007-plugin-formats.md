# ADR 0007: Plugin formats and hosting model

- Status: Accepted (implementation in M4)
- Date: 2026-12-19

## Context

The primary motivation for plugin hosting is removing the external host
(Cantabile through Patch Insert) from the user's chain. Evidence in
[research/plugin-hosting.md](../research/plugin-hosting.md).

## Decision

- Host CLAP (via `clack-host`) and VST3 (via the `vst3` crate with an in-house
  safe wrapper). VST3 SDK 3.8 is MIT, compatible with Ovra's license.
- No VST2. LV2 considered for v1.x.
- Audio processing in-process on the clock thread; scanning always out of process.
- Editors in floating native windows.
- Optional per-plugin sandbox process in v1.

## Consequences

- Covers the large majority of commercial and free effects on both platforms.
- A misbehaving plugin can still crash the engine until sandboxing lands;
  mitigated by crash-safe autosave and a blocklist.
