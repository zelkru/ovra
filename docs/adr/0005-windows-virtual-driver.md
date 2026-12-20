# ADR 0005: Windows virtual audio driver

- Status: Accepted (implementation in M5)
- Date: 2026-12-19

## Context

Windows offers no user-mode way to create audio endpoints that unmodified
applications can select. Virtual inputs and B buses therefore require a kernel
driver. `windows-drivers-rs` has no safe PortCls or ACX audio bindings.
Production drivers need an EV certificate and attestation signing.

## Decision

- Until M5, use existing virtual cables (VB-CABLE, VAC, Voicemeeter VAIO) and,
  from M3, process loopback capture.
- In M5, ship a minimal C/C++ WaveRT driver (ACX preferred, SysVAD as reference)
  that exposes configurable endpoints and only moves samples through
  shared-memory rings. All DSP remains in the Rust engine, which is clock master.
- Sign through Partner Center attestation; distribute with the Ovra installer.

## Consequences

- A small, auditable kernel component with minimal crash surface.
- Recurring certificate cost and an organizational Partner Center account.
- Revisit a Rust driver once ACX bindings mature.
