//! Design tokens: the single source of truth for color, spacing, radius, and
//! fixed metrics. Values follow `docs/architecture/user-interface.md`.

use egui::Color32;

/// Colors.
pub mod color {
    use super::Color32;

    /// Window background.
    pub const CANVAS: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x10);
    /// Strip and bus panels.
    pub const SURFACE: Color32 = Color32::from_rgb(0x12, 0x15, 0x1A);
    /// Controls and popovers.
    pub const RAISED: Color32 = Color32::from_rgb(0x1A, 0x1E, 0x25);
    /// A step above raised, for hover states.
    pub const RAISED_HOVER: Color32 = Color32::from_rgb(0x23, 0x28, 0x31);
    /// Dividers and fader tracks.
    pub const LINE: Color32 = Color32::from_rgb(0x23, 0x28, 0x33);
    /// Labels and values.
    pub const TEXT: Color32 = Color32::from_rgb(0xE8, 0xEC, 0xF2);
    /// Units and captions.
    pub const TEXT_DIM: Color32 = Color32::from_rgb(0x8A, 0x93, 0xA3);
    /// Selection, focus, active routing.
    pub const ACCENT: Color32 = Color32::from_rgb(0x7C, 0x9C, 0xFF);
    /// Meter below -18 dBFS.
    pub const SIGNAL_LOW: Color32 = Color32::from_rgb(0x3D, 0xDC, 0x97);
    /// Meter from -18 to -6 dBFS.
    pub const SIGNAL_MID: Color32 = Color32::from_rgb(0xF5, 0xC4, 0x51);
    /// Meter above -6 dBFS, and clip.
    pub const SIGNAL_HIGH: Color32 = Color32::from_rgb(0xFF, 0x5D, 0x5D);
    /// Solo.
    pub const SOLO: Color32 = SIGNAL_MID;
    /// Privacy bus badge.
    pub const PRIVACY: Color32 = Color32::from_rgb(0xB4, 0x8C, 0xFF);
    /// Text drawn on top of a saturated state color.
    pub const ON_STATE: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x10);

    /// Mute: `#FF5D5D` at 85% opacity.
    pub fn mute() -> Color32 {
        Color32::from_rgba_unmultiplied(0xFF, 0x5D, 0x5D, 217)
    }

    /// Distinct hues for the eight equalizer bands.
    pub const BANDS: [Color32; 8] = [
        Color32::from_rgb(0xFF, 0x7A, 0x7A),
        Color32::from_rgb(0xFF, 0xA9, 0x5C),
        Color32::from_rgb(0xF5, 0xD0, 0x5C),
        Color32::from_rgb(0x7D, 0xE0, 0x8E),
        Color32::from_rgb(0x4F, 0xD6, 0xD0),
        Color32::from_rgb(0x7C, 0x9C, 0xFF),
        Color32::from_rgb(0xB4, 0x8C, 0xFF),
        Color32::from_rgb(0xFF, 0x86, 0xC8),
    ];
}

/// Spacing on a 4 px grid.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
}

/// Corner radii.
pub mod radius {
    /// Panels.
    pub const PANEL: f32 = 10.0;
    /// Controls.
    pub const CONTROL: f32 = 6.0;
}

/// Fixed metrics, in points at 100% zoom.
pub mod metrics {
    /// Strip width, full layout.
    pub const STRIP_WIDTH: f32 = 84.0;
    /// Strip width, compact layout.
    pub const STRIP_WIDTH_COMPACT: f32 = 64.0;
    /// Minimum window width the layout is designed for.
    pub const MIN_WINDOW_WIDTH: f32 = 640.0;
    /// Hold time before a privacy bus opens, in seconds.
    pub const PRIVACY_HOLD_S: f32 = 0.6;
}

/// Typefaces. Inter for text, JetBrains Mono for numbers.
pub mod font {
    use egui::{FontFamily, FontId};

    /// Family name of the semibold interface face.
    pub const SEMIBOLD: &str = "ovra-semibold";

    pub fn ui(size: f32) -> FontId {
        FontId::new(size, FontFamily::Proportional)
    }

    pub fn semibold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
    }

    pub fn mono(size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }
}
