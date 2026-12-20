//! Numeric readouts: formatting, parsing, and typed entry.

use std::fmt::Write;

use egui::{
    text::{CCursor, CCursorRange},
    Align2, Key, Response, Sense, TextEdit, Ui, Vec2,
};

use crate::tokens::{color, font};

/// Writes `db` into `out` (replacing its content) with one decimal and the
/// sign always shown. Levels at or below -60 dB read `-inf`.
pub fn fmt_db(out: &mut String, db: f32) {
    out.clear();
    if db <= -60.0 {
        out.push_str("-inf");
    } else {
        let _ = write!(out, "{db:+.1}");
    }
}

/// Parses user input such as `-3`, `+2.5`, `-3.5 dB`, or `-inf`.
pub fn parse_db(text: &str) -> Option<f32> {
    let t = text
        .trim()
        .trim_end_matches("dB")
        .trim_end_matches("db")
        .trim();
    let t = t.replace('\u{2212}', "-");
    if t.eq_ignore_ascii_case("-inf") || t.eq_ignore_ascii_case("inf") {
        return Some(-60.0);
    }
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// A text readout that turns into a text field on double-click.
///
/// Returns the committed text when the user confirms an entry (Enter or
/// focus loss); Escape cancels. The caller parses and applies it.
pub fn readout_edit(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    shown: &str,
    width: f32,
) -> (Response, Option<String>) {
    let id = ui.make_persistent_id(id_salt);
    let edit_id = id.with("edit");
    let editing: Option<String> = ui.data(|d| d.get_temp(id));
    if let Some(mut text) = editing {
        let out = TextEdit::singleline(&mut text)
            .id(edit_id)
            .font(font::mono(11.5))
            .desired_width(width)
            .align(Align2::CENTER_CENTER)
            .margin(Vec2::new(2.0, 1.0))
            .show(ui);
        let resp = out.response.response;
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        if resp.lost_focus() {
            ui.data_mut(|d| d.remove_temp::<String>(id));
            if escape {
                return (resp, None);
            }
            return (resp, Some(text));
        }
        ui.data_mut(|d| d.insert_temp(id, text));
        return (resp, None);
    }

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::click());
    let hovered = resp.hovered();
    if ui.is_rect_visible(rect) {
        if hovered {
            ui.painter().rect_filled(rect, 4.0, color::RAISED);
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            shown,
            font::mono(11.5),
            if hovered {
                color::TEXT
            } else {
                color::TEXT_DIM
            },
        );
    }
    let resp = resp.on_hover_text("Double-click to type a value");
    if resp.double_clicked() {
        let len = shown.trim_start_matches('+').chars().count();
        ui.data_mut(|d| d.insert_temp(id, shown.trim_start_matches('+').to_owned()));
        ui.memory_mut(|m| m.request_focus(edit_id));
        let mut state = TextEdit::load_state(ui.ctx(), edit_id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
        state.store(ui.ctx(), edit_id);
    }
    (resp, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_with_sign_and_inf() {
        let mut s = String::new();
        fmt_db(&mut s, -3.54);
        assert_eq!(s, "-3.5");
        fmt_db(&mut s, 2.0);
        assert_eq!(s, "+2.0");
        fmt_db(&mut s, -60.0);
        assert_eq!(s, "-inf");
    }

    #[test]
    fn parses_typed_values() {
        assert_eq!(parse_db("-3"), Some(-3.0));
        assert_eq!(parse_db(" +2.5 dB "), Some(2.5));
        assert_eq!(parse_db("-inf"), Some(-60.0));
        assert_eq!(parse_db("\u{2212}6"), Some(-6.0));
        assert_eq!(parse_db("abc"), None);
        assert_eq!(parse_db("NaN"), None);
    }
}
