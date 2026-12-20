//! Design tokens: the single source of truth for color, spacing, radius, and
//! fixed metrics. Values follow `docs/architecture/user-interface.md`.

use egui::Color32;

/// Ash palette. Keep surfaces neutral and reserve color for state.
pub mod color {
    use super::Color32;

    /// Window background.
    pub const CANVAS: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
    /// Strip and bus panels.
    pub const SURFACE: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
    /// Controls and popovers.
    pub const RAISED: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
    /// A step above raised, for hover states.
    pub const RAISED_HOVER: Color32 = Color32::from_rgb(0x20, 0x20, 0x20);
    /// Dividers and fader tracks.
    pub const LINE: Color32 = Color32::from_rgb(0x29, 0x29, 0x29);
    /// Labels and values.
    pub const TEXT: Color32 = Color32::from_rgb(0xd8, 0xd8, 0xd8);
    /// Units and captions.
    pub const TEXT_DIM: Color32 = Color32::from_rgb(0x8a, 0x8a, 0x8a);
    /// Selection, focus, active routing.
    pub const ACCENT: Color32 = Color32::from_rgb(0x82, 0xb8, 0xc8);
    /// Meter below -18 dBFS.
    pub const SIGNAL_LOW: Color32 = Color32::from_rgb(0x90, 0xa9, 0x59);
    /// Meter from -18 to -6 dBFS.
    pub const SIGNAL_MID: Color32 = Color32::from_rgb(0xf4, 0xbf, 0x75);
    /// Meter above -6 dBFS, and clip.
    pub const SIGNAL_HIGH: Color32 = Color32::from_rgb(0xd0, 0x60, 0x60);
    /// Solo.
    pub const SOLO: Color32 = SIGNAL_MID;
    /// Privacy bus badge.
    pub const PRIVACY: Color32 = Color32::from_rgb(0xc2, 0x8c, 0xb8);
    /// Text drawn on top of a saturated state color.
    pub const ON_STATE: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);

    /// Mute: `#d06060` at 85% opacity.
    pub fn mute() -> Color32 {
        Color32::from_rgba_unmultiplied(0xd0, 0x60, 0x60, 217)
    }

    /// Distinct hues for the eight equalizer bands.
    pub const BANDS: [Color32; 8] = [
        Color32::from_rgb(0xc5, 0x55, 0x55),
        Color32::from_rgb(0xf4, 0xbf, 0x75),
        Color32::from_rgb(0xfe, 0xca, 0x88),
        Color32::from_rgb(0xaa, 0xc4, 0x74),
        Color32::from_rgb(0x75, 0xb5, 0xaa),
        Color32::from_rgb(0x82, 0xb8, 0xc8),
        Color32::from_rgb(0xaa, 0x75, 0x9f),
        Color32::from_rgb(0xc2, 0x8c, 0xb8),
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
