//! Every change the interface can ask for. Panels only push actions; the
//! application applies them through the session after the frame is drawn.

use ovra_control::{BusIndex, Command};
use ovra_scene::InsertProcessor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Strip(usize),
    Bus(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Selection {
    #[default]
    None,
    Strip(usize),
    Bus(usize),
}

#[derive(Debug, Clone)]
pub enum Action {
    Cmd(Command),
    OpenPrivacy(BusIndex),
    Device(Target, Option<String>),
    Rename(Target, String),
    AddInsert(Target, InsertProcessor),
    RemoveInsert(Target, usize),
    SetInsert {
        target: Target,
        index: usize,
        bypass: bool,
        mix: f32,
    },
    Capture(String),
    Recall(String),
    Undo,
    Redo,
    Save,
    Retry,
    SetZoom(f32),
    SetView(View),
    RescanDevices,
    /// Edit a plugin insert (target, slot index).
    EditPlugin(Target, usize),
    Error(String),
    ApplyPreset(usize, String),
    ToggleLimiter(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Voice,
    Mixer,
    Advanced,
    Mini,
}
