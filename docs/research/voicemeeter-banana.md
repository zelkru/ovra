# Research: Voicemeeter Banana Reference

Status: current as of 2026-12-19 (Voicemeeter 2.1.3.4, manual v2.1.1.3).
Sources: https://vb-audio.com/Voicemeeter/banana.htm,
https://vb-audio.com/Voicemeeter/VoicemeeterBanana_UserManual.pdf

## Topology

- 3 hardware input strips, 2 virtual input strips (VAIO "Input" and "AUX"),
  each virtual input up to 8 channels.
- 5 buses: A1 to A3 (physical outputs), B1 and B2 (virtual recording devices).
  8 channels per bus.
- A1 is the master: it sets the DSP sample rate and clock. A missing A1 breaks
  everything.
- Virtual ASIO: 2 virtual I/O, plus the 22-channel Insert ASIO used by Patch Insert.

## Controls

Hardware strip: gain (-60 to +12 dB), strip limiter, A1 to B2 routing buttons,
mono, solo, mute, Intellipan (3D pan, color panel X/Y, modulation), one-knob
compressor and gate, device selector.

Virtual strip: gain, routing, mono, solo, mute, 3-band EQ.

Bus: fader, mute, mono, EQ enable, limiter. Parametric EQ with 6 cells per channel.
Twelve bus modes (Normal, Mix-Down A/B, Stereo Repeat, Composite, Up-Mix TV,
Up-Mix 2.1/4.1/6.1, Center Only, LFE Only, Rear Only).

## Other features

Patch Insert (external ASIO host), tape deck recorder/player, VBAN network audio,
Macro Buttons application, Remote API (`VoicemeeterRemote64.dll`), MIDI learn,
XML presets, system tray, Restart Audio Engine, per-driver buffering.

## Pain points Ovra addresses

| Pain point | Ovra answer |
|---|---|
| Crackling, robot voice, "Restart Audio Engine" as the fix | Real-time safe engine, drift compensation, automatic device recovery |
| Manual sample-rate alignment across devices | Per-device adaptive resampling (M2) |
| A1 mandatory as master clock | Any bus can be the clock; automatic failover (M3) |
| Patch Insert plus Cantabile for plugins; insert with no host mutes the channel | Native CLAP and VST3 inserts |
| Opaque buffer tuning per driver model | Three latency profiles with measured results |
| Fixed-size dated interface | Responsive GPU interface, scalable, themable |
| Windows only | Windows and Linux |
| Default device churn after updates and sleep | Device identity tracking and role management |
| Separate application for macros | Integrated actions, hotkeys, and MIDI |
