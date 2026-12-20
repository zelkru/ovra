//! Scene-wide recall: turns a [`Scene`] into the burst of [`Command`]s that
//! brings a running console to that state.
//!
//! Indices follow scene order. The burst always fits in
//! [`crate::COMMAND_QUEUE_CAPACITY`] for scenes within the format limits.

use ovra_scene::Scene;

use crate::{BusIndex, Command, StripIndex};

fn strip_index(i: usize) -> StripIndex {
    StripIndex(u16::try_from(i).unwrap_or(u16::MAX))
}

fn bus_index(i: usize) -> BusIndex {
    BusIndex(u16::try_from(i).unwrap_or(u16::MAX))
}

fn mix_commands(scene: &Scene, out: &mut Vec<Command>) {
    for (i, s) in scene.strips.iter().enumerate() {
        let strip = strip_index(i);
        out.push(Command::SetStripGain {
            strip,
            db: s.gain_db,
        });
        out.push(Command::SetStripPan { strip, pan: s.pan });
        out.push(Command::SetStripMute {
            strip,
            mute: s.mute,
        });
        out.push(Command::SetStripSolo {
            strip,
            solo: s.solo,
        });
        out.push(Command::SetStripMono {
            strip,
            mono: s.mono,
        });
        for (b, bus) in scene.buses.iter().enumerate() {
            out.push(Command::SetRoute {
                strip,
                bus: bus_index(b),
                enabled: s.routes.contains(&bus.id),
            });
        }
    }
    for (i, b) in scene.buses.iter().enumerate() {
        let bus = bus_index(i);
        out.push(Command::SetBusGain { bus, db: b.gain_db });
        out.push(Command::SetBusMute { bus, mute: b.mute });
        out.push(Command::SetBusMono { bus, mono: b.mono });
    }
}

/// Every parameter command needed to recall `scene` from scratch: mix, routing
/// matrix, dynamics, and EQ. Privacy buses are always muted, whatever the
/// saved mute state, because opening one is an explicit user action.
pub fn commands_for_scene(scene: &Scene) -> Vec<Command> {
    let mut out = Vec::new();
    mix_commands(scene, &mut out);
    for (i, s) in scene.strips.iter().enumerate() {
        let strip = strip_index(i);
        out.push(Command::SetStripGate {
            strip,
            gate: s.gate,
        });
        out.push(Command::SetStripCompressor {
            strip,
            compressor: s.compressor,
        });
        out.push(Command::SetStripEqEnabled {
            strip,
            enabled: s.eq.enabled,
        });
        for (b, config) in s.eq.bands.iter().enumerate() {
            if let Ok(band) = u8::try_from(b) {
                out.push(Command::SetStripEqBand {
                    strip,
                    band,
                    config: *config,
                });
            }
        }
    }
    for (i, b) in scene.buses.iter().enumerate() {
        let bus = bus_index(i);
        out.push(Command::SetBusEqEnabled {
            bus,
            enabled: b.eq.enabled,
        });
        for (n, config) in b.eq.bands.iter().enumerate() {
            if let Ok(band) = u8::try_from(n) {
                out.push(Command::SetBusEqBand {
                    bus,
                    band,
                    config: *config,
                });
            }
        }
    }
    for cmd in &mut out {
        if let Command::SetBusMute { bus, mute } = cmd {
            if scene.buses[usize::from(bus.0)].privacy {
                *mute = true;
            }
        }
    }
    out
}

/// Only the mix parameters (gain, pan, mute, solo, mono, routing, bus gain,
/// mute, mono) of a scene on which a snapshot was just applied. Processing is
/// untouched. Mute states come from the scene as it is, so a privacy bus keeps
/// the state [`Scene::apply_snapshot`] left it in.
pub fn commands_for_snapshot(scene_after_apply: &Scene) -> Vec<Command> {
    let mut out = Vec::new();
    mix_commands(scene_after_apply, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovra_scene::{EqBandConfig, FilterShape};

    fn count(cmds: &[Command], f: impl Fn(&Command) -> bool) -> usize {
        cmds.iter().filter(|c| f(c)).count()
    }

    #[test]
    fn default_console_recall_has_every_parameter() {
        let scene = Scene::default_console();
        let cmds = commands_for_scene(&scene);
        // 5 strips x (5 mix + 5 routes + gate + comp + eq enable) + 5 buses x 4.
        assert_eq!(cmds.len(), 5 * 13 + 5 * 4);
        assert_eq!(count(&cmds, |c| matches!(c, Command::SetRoute { .. })), 25);
        assert_eq!(
            count(&cmds, |c| matches!(c, Command::SetStripGate { .. })),
            5
        );
        assert_eq!(
            count(&cmds, |c| matches!(c, Command::SetBusEqEnabled { .. })),
            5
        );
        assert!(cmds.len() < crate::COMMAND_QUEUE_CAPACITY);
    }

    #[test]
    fn routes_follow_scene_order() {
        let scene = Scene::default_console();
        let cmds = commands_for_scene(&scene);
        let b1 = BusIndex(u16::try_from(scene.bus_index("B1").unwrap()).unwrap());
        assert!(cmds.contains(&Command::SetRoute {
            strip: StripIndex(0),
            bus: b1,
            enabled: true
        }));
        assert!(cmds.contains(&Command::SetRoute {
            strip: StripIndex(0),
            bus: BusIndex(0),
            enabled: false
        }));
        assert!(cmds.contains(&Command::SetRoute {
            strip: StripIndex(3),
            bus: BusIndex(0),
            enabled: true
        }));
    }

    #[test]
    fn eq_bands_are_emitted() {
        let mut scene = Scene::default_console();
        let band = EqBandConfig::new(FilterShape::HighPass, 80.0, 0.707, 0.0);
        scene.strips[1].eq.enabled = true;
        scene.strips[1].eq.bands = vec![band, band];
        scene.buses[0].eq.bands = vec![band];
        let cmds = commands_for_scene(&scene);
        assert_eq!(
            count(&cmds, |c| matches!(c, Command::SetStripEqBand { .. })),
            2
        );
        assert!(cmds.contains(&Command::SetBusEqBand {
            bus: BusIndex(0),
            band: 0,
            config: band
        }));
        assert!(cmds.contains(&Command::SetStripEqEnabled {
            strip: StripIndex(1),
            enabled: true
        }));
    }

    #[test]
    fn privacy_bus_is_always_muted_on_scene_recall() {
        let mut scene = Scene::default_console();
        let b2 = scene.bus_index("B2").unwrap();
        scene.buses[b2].mute = false;
        let cmds = commands_for_scene(&scene);
        let idx = BusIndex(u16::try_from(b2).unwrap());
        assert!(cmds.contains(&Command::SetBusMute {
            bus: idx,
            mute: true
        }));
        assert!(!cmds.contains(&Command::SetBusMute {
            bus: idx,
            mute: false
        }));
        // Other buses keep their saved state.
        assert!(cmds.contains(&Command::SetBusMute {
            bus: BusIndex(0),
            mute: false
        }));
    }

    #[test]
    fn snapshot_recall_is_mix_only() {
        let scene = Scene::default_console();
        let cmds = commands_for_snapshot(&scene);
        assert_eq!(cmds.len(), 5 * 10 + 5 * 3);
        assert!(cmds.iter().all(|c| !matches!(
            c,
            Command::SetStripGate { .. }
                | Command::SetStripCompressor { .. }
                | Command::SetStripEqEnabled { .. }
                | Command::SetStripEqBand { .. }
                | Command::SetBusEqEnabled { .. }
                | Command::SetBusEqBand { .. }
        )));
    }

    #[test]
    fn snapshot_round_trip_through_toml_recalls_the_same_mix() {
        let mut scene = Scene::default_console();
        scene.strips[0].gain_db = -6.0;
        scene.strips[0].mute = true;
        scene.strips[0].routes = vec!["A1".into(), "B1".into()];
        scene.buses[0].gain_db = -3.0;
        let snap = scene.capture_snapshot("Live");
        scene.snapshots.push(snap);

        let mut loaded = Scene::from_toml(&scene.to_toml().unwrap()).unwrap();
        // Drift away, then recall by name.
        loaded.strips[0].gain_db = 0.0;
        loaded.strips[0].mute = false;
        loaded.strips[0].routes.clear();
        loaded.buses[0].gain_db = 0.0;
        let snap = loaded.snapshots[0].clone();
        loaded.apply_snapshot(&snap);

        assert_eq!(
            commands_for_snapshot(&loaded),
            commands_for_snapshot(&scene)
        );
        assert!(
            commands_for_snapshot(&loaded).contains(&Command::SetStripGain {
                strip: StripIndex(0),
                db: -6.0
            })
        );
    }

    #[test]
    fn snapshot_recall_cannot_open_a_privacy_bus() {
        let mut scene = Scene::default_console();
        let b2 = scene.bus_index("B2").unwrap();
        scene.buses[b2].mute = true;
        let mut snap = scene.capture_snapshot("Open");
        snap.buses[b2].mute = false;
        scene.apply_snapshot(&snap);
        let idx = BusIndex(u16::try_from(b2).unwrap());
        assert!(
            commands_for_snapshot(&scene).contains(&Command::SetBusMute {
                bus: idx,
                mute: true
            })
        );
    }
}
