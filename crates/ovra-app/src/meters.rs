//! Per-strip and per-bus meter ballistics fed from the engine each frame.

use ovra_engine::Session;
use ovra_ui::MeterBallistics;

#[derive(Debug, Default)]
pub struct Meters {
    pub strips: Vec<MeterBallistics>,
    pub buses: Vec<MeterBallistics>,
}

impl Meters {
    /// Reads every shared meter once and advances the ballistics.
    /// Returns true while anything is still moving or lit.
    pub fn update(&mut self, session: &Session, dt: f32) -> bool {
        let scene = session.scene();
        self.strips
            .resize(scene.strips.len(), MeterBallistics::default());
        self.buses
            .resize(scene.buses.len(), MeterBallistics::default());
        let bank = session.engine().map(|e| e.meters());
        let mut active = false;
        for (i, m) in self.strips.iter_mut().enumerate() {
            match bank.and_then(|b| b.strips.get(i)) {
                Some(shared) => m.update(shared.read(), dt),
                None => m.update_silent(dt),
            }
            active |= m.is_active();
        }
        for (i, m) in self.buses.iter_mut().enumerate() {
            match bank.and_then(|b| b.buses.get(i)) {
                Some(shared) => m.update(shared.read(), dt),
                None => m.update_silent(dt),
            }
            active |= m.is_active();
        }
        active
    }
}
