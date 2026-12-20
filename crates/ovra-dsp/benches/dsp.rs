//! Per-block cost of every processor: 256 frames, stereo, 48 kHz.

use criterion::{black_box, criterion_group, criterion_main, Criterion};
use ovra_dsp::biquad::{Biquad, BiquadCoefficients, FilterKind};
use ovra_dsp::{
    Compressor, CompressorParams, DeEsser, DeEsserParams, DelayLine, EqBand, Gate, GateParams,
    Limiter, LimiterParams, ParametricEq, StereoResampler,
};

const FRAMES: usize = 256;
const SR: f32 = 48_000.0;

/// Deterministic broadband test signal, loud enough to engage dynamics.
fn signal() -> (Vec<f32>, Vec<f32>) {
    let mut seed = 0x1234_5678_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    };
    let l: Vec<f32> = (0..FRAMES)
        .map(|i| 0.5 * (i as f32 * 0.13).sin() + 0.3 * noise())
        .collect();
    let r: Vec<f32> = l.iter().map(|v| v * 0.9).collect();
    (l, r)
}

fn benches(c: &mut Criterion) {
    let (src_l, src_r) = signal();
    let mut l = src_l.clone();
    let mut r = src_r.clone();

    let mut biquad = Biquad::new(BiquadCoefficients::design(
        FilterKind::Peak,
        SR,
        1_000.0,
        1.0,
        4.0,
    ));
    c.bench_function("biquad/256x1", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            biquad.process(black_box(&mut l));
        })
    });

    let mut eq = ParametricEq::<2>::new(SR);
    for (i, f) in [100.0, 300.0, 1_000.0, 3_500.0, 9_000.0].iter().enumerate() {
        eq.set_band(i, EqBand::new(FilterKind::Peak, *f, 1.0, 3.0));
    }
    c.bench_function("parametric_eq/5_bands_stereo", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            eq.process(black_box(&mut [&mut l, &mut r]));
        })
    });

    let mut comp = Compressor::new(SR, CompressorParams::default());
    c.bench_function("compressor/stereo", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            comp.process(black_box(&mut [&mut l, &mut r]));
        })
    });

    let mut gate = Gate::new(SR, GateParams::default());
    c.bench_function("gate/stereo", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            gate.process(black_box(&mut [&mut l, &mut r]));
        })
    });

    let mut deesser = DeEsser::<2>::new(SR, DeEsserParams::default());
    c.bench_function("deesser/stereo", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            deesser.process(black_box(&mut [&mut l, &mut r]));
        })
    });

    let mut limiter = Limiter::<2>::new(SR, LimiterParams::default());
    c.bench_function("limiter/stereo", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            limiter.process(black_box(&mut [&mut l, &mut r]));
        })
    });

    let mut delay = DelayLine::<2>::new(9_600);
    delay.set_delay_samples(2_400);
    c.bench_function("delay_line/stereo", |b| {
        b.iter(|| {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            delay.process(black_box(&mut [&mut l, &mut r]));
        })
    });

    let mut resampler = StereoResampler::new(44_100.0, 48_000.0);
    let mut out_l = vec![0.0_f32; FRAMES];
    let mut out_r = vec![0.0_f32; FRAMES];
    c.bench_function("resampler/44.1k_to_48k", |b| {
        b.iter(|| {
            let mut i = 0;
            resampler.process(black_box(&mut out_l), black_box(&mut out_r), || {
                let v = (src_l[i % FRAMES], src_r[i % FRAMES]);
                i += 1;
                Some(v)
            });
        })
    });
}

criterion_group!(dsp, benches);
criterion_main!(dsp);
