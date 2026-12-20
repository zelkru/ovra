//! The Ovra design system.
//!
//! This crate owns every color, metric, typeface, and custom widget of the
//! Ovra interface. The application crate composes these pieces into the
//! console; it never hard-codes a color or a size.
//!
//! * [`tokens`]: color, spacing, radius, and metric tokens.
//! * [`theme`]: installs fonts, visuals, and the user zoom into an egui context.
//! * [`layout`]: responsive breakpoints.
//! * [`scale`]: dB to position tapers shared by the meter and the fader.
//! * [`meter`], [`fader`], [`knob`], [`toggle`], [`privacy`], [`eq`],
//!   [`dynamics`], [`readout`]: widgets.

pub mod dynamics;
pub mod eq;
pub mod fader;
pub mod knob;
pub mod layout;
pub mod meter;
pub mod privacy;
pub mod readout;
pub mod scale;
pub mod theme;
pub mod toggle;
pub mod tokens;

pub use dynamics::{compressor_curve, gate_view};
pub use eq::{EqEditor, BAND_COUNT};
pub use fader::Fader;
pub use knob::{param_knob, Knob, KnobScale};
pub use layout::Breakpoint;
pub use meter::{Meter, MeterBallistics};
pub use privacy::{hold_to_open, lock_icon, privacy_badge};
pub use readout::{fmt_db, parse_db, readout_edit};
pub use toggle::{chip, toggle};
