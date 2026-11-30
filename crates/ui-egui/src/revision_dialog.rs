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

/// Today's date on this computer, `YYYY-MM-DD`.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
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
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("sc_add_revision"), "revision", title)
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
