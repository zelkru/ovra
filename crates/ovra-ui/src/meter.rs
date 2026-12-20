//! Level meter: ballistics (pure, testable) and the painted widget.

use egui::{epaint::Mesh, pos2, vec2, Color32, Rect, Response, Sense, Stroke, Ui, Vec2};
use ovra_dsp::meter::MeterReading;

use crate::scale::METER;
use crate::tokens::color;

/// Level treated as silence, in dBFS.
pub const FLOOR_DB: f32 = -90.0;
/// Peak-hold time before the tick starts to fall.
pub const PEAK_HOLD_S: f32 = 1.5;
/// Peak-hold fall rate after the hold time, in dB per second.
pub const PEAK_RELEASE_DB_S: f32 = 20.0;
/// Fall rate of the peak bar, in dB per second.
pub const BAR_RELEASE_DB_S: f32 = 48.0;
/// Fall rate of the RMS body, in dB per second.
pub const RMS_RELEASE_DB_S: f32 = 30.0;

/// Linear amplitude to dBFS, floored at [`FLOOR_DB`].
pub fn lin_to_db(x: f32) -> f32 {
    if x <= 3.2e-5 {
        FLOOR_DB
    } else {
        (20.0 * x.log10()).max(FLOOR_DB)
    }
}

/// Meter color for a level: green below -18 dBFS, yellow to -6, red above,
/// blended across short transitions.
pub fn color_at_db(db: f32) -> Color32 {
    const STOPS: [(f32, Color32); 6] = [
        (-60.0, color::SIGNAL_LOW),
        (-22.0, color::SIGNAL_LOW),
        (-15.0, color::SIGNAL_MID),
        (-9.0, color::SIGNAL_MID),
        (-4.0, color::SIGNAL_HIGH),
        (0.0, color::SIGNAL_HIGH),
    ];
    if db <= STOPS[0].0 {
        return STOPS[0].1;
    }
    for w in STOPS.windows(2) {
        let ((d0, c0), (d1, c1)) = (w[0], w[1]);
        if db <= d1 {
            let t = (db - d0) / (d1 - d0);
            return c0.lerp_to_gamma(c1, t);
        }
    }
    STOPS[STOPS.len() - 1].1
}

/// Ballistics of one channel.
#[derive(Debug, Clone, Copy)]
pub struct ChannelBallistics {
    /// Peak bar level in dBFS (instant attack, smooth release).
    pub peak_db: f32,
    /// RMS body level in dBFS.
    pub rms_db: f32,
    /// Peak-hold tick level in dBFS.
    pub hold_db: f32,
    hold_age: f32,
    /// True once the channel hit 0 dBFS; cleared by the user.
    pub clipped: bool,
}

impl Default for ChannelBallistics {
    fn default() -> Self {
        Self {
            peak_db: FLOOR_DB,
            rms_db: FLOOR_DB,
            hold_db: FLOOR_DB,
            hold_age: 0.0,
            clipped: false,
        }
    }
}

impl ChannelBallistics {
    /// Advances by `dt` seconds with the newest linear peak and RMS values.
    pub fn update(&mut self, peak: f32, rms: f32, dt: f32) {
        let p = lin_to_db(peak);
        self.peak_db = if p >= self.peak_db {
            p
        } else {
            p.max(self.peak_db - BAR_RELEASE_DB_S * dt)
        };

        let r = lin_to_db(rms);
        self.rms_db = if r >= self.rms_db {
            r
        } else {
            r.max(self.rms_db - RMS_RELEASE_DB_S * dt)
        };

        if p >= self.hold_db {
            self.hold_db = p;
            self.hold_age = 0.0;
        } else {
            self.hold_age += dt;
            if self.hold_age > PEAK_HOLD_S {
                self.hold_db = self.peak_db.max(self.hold_db - PEAK_RELEASE_DB_S * dt);
            }
        }

        if peak >= 0.9999 {
            self.clipped = true;
        }
    }

    /// True while anything is still visibly moving or lit.
    pub fn is_active(&self) -> bool {
        self.peak_db > FLOOR_DB || self.hold_db > FLOOR_DB || self.rms_db > FLOOR_DB
    }
}

/// Ballistics of a stereo meter, fed from `SharedMeter::read` each frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct MeterBallistics {
    pub ch: [ChannelBallistics; 2],
}

impl MeterBallistics {
    pub fn update(&mut self, reading: MeterReading, dt: f32) {
        for (c, ch) in self.ch.iter_mut().enumerate() {
            ch.update(reading.peak[c], reading.rms[c], dt);
        }
    }

    /// Feeds silence, for when no engine is running.
    pub fn update_silent(&mut self, dt: f32) {
        self.update(MeterReading::default(), dt);
    }

    pub fn reset_clip(&mut self) {
        for ch in &mut self.ch {
            ch.clipped = false;
        }
    }

    pub fn is_active(&self) -> bool {
        self.ch.iter().any(ChannelBallistics::is_active) || self.clipped()
    }

    pub fn clipped(&self) -> bool {
        self.ch.iter().any(|c| c.clipped)
    }

    /// Louder of the two channels' peak bar, for single-value displays.
    pub fn peak_db(&self) -> f32 {
        self.ch[0].peak_db.max(self.ch[1].peak_db)
    }

    /// Louder of the two channels' RMS level.
    pub fn rms_db(&self) -> f32 {
        self.ch[0].rms_db.max(self.ch[1].rms_db)
    }
}

/// Dual-channel level meter.
#[derive(Debug)]
pub struct Meter<'a> {
    state: &'a mut MeterBallistics,
    size: Vec2,
    bar_w: f32,
}

const BAR_W: f32 = 6.0;
const BAR_GAP: f32 = 2.0;
const CLIP_H: f32 = 5.0;

impl<'a> Meter<'a> {
    /// Width of a meter drawn by this widget.
    pub const WIDTH: f32 = BAR_W * 2.0 + BAR_GAP;

    pub fn new(state: &'a mut MeterBallistics, height: f32) -> Self {
        Self {
            state,
            size: vec2(Self::WIDTH, height),
            bar_w: BAR_W,
        }
    }

    /// Widens the bars (the simple view uses large meters).
    pub fn bar_width(mut self, w: f32) -> Self {
        self.bar_w = w;
        self.size.x = w * 2.0 + BAR_GAP;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let bar_w = self.bar_w;
        let (rect, mut resp) = ui.allocate_exact_size(self.size, Sense::click());
        if resp.clicked() {
            self.state.reset_clip();
        }
        resp = resp.on_hover_text("Click to clear clip indicator");
        resp.widget_info(|| {
            egui::WidgetInfo::slider(true, f64::from(self.state.peak_db()), "Level meter (dBFS)")
        });
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let painter = ui.painter();
        let top = rect.top() + CLIP_H + 2.0;
        let bar_h = rect.bottom() - top;
        for c in 0..2 {
            let x0 = rect.left() + c as f32 * (bar_w + BAR_GAP);
            let ch = &self.state.ch[c];
            let track = Rect::from_min_max(pos2(x0, top), pos2(x0 + bar_w, rect.bottom()));
            painter.rect_filled(track, 2.0, color::LINE);

            // Peak bar: dim gradient up to the peak level.
            let peak_y = level_y(track, ch.peak_db, bar_h);
            fill_gradient(painter, track, peak_y, 0.38);
            // RMS body: solid gradient, shorter than the peak bar.
            let rms_y = level_y(track, ch.rms_db, bar_h);
            fill_gradient(painter, track, rms_y, 1.0);
            // Peak line.
            if ch.peak_db > FLOOR_DB {
                let col = color_at_db(ch.peak_db);
                painter.line_segment(
                    [pos2(x0, peak_y), pos2(x0 + bar_w, peak_y)],
                    Stroke::new(1.5, col),
                );
            }
            // Peak-hold tick.
            if ch.hold_db > FLOOR_DB {
                let y = level_y(track, ch.hold_db, bar_h);
                painter.line_segment(
                    [pos2(x0 - 0.5, y), pos2(x0 + bar_w + 0.5, y)],
                    Stroke::new(1.5, color::TEXT),
                );
            }
            // Clip latch.
            let clip = Rect::from_min_size(pos2(x0, rect.top()), vec2(bar_w, CLIP_H));
            painter.rect_filled(
                clip,
                2.0,
                if ch.clipped {
                    color::SIGNAL_HIGH
                } else {
                    color::LINE
                },
            );
        }
        resp
    }
}

fn level_y(track: Rect, db: f32, bar_h: f32) -> f32 {
    track.bottom() - METER.pos(db) * bar_h
}

/// Fills `track` from the bottom up to `top_y` with the signal gradient.
fn fill_gradient(painter: &egui::Painter, track: Rect, top_y: f32, opacity: f32) {
    if top_y >= track.bottom() - 0.5 {
        return;
    }
    let mut mesh = Mesh::default();
    let mut prev: Option<(f32, Color32)> = None;
    // Sample the gradient at fixed dB steps so color follows the taper.
    let mut db = METER.min_db();
    let step = 3.0;
    let bar_h = track.height();
    loop {
        let y = (track.bottom() - METER.pos(db) * bar_h).max(top_y);
        let col = color_at_db(db).gamma_multiply(opacity);
        if let Some((py, pc)) = prev {
            if py > y {
                let i = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(track.left(), py), pc);
                mesh.colored_vertex(pos2(track.right(), py), pc);
                mesh.colored_vertex(pos2(track.right(), y), col);
                mesh.colored_vertex(pos2(track.left(), y), col);
                mesh.add_triangle(i, i + 1, i + 2);
                mesh.add_triangle(i, i + 2, i + 3);
            }
        }
        prev = Some((y, col));
        if y <= top_y || db >= 0.0 {
            break;
        }
        db = (db + step).min(0.0);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Position helper for tests and other widgets: y of a dB level in a rect.
pub fn meter_pos(db: f32) -> f32 {
    METER.pos(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(b: &mut ChannelBallistics, peak: f32, secs: f32) {
        let dt = 1.0 / 100.0;
        let mut t = 0.0;
        while t < secs {
            b.update(peak, peak * 0.5, dt);
            t += dt;
        }
    }

    #[test]
    fn peak_attacks_instantly_and_holds_for_one_and_a_half_seconds() {
        let mut b = ChannelBallistics::default();
        b.update(0.5, 0.25, 0.01);
        assert!((b.hold_db - lin_to_db(0.5)).abs() < 1e-3);
        let held = b.hold_db;
        step(&mut b, 0.0, 1.4);
        assert_eq!(b.hold_db, held, "still held before 1.5 s");
        step(&mut b, 0.0, 0.3);
        assert!(b.hold_db < held, "released after the hold time");
    }

    #[test]
    fn hold_releases_at_twenty_db_per_second() {
        let mut b = ChannelBallistics::default();
        b.update(1.0, 0.5, 0.01);
        let start = b.hold_db;
        step(&mut b, 0.0, PEAK_HOLD_S + 0.01);
        let after_hold = b.hold_db;
        step(&mut b, 0.0, 1.0);
        let drop = after_hold - b.hold_db;
        assert!((drop - 20.0).abs() < 1.0, "dropped {drop} dB in 1 s");
        assert!(start >= b.hold_db);
    }

    #[test]
    fn bar_falls_slower_than_it_rises() {
        let mut b = ChannelBallistics::default();
        b.update(1.0, 1.0, 0.01);
        b.update(0.0, 0.0, 0.1);
        assert!(b.peak_db > FLOOR_DB, "no instant drop");
        assert!((b.peak_db - (0.0 - BAR_RELEASE_DB_S * 0.1)).abs() < 1e-3);
    }

    #[test]
    fn clip_latches_until_cleared() {
        let mut m = MeterBallistics::default();
        m.update(
            MeterReading {
                peak: [1.0, 0.1],
                rms: [0.5, 0.05],
            },
            0.01,
        );
        assert!(m.ch[0].clipped && !m.ch[1].clipped);
        m.update_silent(1.0);
        assert!(m.clipped());
        m.reset_clip();
        assert!(!m.clipped());
    }

    #[test]
    fn goes_inactive_after_silence() {
        let mut m = MeterBallistics::default();
        m.update(
            MeterReading {
                peak: [0.8, 0.8],
                rms: [0.4, 0.4],
            },
            0.01,
        );
        assert!(m.is_active());
        for _ in 0..800 {
            m.update_silent(0.01);
        }
        assert!(!m.is_active());
    }

    #[test]
    fn colors_follow_the_documented_thresholds() {
        assert_eq!(color_at_db(-40.0), color::SIGNAL_LOW);
        assert_eq!(color_at_db(-12.0), color::SIGNAL_MID);
        assert_eq!(color_at_db(-1.0), color::SIGNAL_HIGH);
    }

    #[test]
    fn linear_to_db_floors_silence() {
        assert_eq!(lin_to_db(0.0), FLOOR_DB);
        assert!((lin_to_db(1.0)).abs() < 1e-6);
        assert!((lin_to_db(0.5) + 6.0206).abs() < 1e-3);
    }
}
