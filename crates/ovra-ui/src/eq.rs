//! Parametric EQ editor: analytic response curve with draggable band nodes.
//!
//! The curve is the sum of every enabled band's magnitude response in dB
//! (cascaded biquads multiply, so decibels add), computed from the same
//! coefficient design the audio thread uses.

use egui::{
    epaint::Mesh, pos2, vec2, Align2, Color32, Id, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use ovra_dsp::biquad::{BiquadCoefficients, FilterKind};
use ovra_scene::{EqBandConfig, FilterShape};

use crate::readout::readout_edit;
use crate::toggle::toggle;
use crate::tokens::{color, font, radius};

/// Number of EQ bands per processor.
pub const BAND_COUNT: usize = 8;
pub const FREQ_MIN: f32 = 20.0;
pub const FREQ_MAX: f32 = 20_000.0;
/// The plot spans +/- this many dB.
pub const GAIN_RANGE: f32 = 18.0;
pub const Q_MIN: f32 = 0.1;
pub const Q_MAX: f32 = 18.0;

/// Frequency to normalized x (`0..=1`) on a log axis.
pub fn freq_to_t(freq: f32) -> f32 {
    let f = freq.clamp(FREQ_MIN, FREQ_MAX);
    (f.ln() - FREQ_MIN.ln()) / (FREQ_MAX.ln() - FREQ_MIN.ln())
}

/// Inverse of [`freq_to_t`].
pub fn t_to_freq(t: f32) -> f32 {
    (FREQ_MIN.ln() + t.clamp(0.0, 1.0) * (FREQ_MAX.ln() - FREQ_MIN.ln())).exp()
}

pub fn filter_kind(shape: FilterShape) -> FilterKind {
    match shape {
        FilterShape::Peak => FilterKind::Peak,
        FilterShape::LowShelf => FilterKind::LowShelf,
        FilterShape::HighShelf => FilterKind::HighShelf,
        FilterShape::HighPass => FilterKind::HighPass,
        FilterShape::LowPass => FilterKind::LowPass,
        FilterShape::BandPass => FilterKind::BandPass,
        FilterShape::Notch => FilterKind::Notch,
    }
}

/// True for shapes whose gain parameter does something.
pub fn shape_has_gain(shape: FilterShape) -> bool {
    matches!(
        shape,
        FilterShape::Peak | FilterShape::LowShelf | FilterShape::HighShelf
    )
}

/// A sensible starting band for slot `i`, spread across the spectrum.
pub fn default_band(i: usize) -> EqBandConfig {
    const FREQS: [f32; BAND_COUNT] = [
        80.0, 200.0, 450.0, 1_000.0, 2_500.0, 5_000.0, 9_000.0, 14_000.0,
    ];
    EqBandConfig {
        enabled: false,
        shape: FilterShape::Peak,
        freq: FREQS[i.min(BAND_COUNT - 1)],
        q: 1.0,
        gain_db: 0.0,
    }
}

/// Pads a band list to [`BAND_COUNT`] entries.
pub fn padded(bands: &[EqBandConfig]) -> [EqBandConfig; BAND_COUNT] {
    std::array::from_fn(|i| bands.get(i).copied().unwrap_or_else(|| default_band(i)))
}

fn coefficients(
    bands: &[EqBandConfig; BAND_COUNT],
    sample_rate: f32,
) -> [Option<BiquadCoefficients>; BAND_COUNT] {
    std::array::from_fn(|i| {
        let b = &bands[i];
        b.enabled.then(|| {
            BiquadCoefficients::design(filter_kind(b.shape), sample_rate, b.freq, b.q, b.gain_db)
        })
    })
}

/// Combined response in dB at `freq`.
pub fn response_db(bands: &[EqBandConfig; BAND_COUNT], sample_rate: f32, freq: f32) -> f32 {
    coefficients(bands, sample_rate)
        .iter()
        .flatten()
        .map(|c| c.magnitude_db(sample_rate, freq))
        .sum()
}

/// Samples the combined response at `n` log-spaced frequencies.
pub fn sample_response(bands: &[EqBandConfig; BAND_COUNT], sample_rate: f32, n: usize) -> Vec<f32> {
    let coeffs = coefficients(bands, sample_rate);
    (0..n)
        .map(|i| {
            let f = t_to_freq(i as f32 / (n - 1).max(1) as f32);
            coeffs
                .iter()
                .flatten()
                .map(|c| c.magnitude_db(sample_rate, f))
                .sum()
        })
        .collect()
}

/// Parses a frequency such as `440`, `2.5k`, or `12 kHz`.
pub fn parse_freq(text: &str) -> Option<f32> {
    let t = text.trim().to_ascii_lowercase();
    let t = t.trim_end_matches("hz").trim();
    let (num, mult) = match t.strip_suffix('k') {
        Some(n) => (n.trim(), 1000.0),
        None => (t, 1.0),
    };
    num.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v * mult)
}

fn fmt_freq(f: f32) -> String {
    if f >= 1000.0 {
        format!("{:.2}k", f / 1000.0)
    } else {
        format!("{f:.0}")
    }
}

/// One edit made in the editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqEdit {
    pub band: u8,
    pub config: EqBandConfig,
}

/// Short label per shape.
const SHAPES: [(FilterShape, &str); 7] = [
    (FilterShape::Peak, "Bell"),
    (FilterShape::LowShelf, "LS"),
    (FilterShape::HighShelf, "HS"),
    (FilterShape::HighPass, "HP"),
    (FilterShape::LowPass, "LP"),
    (FilterShape::BandPass, "BP"),
    (FilterShape::Notch, "Notch"),
];

/// The EQ editor widget.
#[derive(Debug)]
pub struct EqEditor<'a> {
    bands: [EqBandConfig; BAND_COUNT],
    enabled: bool,
    sample_rate: f32,
    selected: &'a mut usize,
    height: f32,
    id: Id,
}

impl<'a> EqEditor<'a> {
    pub fn new(
        id: impl std::hash::Hash + std::fmt::Debug,
        bands: &[EqBandConfig],
        enabled: bool,
        sample_rate: f32,
        selected: &'a mut usize,
    ) -> Self {
        Self {
            bands: padded(bands),
            enabled,
            sample_rate,
            selected,
            height: 190.0,
            id: Id::NULL.with(id),
        }
    }

    pub fn height(mut self, h: f32) -> Self {
        self.height = h;
        self
    }

    /// Draws the editor and returns the edit made this frame, if any.
    pub fn show(self, ui: &mut Ui) -> Option<EqEdit> {
        let Self {
            bands,
            enabled,
            sample_rate,
            selected,
            height,
            id,
        } = self;
        *selected = (*selected).min(BAND_COUNT - 1);
        let mut edit: Option<EqEdit> = None;

        let width = ui.available_width().max(160.0);
        let (outer, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let plot = Rect::from_min_max(
            pos2(outer.left() + 30.0, outer.top() + 6.0),
            pos2(outer.right() - 8.0, outer.bottom() - 18.0),
        );
        let to_pos = |freq: f32, gain: f32| -> Pos2 {
            pos2(
                plot.left() + freq_to_t(freq) * plot.width(),
                plot.center().y
                    - gain.clamp(-GAIN_RANGE, GAIN_RANGE) / GAIN_RANGE * plot.height() * 0.5,
            )
        };
        let node_pos = |b: &EqBandConfig| {
            to_pos(
                b.freq,
                if shape_has_gain(b.shape) {
                    b.gain_db
                } else {
                    0.0
                },
            )
        };

        // Interaction ------------------------------------------------------
        let pointer = resp.interact_pointer_pos().or_else(|| resp.hover_pos());
        let nearest = |p: Pos2| -> Option<usize> {
            let mut best: Option<(usize, f32)> = None;
            for (i, b) in bands.iter().enumerate() {
                if !b.enabled {
                    continue;
                }
                let d = node_pos(b).distance(p);
                if d <= 14.0 && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((i, d));
                }
            }
            best.map(|(i, _)| i)
        };
        let from_pointer = |p: Pos2, b: &EqBandConfig| -> EqBandConfig {
            let t = ((p.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
            let gain = (plot.center().y - p.y) / (plot.height() * 0.5) * GAIN_RANGE;
            EqBandConfig {
                freq: t_to_freq(t),
                gain_db: if shape_has_gain(b.shape) {
                    (gain.clamp(-GAIN_RANGE, GAIN_RANGE) * 10.0).round() / 10.0
                } else {
                    b.gain_db
                },
                ..*b
            }
        };
        let drag_key = id.with("drag");
        if resp.drag_started() {
            if let Some(i) = pointer.and_then(nearest) {
                ui.data_mut(|d| d.insert_temp(drag_key, i));
                *selected = i;
            }
        }
        if resp.dragged() {
            if let (Some(i), Some(p)) = (ui.data(|d| d.get_temp::<usize>(drag_key)), pointer) {
                let cfg = from_pointer(p, &bands[i]);
                if cfg != bands[i] {
                    edit = Some(EqEdit {
                        band: i as u8,
                        config: cfg,
                    });
                }
            }
        }
        if resp.drag_stopped() {
            ui.data_mut(|d| d.remove_temp::<usize>(drag_key));
        }
        if resp.clicked() {
            if let Some(i) = pointer.and_then(nearest) {
                *selected = i;
            }
        }
        if resp.double_clicked() {
            if let Some(p) = pointer {
                if let Some(i) = nearest(p) {
                    let mut cfg = bands[i];
                    cfg.enabled = false;
                    edit = Some(EqEdit {
                        band: i as u8,
                        config: cfg,
                    });
                } else if plot.contains(p) {
                    if let Some(i) = bands.iter().position(|b| !b.enabled) {
                        let mut cfg = from_pointer(p, &bands[i]);
                        cfg.enabled = true;
                        *selected = i;
                        edit = Some(EqEdit {
                            band: i as u8,
                            config: cfg,
                        });
                    }
                }
            }
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let target = resp.hover_pos().and_then(nearest).unwrap_or(*selected);
                if bands[target].enabled {
                    let mut cfg = bands[target];
                    cfg.q = (cfg.q * (scroll * 0.004).exp()).clamp(Q_MIN, Q_MAX);
                    edit = Some(EqEdit {
                        band: target as u8,
                        config: cfg,
                    });
                    *selected = target;
                }
            }
        }
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Group, true, "Equalizer curve editor")
        });

        // Painting -----------------------------------------------------------
        if ui.is_rect_visible(outer) {
            let painter = ui.painter().with_clip_rect(outer.expand(2.0));
            painter.rect_filled(plot, radius::CONTROL, color::SURFACE);
            let grid = Stroke::new(1.0, color::LINE.gamma_multiply(0.8));
            for f in [
                50.0, 100.0, 200.0, 500.0, 1_000.0, 2_000.0, 5_000.0, 10_000.0,
            ] {
                let x = to_pos(f, 0.0).x;
                painter.line_segment([pos2(x, plot.top()), pos2(x, plot.bottom())], grid);
                painter.text(
                    pos2(x, plot.bottom() + 3.0),
                    Align2::CENTER_TOP,
                    fmt_freq(f),
                    font::mono(9.0),
                    color::TEXT_DIM,
                );
            }
            for g in [-12.0, -6.0, 0.0, 6.0, 12.0] {
                let y = to_pos(100.0, g).y;
                let stroke = if g == 0.0 {
                    Stroke::new(1.0, color::TEXT_DIM.gamma_multiply(0.5))
                } else {
                    grid
                };
                painter.line_segment([pos2(plot.left(), y), pos2(plot.right(), y)], stroke);
                painter.text(
                    pos2(plot.left() - 5.0, y),
                    Align2::RIGHT_CENTER,
                    if g == 0.0 {
                        "0".to_owned()
                    } else {
                        format!("{g:+.0}")
                    },
                    font::mono(9.0),
                    color::TEXT_DIM,
                );
            }

            let plot_painter = painter.with_clip_rect(plot);
            let samples = (plot.width() / 2.0).clamp(32.0, 400.0) as usize;
            let curve = sample_response(&bands, sample_rate, samples);
            let alpha = if enabled { 1.0 } else { 0.35 };
            let zero_y = to_pos(100.0, 0.0).y;
            let to_pt = |i: usize, db: f32| {
                let x = plot.left() + plot.width() * i as f32 / (samples - 1) as f32;
                let y = plot.center().y
                    - db.clamp(-GAIN_RANGE, GAIN_RANGE) / GAIN_RANGE * plot.height() * 0.5;
                pos2(x, y)
            };

            // Selected band response, faint, in its own hue.
            let sel = &bands[*selected];
            if sel.enabled {
                let one: [EqBandConfig; BAND_COUNT] = std::array::from_fn(|i| {
                    let mut b = bands[i];
                    b.enabled = i == *selected && b.enabled;
                    b
                });
                let band_curve = sample_response(&one, sample_rate, samples);
                let pts: Vec<Pos2> = band_curve
                    .iter()
                    .enumerate()
                    .map(|(i, &d)| to_pt(i, d))
                    .collect();
                plot_painter.add(Shape::line(
                    pts,
                    Stroke::new(1.0, color::BANDS[*selected].gamma_multiply(0.55 * alpha)),
                ));
            }

            // Fill between the curve and the 0 dB line.
            let mut mesh = Mesh::default();
            let fill_col = color::ACCENT.gamma_multiply(0.16 * alpha);
            for (i, &db) in curve.iter().enumerate() {
                let p = to_pt(i, db);
                mesh.colored_vertex(p, fill_col);
                mesh.colored_vertex(
                    pos2(p.x, zero_y),
                    Color32::TRANSPARENT.lerp_to_gamma(fill_col, 0.35),
                );
                if i > 0 {
                    let k = (i * 2) as u32;
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k + 1, k);
                }
            }
            plot_painter.add(Shape::mesh(mesh));
            let pts: Vec<Pos2> = curve
                .iter()
                .enumerate()
                .map(|(i, &d)| to_pt(i, d))
                .collect();
            plot_painter.add(Shape::line(
                pts,
                Stroke::new(2.0, color::ACCENT.gamma_multiply(alpha)),
            ));

            // Nodes.
            let hover_node = resp.hover_pos().and_then(nearest);
            for (i, b) in bands.iter().enumerate() {
                if !b.enabled {
                    continue;
                }
                let c = node_pos(b);
                let col = color::BANDS[i].gamma_multiply(alpha.max(0.5));
                let is_sel = i == *selected;
                let is_hot =
                    hover_node == Some(i) || ui.data(|d| d.get_temp::<usize>(drag_key)) == Some(i);
                if is_sel || is_hot {
                    plot_painter.circle_filled(c, 11.0, col.gamma_multiply(0.22));
                }
                plot_painter.circle_filled(c, if is_hot { 6.5 } else { 5.5 }, color::CANVAS);
                plot_painter.circle_stroke(
                    c,
                    if is_hot { 6.5 } else { 5.5 },
                    Stroke::new(2.0, col),
                );
                plot_painter.text(
                    c + vec2(0.0, -14.0),
                    Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    font::mono(9.0),
                    col,
                );
            }
        }

        // Band chips and the selected band's parameters ---------------------
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            for (i, b) in bands.iter().enumerate() {
                let label = format!("{}", i + 1);
                let r = toggle(ui, &label, b.enabled, color::BANDS[i], vec2(24.0, 20.0));
                if r.clicked() {
                    *selected = i;
                    if !b.enabled {
                        let mut cfg = *b;
                        cfg.enabled = true;
                        edit = Some(EqEdit {
                            band: i as u8,
                            config: cfg,
                        });
                    }
                }
                if i == *selected {
                    let rect = r.rect;
                    ui.painter().rect_stroke(
                        rect.expand(1.5),
                        radius::CONTROL,
                        Stroke::new(1.0, color::BANDS[i]),
                        StrokeKind::Outside,
                    );
                }
            }
            ui.add_space(8.0);
            let i = *selected;
            let b = bands[i];
            for (shape, label) in SHAPES {
                let w = if label.len() > 3 { 38.0 } else { 28.0 };
                if toggle(ui, label, b.shape == shape, color::ACCENT, vec2(w, 20.0)).clicked()
                    && b.shape != shape
                {
                    let mut cfg = b;
                    cfg.shape = shape;
                    cfg.enabled = true;
                    edit = Some(EqEdit {
                        band: i as u8,
                        config: cfg,
                    });
                }
            }
        });
        ui.horizontal(|ui| {
            let i = *selected;
            let b = bands[i];
            let mut cfg = b;
            let mut changed = false;
            let field = |ui: &mut Ui, name: &str, shown: String| -> Option<String> {
                ui.label(
                    egui::RichText::new(name)
                        .font(font::ui(10.5))
                        .color(color::TEXT_DIM),
                );
                readout_edit(ui, (id, i, name), &shown, 54.0).1
            };
            if let Some(t) = field(ui, "Freq", format!("{} Hz", fmt_freq(b.freq))) {
                if let Some(f) = parse_freq(&t) {
                    cfg.freq = f.clamp(FREQ_MIN, FREQ_MAX);
                    changed = true;
                }
            }
            if shape_has_gain(b.shape) {
                if let Some(t) = field(ui, "Gain", format!("{:+.1} dB", b.gain_db)) {
                    if let Some(g) = crate::readout::parse_db(&t) {
                        cfg.gain_db = g.clamp(-GAIN_RANGE, GAIN_RANGE);
                        changed = true;
                    }
                }
            }
            if let Some(t) = field(ui, "Q", format!("{:.2}", b.q)) {
                if let Ok(q) = t.trim().parse::<f32>() {
                    cfg.q = q.clamp(Q_MIN, Q_MAX);
                    changed = true;
                }
            }
            if changed {
                cfg.enabled = true;
                edit = Some(EqEdit {
                    band: i as u8,
                    config: cfg,
                });
            }
        });
        edit
    }
}

/// Convenience for callers that only need to know whether a response changed.
pub fn changed(r: &Response) -> bool {
    r.changed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> [EqBandConfig; BAND_COUNT] {
        std::array::from_fn(default_band)
    }

    #[test]
    fn log_axis_round_trips_and_hits_the_ends() {
        assert!(freq_to_t(20.0).abs() < 1e-6);
        assert!((freq_to_t(20_000.0) - 1.0).abs() < 1e-6);
        for f in [20.0, 100.0, 1_000.0, 7_500.0, 20_000.0] {
            assert!((t_to_freq(freq_to_t(f)) - f).abs() / f < 1e-3);
        }
        assert!((t_to_freq(0.5) - 632.46).abs() < 1.0);
    }

    #[test]
    fn disabled_bands_are_flat() {
        let curve = sample_response(&flat(), 48_000.0, 64);
        assert!(curve.iter().all(|d| d.abs() < 1e-6));
    }

    #[test]
    fn a_peak_band_reaches_its_gain_at_its_center() {
        let mut b = flat();
        b[3] = EqBandConfig::new(FilterShape::Peak, 1_000.0, 1.0, 6.0);
        let db = response_db(&b, 48_000.0, 1_000.0);
        assert!((db - 6.0).abs() < 0.05, "{db}");
        assert!(response_db(&b, 48_000.0, 40.0).abs() < 0.5);
    }

    #[test]
    fn bands_add_in_decibels() {
        let mut b = flat();
        b[1] = EqBandConfig::new(FilterShape::Peak, 1_000.0, 1.0, 4.0);
        b[2] = EqBandConfig::new(FilterShape::Peak, 1_000.0, 1.0, 3.0);
        let db = response_db(&b, 48_000.0, 1_000.0);
        assert!((db - 7.0).abs() < 0.1, "{db}");
    }

    #[test]
    fn high_pass_cuts_lows() {
        let mut b = flat();
        b[0] = EqBandConfig::new(FilterShape::HighPass, 100.0, 0.707, 0.0);
        assert!(response_db(&b, 48_000.0, 25.0) < -20.0);
        assert!(response_db(&b, 48_000.0, 2_000.0).abs() < 0.5);
    }

    #[test]
    fn sampling_covers_the_whole_axis() {
        let mut b = flat();
        b[5] = EqBandConfig::new(FilterShape::HighShelf, 8_000.0, 0.707, 9.0);
        let c = sample_response(&b, 48_000.0, 100);
        assert_eq!(c.len(), 100);
        assert!(c[0].abs() < 0.5);
        assert!(c[99] > 7.0);
    }

    #[test]
    fn parses_frequencies() {
        assert_eq!(parse_freq("440"), Some(440.0));
        assert_eq!(parse_freq("2.5k"), Some(2500.0));
        assert_eq!(parse_freq("12 kHz"), Some(12_000.0));
        assert_eq!(parse_freq("x"), None);
    }

    #[test]
    fn short_band_lists_are_padded_with_disabled_defaults() {
        let p = padded(&[EqBandConfig::new(FilterShape::Peak, 500.0, 1.0, 2.0)]);
        assert!(p[0].enabled && !p[1].enabled);
        assert_eq!(p[0].freq, 500.0);
        assert_eq!(p[7].freq, 14_000.0);
    }
}
