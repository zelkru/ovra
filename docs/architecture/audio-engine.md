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

## Rings and latency budget

Each follower device has one SPSC ring of interleaved stereo `f32` with
capacity for eight maximum blocks. The clock side keeps at most **three
blocks** of queued audio per input: anything beyond is trimmed, bounding the
latency a fast-running input can accumulate. Underruns are filled with silence
and counted.

Counters exposed by `EngineStats`: `callbacks`, `underruns`, `trimmed`.

## Clock drift (milestone M2)

Independent devices drift by tens of ppm, which at 48 kHz is a slip of one
sample every few hundred milliseconds. The MVP trims or pads, which is
inaudible at low drift but can click under sustained drift. M2 replaces this
with adaptive resampling:

1. Each follower link measures ring fill once per block.
2. A PI controller drives the fill toward a target of 1.5 blocks.
3. The controller output sets the ratio of a `rubato` asynchronous resampler
   (`set_resample_ratio_relative`, bounded to ±1%).
4. Devices at a different nominal rate use the same path with a fixed base ratio.

Virtual devices served by Ovra itself (PipeWire nodes, the Windows driver) are
clocked by the engine and never need resampling.

## Backends

| Milestone | Windows | Linux |
|---|---|---|
| M1 (MVP) | cpal (WASAPI shared) | cpal (PipeWire host) |
| M2 | `wasapi` crate: IAudioClient3 small periods, MMCSS Pro Audio, exclusive mode per device | Native PipeWire streams with `node.latency` and locked quantum |
| M3 | Optional ASIO build feature; application loopback strips | JACK fallback |

The backend abstraction (`ovra-engine::backend`, M2) exposes: enumerate,
open endpoint with a ring, report clock position, notify hot-plug.

## Latency profiles

| Profile | Windows | Linux | Target round trip |
|---|---|---|---|
| Safe | Shared, 10 ms period | quantum 256 | under 25 ms |
| Balanced | IAudioClient3 at the driver minimum | quantum 128 | under 10 ms |
| Performance | Exclusive or ASIO, 64 to 128 frames | quantum 64, locked | under 5 ms |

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
