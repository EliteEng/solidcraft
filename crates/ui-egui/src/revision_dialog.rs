//! Add Drawing Revision (the ribbon's Drawing Review › Revision): a small window for the new
//! revision row's texts, its date today (the computer's local date) and Drawn the name set in
//! Preferences, then OK adds the row with `drawing.revision.add`. The revision letter or number is
//! the drawing's next one. Esc or Cancel closes it with nothing added.

use serde_json::json;

use crate::{SolveApp, ui_kit};

/// The window's fields while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddRevision {
    pub description: String,
    pub date: String,
    pub designer: String,
    pub checker: String,
    pub error: Option<String>,
}

impl AddRevision {
    /// A new row's texts: the date today and Drawn the name in Preferences.
    pub fn new(app: &SolveApp) -> Self {
        Self { date: today(), designer: app.session.person.name.clone(), ..Default::default() }
    }
}

/// Today's date on this computer, written as its region writes dates ([`date_for`]).
pub fn today() -> String {
    date_for(sys_locale::get_locale().as_deref(), chrono::Local::now().date_naive())
}

/// `date` as the region of `locale` (a BCP 47 tag such as `en-AU`, or a POSIX one such as
/// `en_AU.UTF-8`) writes it: day first in most places (`02/12/2026`, `02.12.2026` in much of
/// Europe), month first in the United States and a few others (`12/02/2026`), year first in East
/// Asia (`2026/12/02`) and Sweden, Lithuania and Canada (`2026-12-02`). A locale with no region,
/// or none at all, gives ISO 8601 (`2026-12-02`).
pub fn date_for(locale: Option<&str>, date: chrono::NaiveDate) -> String {
    let region = locale
        .and_then(|tag| tag.split(['.', '@']).next())
        .and_then(|tag| tag.split(['-', '_']).skip(1).find(|part| part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic())))
        .map(str::to_ascii_uppercase);
    let format = match region.as_deref() {
        None => "%Y-%m-%d",
        Some("US" | "PR" | "PH" | "FM" | "MH" | "PW") => "%m/%d/%Y",
        Some("CN" | "JP" | "KR" | "TW" | "HK" | "MO") => "%Y/%m/%d",
        Some("SE" | "LT" | "CA") => "%Y-%m-%d",
        Some(
            "DE" | "AT" | "CH" | "RU" | "PL" | "CZ" | "SK" | "NO" | "FI" | "DK" | "UA" | "TR" | "RO" | "HR" | "SI" | "RS" | "BY" | "KZ" | "IS" | "EE"
            | "LV" | "BG",
        ) => "%d.%m.%Y",
        Some("NL") => "%d-%m-%Y",
        Some(_) => "%d/%m/%Y",
    };
    date.format(format).to_string()
}

/// Open the window, unless the open design shows no drawing.
pub fn open(app: &mut SolveApp) {
    if app.session.open_drawing.is_some() {
        app.revision_dialog = Some(AddRevision::new(app));
    }
}

/// Esc closes the window before anything else takes the key. True when it did.
pub fn cancel_on_escape(app: &mut SolveApp, ctx: &egui::Context) -> bool {
    if app.revision_dialog.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.revision_dialog = None;
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        return true;
    }
    false
}

pub fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(mut window) = app.revision_dialog.take() else { return };
    if app.session.open_drawing.is_none() {
        return;
    }
    let title = solidcraft_ui_text::tr("cmd.drawing_revision");
    let ok = solidcraft_ui_text::tr("ui.heading_ok");
    let cancel = solidcraft_ui_text::tr("ui.cancel");
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("sc_add_revision"), "drawing_revision", title)
        .actions(ok, cancel, None)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, true, |ui| {
            ui_kit::text_row(ui, solidcraft_ui_text::tr("revision.description"), &mut window.description, "");
            ui_kit::text_row(ui, solidcraft_ui_text::tr("revision.date"), &mut window.date, "");
            ui_kit::text_row(ui, solidcraft_ui_text::tr("revision.drawn"), &mut window.designer, "");
            ui_kit::text_row(ui, solidcraft_ui_text::tr("revision.checked"), &mut window.checker, "");
            if let Some(error) = &window.error {
                ui_kit::text(ui, error, ui_kit::Text::Error("add_revision_error"));
            }
        });
    match action {
        ui_kit::Action::Ok => {
            let set = json!({
                "description": window.description.trim(),
                "date": window.date.trim(),
                "designer": window.designer.trim(),
                "checker": window.checker.trim(),
            });
            if let Err(error) = app.run("drawing.revision.add", json!({"set": set})) {
                window.error = Some(error);
                app.revision_dialog = Some(window);
            }
        }
        ui_kit::Action::None if !closed => app.revision_dialog = Some(window),
        _ => {}
    }
}

#[cfg(test)]
#[path = "revision_dialog_tests.rs"]
mod tests;
