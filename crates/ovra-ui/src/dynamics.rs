//! Compressor transfer curve and gate threshold display.

use egui::{pos2, vec2, Align2, Rect, Sense, Shape, Stroke, Ui};
use ovra_dsp::dynamics::CompressorParams;
use ovra_scene::{CompressorConfig, GateConfig};

use crate::tokens::{color, font, radius};

const DB_LO: f32 = -60.0;
const DB_HI: f32 = 0.0;
const GATE_LO: f32 = -80.0;

/// Converts a config to DSP parameters.
pub fn params(c: &CompressorConfig) -> CompressorParams {
    CompressorParams {
        threshold_db: c.threshold_db,
        ratio: c.ratio,
        knee_db: c.knee_db,
        attack_ms: c.attack_ms,
        release_ms: c.release_ms,
        makeup_db: c.makeup_db,
    }
}

/// Output level (before makeup) at 0 dB input for a given threshold and
/// ratio, hard-knee approximation used for the ratio handle.
pub fn output_at_zero(threshold_db: f32, ratio: f32) -> f32 {
    threshold_db + (0.0 - threshold_db) / ratio.max(1.0)
}

/// Ratio that places the curve's output at `out_db` for 0 dB input.
pub fn ratio_from_output(threshold_db: f32, out_db: f32) -> f32 {
    let over_in = 0.0 - threshold_db;
    let over_out = out_db - threshold_db;
    if over_in <= 0.05 || over_out <= over_in / 20.0 {
        20.0
    } else {
        (over_in / over_out).clamp(1.0, 20.0)
    }
}

/// Draws the compressor transfer curve with draggable threshold and ratio
/// handles. `level_db` is an optional live input level marker. Returns the
/// edited config when a handle moved.
pub fn compressor_curve(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    cfg: &CompressorConfig,
    level_db: Option<f32>,
    size: f32,
) -> Option<CompressorConfig> {
    let id = ui.make_persistent_id(id);
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let plot = rect.shrink2(vec2(9.0, 9.0));
    let to_pos = |inp: f32, out: f32| {
        pos2(
            plot.left() + (inp - DB_LO) / (DB_HI - DB_LO) * plot.width(),
            plot.bottom() - (out - DB_LO) / (DB_HI - DB_LO) * plot.height(),
        )
    };
    let p = params(cfg);
    let mut out_cfg: Option<CompressorConfig> = None;

    // Handles first, so the response drives this frame's edit.
    let thr_pos = to_pos(cfg.threshold_db, cfg.threshold_db + cfg.makeup_db);
    let ratio_pos = to_pos(
        0.0,
        (p.transfer_db(0.0) + cfg.makeup_db).clamp(DB_LO, DB_HI),
    );
    let hit = |c: egui::Pos2| Rect::from_center_size(c, vec2(18.0, 18.0));
    let r_thr = ui.interact(hit(thr_pos), id.with("thr"), Sense::click_and_drag());
    let r_ratio = ui.interact(hit(ratio_pos), id.with("ratio"), Sense::click_and_drag());
    if r_thr.dragged() {
        if let Some(pt) = r_thr.interact_pointer_pos() {
            let x = ((pt.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
            let mut c = *cfg;
            c.threshold_db = (DB_LO + x * (DB_HI - DB_LO)).clamp(-60.0, -1.0).round();
            out_cfg = Some(c);
        }
    }
    if r_ratio.dragged() {
        if let Some(pt) = r_ratio.interact_pointer_pos() {
            let y = ((plot.bottom() - pt.y) / plot.height()).clamp(0.0, 1.0);
            let out = DB_LO + y * (DB_HI - DB_LO) - cfg.makeup_db;
            let mut c = out_cfg.unwrap_or(*cfg);
            c.ratio = (ratio_from_output(cfg.threshold_db, out) * 10.0).round() / 10.0;
            out_cfg = Some(c);
        }
    }
    for r in [&r_thr, &r_ratio] {
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
    }
    r_thr.widget_info(|| {
        egui::WidgetInfo::slider(true, f64::from(cfg.threshold_db), "Compressor threshold")
    });
    r_ratio
        .widget_info(|| egui::WidgetInfo::slider(true, f64::from(cfg.ratio), "Compressor ratio"));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(plot);
        painter.rect_filled(plot, radius::CONTROL, color::SURFACE);
        let grid = Stroke::new(1.0, color::LINE.gamma_multiply(0.8));
        for g in [-48.0, -36.0, -24.0, -12.0] {
            painter.line_segment([to_pos(g, DB_LO), to_pos(g, DB_HI)], grid);
            painter.line_segment([to_pos(DB_LO, g), to_pos(DB_HI, g)], grid);
        }
        // Unity diagonal.
        painter.line_segment(
            [to_pos(DB_LO, DB_LO), to_pos(DB_HI, DB_HI)],
            Stroke::new(1.0, color::TEXT_DIM.gamma_multiply(0.35)),
        );
        let alpha = if cfg.enabled { 1.0 } else { 0.35 };
        let pts: Vec<_> = (0..=96)
            .map(|i| {
                let x = DB_LO + (DB_HI - DB_LO) * i as f32 / 96.0;
                to_pos(x, p.transfer_db(x) + cfg.makeup_db)
            })
            .collect();
        painter.add(Shape::line(
            pts,
            Stroke::new(2.0, color::ACCENT.gamma_multiply(alpha)),
        ));
        // Threshold guide.
        painter.line_segment(
            [
                to_pos(cfg.threshold_db, DB_LO),
                to_pos(cfg.threshold_db, cfg.threshold_db + cfg.makeup_db),
            ],
            Stroke::new(1.0, color::SIGNAL_MID.gamma_multiply(0.45 * alpha)),
        );
        if let Some(l) = level_db {
            let l = l.clamp(DB_LO, DB_HI);
            let c = to_pos(l, p.transfer_db(l) + cfg.makeup_db);
            painter.circle_filled(c, 3.5, color::SIGNAL_LOW);
        }
        let painter = ui.painter().with_clip_rect(rect);
        for (c, hot, col) in [
            (
                thr_pos,
                r_thr.hovered() || r_thr.dragged(),
                color::SIGNAL_MID,
            ),
            (
                ratio_pos,
                r_ratio.hovered() || r_ratio.dragged(),
                color::ACCENT,
            ),
        ] {
            painter.circle_filled(c, if hot { 7.0 } else { 5.5 }, color::CANVAS);
            painter.circle_stroke(c, if hot { 7.0 } else { 5.5 }, Stroke::new(2.0, col));
        }
        let label = format!("{:.1}:1", cfg.ratio);
        painter.text(
            pos2(plot.left() + 6.0, plot.top() + 6.0),
            Align2::LEFT_TOP,
            label,
            font::mono(10.5),
            color::TEXT_DIM,
        );
        painter.text(
            pos2(plot.right() - 4.0, plot.bottom() - 4.0),
            Align2::RIGHT_BOTTOM,
            "in dB",
            font::ui(9.0),
            color::TEXT_DIM,
        );
    }
    out_cfg
}

/// Horizontal gate display: live level, draggable threshold, and the range.
/// Returns the edited config when the threshold moved.
pub fn gate_view(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    cfg: &GateConfig,
    level_db: Option<f32>,
    width: f32,
) -> Option<GateConfig> {
    let id = ui.make_persistent_id(id);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click_and_drag());
    let track = Rect::from_min_max(
        pos2(rect.left(), rect.top() + 12.0),
        pos2(rect.right(), rect.bottom() - 4.0),
    );
    let x_of = |db: f32| track.left() + (db - GATE_LO) / (0.0 - GATE_LO) * track.width();
    let mut out = None;
    if resp.dragged() || resp.drag_started() || resp.clicked() {
        if let Some(pt) = resp.interact_pointer_pos() {
            let t = ((pt.x - track.left()) / track.width()).clamp(0.0, 1.0);
            let mut c = *cfg;
            c.threshold_db = (GATE_LO + t * -GATE_LO).clamp(-79.0, -1.0).round();
            if c != *cfg {
                out = Some(c);
            }
        }
    }
    resp.widget_info(|| {
        egui::WidgetInfo::slider(true, f64::from(cfg.threshold_db), "Gate threshold")
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let alpha = if cfg.enabled { 1.0 } else { 0.4 };
        painter.rect_filled(track, 3.0, color::SURFACE);
        // Region below the threshold is where the gate closes.
        let thr_x = x_of(cfg.threshold_db);
        painter.rect_filled(
            Rect::from_min_max(track.left_top(), pos2(thr_x, track.bottom())),
            3.0,
            color::LINE.gamma_multiply(0.7),
        );
        if let Some(l) = level_db {
            let x = x_of(l.clamp(GATE_LO, 0.0));
            let open = l >= cfg.threshold_db;
            painter.rect_filled(
                Rect::from_min_max(track.left_top(), pos2(x, track.bottom()))
                    .shrink2(vec2(0.0, 3.0)),
                2.0,
                if open {
                    color::SIGNAL_LOW
                } else {
                    color::TEXT_DIM
                }
                .gamma_multiply(0.75 * alpha),
            );
        }
        painter.line_segment(
            [pos2(thr_x, track.top() - 3.0), pos2(thr_x, track.bottom())],
            Stroke::new(2.0, color::SIGNAL_MID.gamma_multiply(alpha)),
        );
        painter.text(
            pos2(thr_x, rect.top() + 4.0),
            Align2::CENTER_CENTER,
            format!("{:.0} dB", cfg.threshold_db),
            font::mono(10.0),
            color::TEXT,
        );
        for db in [-60.0, -40.0, -20.0, 0.0] {
            painter.text(
                pos2(
                    x_of(db).clamp(track.left() + 8.0, track.right() - 8.0),
                    track.bottom() - 2.0,
                ),
                Align2::CENTER_BOTTOM,
                format!("{db:.0}"),
                font::mono(8.5),
                color::TEXT_DIM.gamma_multiply(0.8),
            );
        }
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
    let _ = id;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_handle_inverts_the_output_mapping() {
        for r in [1.5, 2.0, 4.0, 8.0, 12.0] {
            let out = output_at_zero(-24.0, r);
            let back = ratio_from_output(-24.0, out);
            assert!((back - r).abs() < 0.01, "{r} -> {back}");
        }
    }

    #[test]
    fn ratio_is_clamped() {
        assert_eq!(ratio_from_output(-20.0, -20.0), 20.0);
        assert_eq!(ratio_from_output(-20.0, 0.0), 1.0);
        assert_eq!(ratio_from_output(0.0, -5.0), 20.0);
    }

    #[test]
    fn transfer_curve_is_identity_below_threshold() {
        let c = CompressorConfig {
            threshold_db: -20.0,
            knee_db: 0.0,
            ratio: 4.0,
            ..CompressorConfig::default()
        };
        let p = params(&c);
        assert_eq!(p.transfer_db(-40.0), -40.0);
        assert!((p.transfer_db(0.0) - (-20.0 + 20.0 / 4.0)).abs() < 1e-4);
    }
}
