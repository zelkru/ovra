# Ovra Documentation

| Section | Documents |
|---|---|
| **Start here** | [Master brief](00-master-brief.md) · [Status and handoff](planning/status.md) |
| **Product** | [Vision](product/vision.md) · [Feature matrix](product/feature-matrix.md) · [User requirements](product/user-requirements.md) |
| **Architecture** | [Overview](architecture/overview.md) · [Audio engine](architecture/audio-engine.md) · [DSP](architecture/dsp.md) · [Plugin hosting](architecture/plugin-hosting.md) · [Virtual devices](architecture/virtual-devices.md) · [User interface](architecture/user-interface.md) · [Voice presets](architecture/voice-presets.md) · [Control protocol](architecture/control-protocol.md) · [Scene format](architecture/scene-format.md) |
| **Planning** | [Roadmap](planning/roadmap.md) · [Status](planning/status.md) · [Decision log](planning/decisions.md) |
| **Decisions (ADR)** | [0001 Rust and workspace](adr/0001-rust-and-workspace-layout.md) · [0002 Audio backends](adr/0002-audio-backends.md) · [0003 Single clock, flat graph](adr/0003-single-clock-flat-graph.md) · [0004 egui](adr/0004-user-interface-egui.md) · [0005 Windows driver](adr/0005-windows-virtual-driver.md) · [0006 Privacy buses](adr/0006-privacy-buses.md) · [0007 Plugin formats](adr/0007-plugin-formats.md) |
| **Research** | [Audio I/O](research/audio-io.md) · [Plugin hosting](research/plugin-hosting.md) · [Virtual devices](research/virtual-devices.md) · [Voicemeeter Banana](research/voicemeeter-banana.md) · [UI framework](research/ui-framework.md) |
| **Development** | [Branching and integration](development/branching.md) · [Building](development/building.md) · [Windows bundle](development/windows-bundle.md) · [Quality](development/quality.md) |

## Conventions

- Documentation is written in English and versioned with the code.
- Architectural changes begin as an ADR; smaller decisions go to the decision log.
- `planning/status.md` is updated at the end of every working session.
