# Audio Engine

## Clock model

One output device is the **clock device**. By default it is the device of the
bus named in `engine.clock_bus` (A1 in the default scene), or the system
default output when that bus has no device. The clock device's callback runs
the graph; every other device is a *follower* attached through a ring buffer.

This differs from Voicemeeter in one important way: the clock is a property
of the scene, not a hard requirement on A1, and from M3 onward the engine fails
over to a fallback clock when the clock device disappears.

## Block processing

```text
clock callback (N frames)
 ├─ drain command queue → Mixer::apply
 └─ for each chunk of ≤ MAX_BLOCK frames:
     ├─ for each input link: trim excess, read ring → strip input (silence on underrun)
     ├─ Mixer::process(chunk)
     ├─ for each output link: bus output → ring
     └─ clock bus output → device buffer (interleaved)
```

`MAX_BLOCK` is 1024 frames. Larger device callbacks are processed in several
graph blocks. All buffers are sized at build time.

## Device links

Every device other than the clock device connects through a **link**: an SPSC
ring of interleaved stereo `f32` (16384 frames) plus a 64-tap polyphase
windowed-sinc resampler (`ovra_dsp::StereoResampler`, 512 phases,
Blackman-Harris window, cutoff at 0.92 of the lower Nyquist). Inputs resample
from the device rate to the clock rate on the writer side; follower outputs
resample from the clock rate to the device rate on the reader side. A link
between two devices at the same nominal rate runs the same code at ratio 1.

The ring target is measured in source frames. The reader consumes
`need` frames per callback.

```text
reserve = max(need, source_period) / 2
target = need + source_period / 2 + reserve + 16
```

Balanced and Performance cap the hardware input reserve at 2 ms when a source packet spans at least 1.5 output blocks. This cap lasts until
the first underrun. The reader waits for `need + source_period` frames
and trims stale microphone audio before the first read. When source packets
are larger than output blocks, trimming preserves at least one packet plus
one read. For 480 input frames and 128 output frames the initial floor is
608 frames. Four immediate reads need 512 frames, more than the 480-frame
steady target. Matched 480-frame callbacks retain the full 976-frame target
because independent clocks can slip a whole packet.
All links trim excess audio when the queue exceeds `3 * target + 1024`.

In WASAPI shared low-latency mode, Ovra queues one render period plus the
larger of half a period or 2 ms, capped at the endpoint capacity. A 480-frame
period at 48 kHz therefore targets 720 queued frames when capacity allows.
These queue sizes exclude hardware, driver and plugin delay.

`LinkStats` exposes, per link: fill, target, correction in ppm, underruns,
overflows, trimmed frames, source period, and the latency the link adds in
milliseconds. Resampler residual is below -80 dB for 44.1 to 48 kHz and below
-70 dB for 48 to 44.1 kHz.

## Clock drift

Independent devices drift by tens to hundreds of ppm. A PI controller per link
reads the smoothed ring fill (0.4 s time constant) and adjusts the resampler
ratio around its nominal value:

| Parameter | Value |
|---|---|
| Proportional gain | 0.002 per frame of error, normalized to target |
| Integral gain | 0.0004 |
| Correction limit | ±0.5% (anti-windup clamps the integrator) |

Simulation tests drive links with +300 ppm and -200 ppm drift and with 44.1 to
48 kHz conversions in both directions; the fill settles within tolerance with
no underruns after the start gate. Virtual devices served by Ovra itself
(PipeWire nodes, the future Windows driver) are clocked by the engine and run
at ratio 1 with no correction.

## Graph replacement

Structural edits that leave devices unchanged (adding or removing inserts,
changing routing masks, enabling processors, privacy changes) do not restart
streams. The control thread builds a complete new `Mixer` from the edited
scene, sends it to the clock callback over an SPSC ring of `Box<Mixer>`, and
the callback swaps it in between blocks. The retired graph goes back over a
second ring (the graveyard) and is dropped on the control thread, so the audio
thread never frees memory. Meters are re-bound to the new graph at the same
moment. Edits that change devices, strip or bus count, or engine settings
restart the engine.

## Session

`ovra_engine::Session` is the single owner of console state for every front
end (CLI, desktop app, remote API):

- Holds the authoritative `Scene`, its file path, and the running engine.
- Applies `Command`s to both the scene and the engine, so the saved file always
  matches what is heard.
- Keeps an undo and redo history. Continuous edits to the same control within
  600 ms coalesce into one undo step.
- Captures and recalls snapshots (mix state only, never devices).
- Autosaves one second after the last change.
- Enforces privacy: loading a scene closes every privacy bus, and a privacy bus
  opens only through `open_privacy_bus`. A plain unmute command is refused.
- Chooses, per edit, between sending commands, replacing the graph, or
  restarting the engine.
- Instantiates plugin inserts through an installed plugin loader.

## Backends

All device I/O goes through `ovra-backend`, an object-safe `Backend` trait
with closure helpers (`BackendExt::open_output`, `open_input`,
`open_process_loopback`).

| Platform | Default backend | Notes |
|---|---|---|
| Windows | Native WASAPI (`wasapi` crate) | One thread per stream, MMCSS "Pro Audio" at critical priority, event driven. Shared, shared low-latency (`IAudioClient3`), and exclusive modes. Process loopback capture. |
| Linux | cpal (ALSA through PipeWire) | Virtual devices are native PipeWire nodes (see [Virtual Devices](virtual-devices.md)). |
| Any | cpal fallback | Selectable for diagnostics. |

Streams deliver interleaved `f32` at the negotiated rate and channel count,
which can differ from the request. The engine reads `StreamInfo` on every
callback, so links and channel mapping follow what the device actually
opened. Device failures surface as `DeviceLost` events from
`EngineHandle::poll_events`.

Start order: the clock stream opens first, the graph is built at the rate it
negotiated, and the graph state is handed to the running callback through a
one-slot ring. Until then the clock device outputs silence.

## Latency profiles

| Profile | Windows mode | Behavior |
|---|---|---|
| Safe | Shared | System mixer period (10 ms on most devices) |
| Balanced (default) | Shared low latency | `IAudioClient3` at the engine minimum period; falls back to shared when the device does not support it |
| Performance | Exclusive | Device minimum period; a device held by another application falls back to shared low latency |

`engine.buffer_frames` overrides the period when non-zero.

Measured on the reference Windows machine (48 kHz, release build):

| Device | Safe | Balanced | Exclusive minimum |
|---|---|---|---|
| Voicemeeter VAIO devices | 10.00 ms | 2.67 ms (128 frames) | 2.00 ms (96 frames) |
| USB and HDMI outputs | 10.00 ms | 10.00 ms (hardware minimum) | 3.00 ms (144 frames) |
| VB-CABLE | 10.00 ms (441 frames at 44.1 kHz) | 10.00 ms | events every 15.6 ms regardless of period |

A 5-second smoke run with the clock on Voicemeeter Input in the Balanced
profile ran at about 375 callbacks per second with zero underruns. Long soak
tests are tracked in the roadmap (QA-3). VB-CABLE
delivers exclusive-mode events on a 15.6 ms cadence whatever period is
requested, so it should stay in a shared mode.

The `ovra latency` command measures round-trip latency through any output and
input pair with a log sweep and cross-correlation. Through VB-CABLE in shared
mode at 44.1 kHz the median of five runs was 24 ms (range 17 to 26 ms).

## Device lifecycle and recovery (milestone M3)

- Devices are referenced by name in the scene and resolved at start, with
  exact-match preference over substring match.
- The device watcher subscribes to OS notifications (`IMMNotificationClient`,
  PipeWire registry). On loss: the link is detached, the strip shows
  "Disconnected", and the engine continues. On return: the link is rebuilt and
  reattached without restarting other streams.
- Clock device loss: the engine rebuilds on the configured fallback clock
  within 250 ms.

## Real-time hygiene checklist

- Thread priority: MMCSS "Pro Audio" on Windows, rtkit/SCHED_FIFO on Linux.
- FTZ/DAZ set at callback entry (M2); explicit denormal flushing in all
  recursive filters already in place.
- `assert_no_alloc` wraps the clock callback in debug builds (M2).
- No `println!`, logging, or `Mutex` in callbacks; errors are posted as events.
