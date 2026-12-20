//! Responsive breakpoints.
//!
//! Widths are measured in egui points, after the user zoom, because that is
//! the space the layout actually has to fit into.

use crate::tokens::metrics;

/// Layout class of the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Breakpoint {
    /// 1440 and wider: full strips, drawer docked at the bottom.
    Full,
    /// 1024 to 1439: compact strips, drawer as an overlay.
    Compact,
    /// Below 1024: inputs and buses as tabs, strips scroll horizontally.
    Narrow,
}

impl Breakpoint {
    pub const FULL_MIN: f32 = 1440.0;
    pub const COMPACT_MIN: f32 = 1024.0;

    pub fn for_width(width: f32) -> Self {
        if width >= Self::FULL_MIN {
            Self::Full
        } else if width >= Self::COMPACT_MIN {
            Self::Compact
        } else {
            Self::Narrow
        }
    }

    /// Width of a strip panel in this layout.
    pub fn strip_width(self) -> f32 {
        match self {
            Self::Full => metrics::STRIP_WIDTH,
            Self::Compact | Self::Narrow => metrics::STRIP_WIDTH_COMPACT,
        }
    }

    /// True when the drawer floats over the mixing surface.
    pub fn drawer_is_overlay(self) -> bool {
        self != Self::Full
    }

    pub fn is_compact(self) -> bool {
        self != Self::Full
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_breakpoints_at_the_documented_widths() {
        assert_eq!(Breakpoint::for_width(1920.0), Breakpoint::Full);
        assert_eq!(Breakpoint::for_width(1440.0), Breakpoint::Full);
        assert_eq!(Breakpoint::for_width(1439.9), Breakpoint::Compact);
        assert_eq!(Breakpoint::for_width(1024.0), Breakpoint::Compact);
        assert_eq!(Breakpoint::for_width(1023.9), Breakpoint::Narrow);
        assert_eq!(Breakpoint::for_width(640.0), Breakpoint::Narrow);
    }

    #[test]
    fn compact_layouts_use_narrow_strips_and_overlay_drawer() {
        assert_eq!(Breakpoint::Full.strip_width(), 84.0);
        assert_eq!(Breakpoint::Compact.strip_width(), 64.0);
        assert!(!Breakpoint::Full.drawer_is_overlay());
        assert!(Breakpoint::Narrow.drawer_is_overlay());
    }
}
