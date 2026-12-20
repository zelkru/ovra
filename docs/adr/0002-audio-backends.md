# ADR 0002: Audio backends

- Status: Accepted
- Date: 2026-12-19

## Context

cpal 0.18 covers WASAPI and PipeWire with a portable API but lacks
`IAudioClient3`, exclusive mode control, and shared clocking. The `wasapi`
crate exposes all of WASAPI, including small shared periods and application
loopback. Native PipeWire is required for virtual devices on Linux.

## Decision

- M1 uses cpal on both platforms.
- M2 introduces an internal backend trait; Windows moves to the `wasapi` crate
  with MMCSS "Pro Audio" threads, small periods, and per-device exclusive mode.
- M3 adds a native PipeWire backend, process loopback strips, and an optional
  ASIO build feature.
- One device is the clock; all others attach through SPSC rings with adaptive
  resampling (M2).

## Consequences

- Working audio from day one, without blocking on backend work.
- Two backend implementations per platform during the transition; the trait
  keeps the engine agnostic.
- ASIO stays optional because its SDK license is proprietary or GPLv3, while
  Ovra is MIT.
