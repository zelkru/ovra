# Research: Virtual Audio Devices

Status: current as of 2026-12-19.

## Windows

**There is no user-mode API that creates an endpoint visible to unmodified
applications.** Core Audio is a thin layer over kernel drivers; APOs attach to
existing endpoints and cannot create devices. Nothing in Windows 11 24H2/25H2
changes this.
- https://learn.microsoft.com/windows/win32/coreaudio/user-mode-audio-components
- https://community.osr.com/t/seeking-assistance-how-to-create-virtual-input-and-output-devices-in-windows-11/59143

### Driver options

| Option | Notes |
|---|---|
| SysVAD (WaveRT / PortCls) | Classic base, multiple endpoints. https://learn.microsoft.com/samples/microsoft/windows-driver-samples/sysvad-virtual-audio-device-driver-sample/ |
| ACX (Audio Class eXtensions on KMDF) | Newer Windows 11 framework; SDCA virtual device sample. Better long-term fit. https://learn.microsoft.com/samples/microsoft/windows-driver-samples/sdcavad/ |
| Thesycon TVirtAudio | Commercial SDK; licensable shortcut. |
| VirtualDrivers/Virtual-Audio-Driver | MIT + MS-PL, SysVAD-derived, beta, test-signed. Study material. https://github.com/VirtualDrivers/Virtual-Audio-Driver |
| Scream | MS-PL, MSVAD-based; shared-memory transport reference. https://github.com/roovio/scream |

`windows-drivers-rs` builds KMDF/WDM drivers but is 0.x with no safe PortCls/ACX
audio bindings. **Decision:** the driver is a small C/C++ WaveRT miniport containing
only a ring buffer; all DSP stays in the Rust engine (ADR 0005).

### Signing (2026)

- Production: attestation signing through Partner Center, which requires an EV
  code-signing certificate (about USD 300 to 600 per year). Fine for a
  direct-download installer; Windows Update distribution needs WHCP/HLK.
  https://learn.microsoft.com/windows-hardware/drivers/dashboard/code-signing-attestation
- Development: `bcdedit /set testsigning on`, Secure Boot off.

### Driver to engine transport

Per endpoint, a locked buffer mapped into the engine process (custom IOCTL,
`MmMapLockedPagesSpecifyCache(UserMode)`) plus a signalling event. The engine
is the clock master and the driver reports positions from it, so no resampling
is needed. Expected latency 2 to 10 ms.

### Per-application capture (no driver)

`ActivateAudioInterfaceAsync` with `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`
(Windows 10 build 20348+, effectively Windows 11) captures one process tree.
Exposed by `wasapi` as `new_application_loopback_client`. Caveats: capture only
(the application still plays to its own endpoint), caller supplies the format.
https://learn.microsoft.com/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/

### MVP interop

Use virtual cables the user already has (VB-CABLE, VAC, Voicemeeter VAIO).
Ovra detects and labels them. Ovra does not redistribute VB-Audio drivers.

## Linux (PipeWire)

- Best design: the engine *is* the node. One `pw_stream` per virtual device with
  `media.class = Audio/Sink` (virtual inputs) or `Audio/Source` (B buses),
  `node.virtual = true`, `node.latency = 128/48000`.
- Alternatives: `support.null-audio-sink` adapter objects, `module-loopback`,
  `pactl load-module module-null-sink` through pipewire-pulse.
  https://docs.pipewire.org/page_module_loopback.html
- Devices vanish when the process exits. That is a feature for privacy buses.
  Persistent devices: systemd user unit, or an exported `pipewire.conf.d` file
  with `object.linger`.
- WirePlumber: give B buses low `priority.session` so they never become the
  default microphone by accident. WirePlumber 0.5 uses SPA-JSON configuration.

## UX lessons from comparable products

- Voicemeeter: fixed, opaque device names; no rename.
- SteelSeries Sonar: one device per channel, sets default and communication roles.
- Elgato Wave Link: renaming a channel renames the OS device; removing hides it.

Adopted: user-renameable devices that track strip and bus names; a disabled bus
is *absent* from the OS, not just silent.
