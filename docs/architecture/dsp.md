# DSP Design

All processors live in `ovra-dsp`, are `#![forbid(unsafe_code)]`, and follow
one contract: configuration may allocate, processing never does.

## Processors

### Biquad filters

RBJ Audio EQ Cookbook designs computed in `f64`, run in transposed direct form
II in `f32`. TDF-II has the best numerical behavior of the direct forms for
coefficient changes at audio rate. State persists across coefficient updates
so retuning a running filter does not click. Shapes: peak, low shelf, high
shelf, high-pass, low-pass, band-pass, notch.

`BiquadCoefficients::magnitude_db` evaluates the analytic response; the
interface uses it to draw EQ curves, and the tests use it to verify designs.

### Parametric EQ

Eight bands per strip and per bus (`EQ_BANDS`). Disabled bands cost nothing.
The built-in *Broadcast Voice* preset: high-pass 80 Hz, low shelf +1.5 dB at
150 Hz, -3 dB at 350 Hz (mud), +2.5 dB at 3.5 kHz (presence), high shelf
+2 dB at 10 kHz (air).

### Gate

Peak detector with hysteresis (close threshold sits 4 dB under the open
threshold), hold time, separate attack and release, and a configurable floor
(`range_db`) so the gate can duck instead of mute.

### Compressor

Feed-forward, log-domain peak compressor with a quadratic soft knee. The static
curve is exposed as `CompressorParams::transfer_db` for the interface graph.
Gain reduction is smoothed in the dB domain with attack/release ballistics,
then makeup gain is applied.

### Stereo linking

Gate and compressor detect on the maximum absolute value across channels and
apply one gain to all channels, preserving the stereo image.

### Smoothing

`SmoothedValue` is a one-pole exponential smoother configured by time to 99.3%
(five time constants). Faders and mutes ramp over 8 ms. A settled smoother
takes a constant fast path, and unity gain is skipped entirely.

### Metering

The audio thread computes block peak and a 300 ms integrated RMS per channel
and publishes them through atomics. Ballistics (peak hold, release) belong to
the interface. Peaks are published with `fetch_max` and reset by `swap(0)` on
read, so no transient between two UI frames is ever missed.

### Bus safety clipper

Every bus output is clamped to -0.1 dBFS. This is a last line of defense for
hearing and downstream encoders, not a limiter; M2 adds a true-peak lookahead
limiter per bus with the clipper retained behind it.

## Planned processors

| Processor | Milestone | Notes |
|---|---|---|
| De-esser | M2 | Split-band compressor on a 4 to 9 kHz sidechain |
| Bus limiter | M2 | Lookahead 1.5 ms, true-peak aware |
| Noise suppression | M3 | RNNoise-class model, opt-in per strip |
| Delay line | M2 | Per-bus alignment and plugin delay compensation |
| "Amount" macro | M2 | One knob that scales a preset chain |

## Verification

Every processor has unit tests that check its analytic behavior: filter gain at
the design frequency, compressor steady-state reduction against the transfer
curve, gate open and close behavior, smoother convergence time, and meter
accuracy on a full-scale sine. Benchmarks (`criterion`, M2) track cost per
sample for each processor and fail CI on regressions above 10%.
