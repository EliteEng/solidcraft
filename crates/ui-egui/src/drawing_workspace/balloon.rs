//! The Drawing workspace's Balloon tool, and a placed balloon's panel (#19029).
//!
//! The tool picks an edge of a part in a view with the drawing tools' shared pick, and shades the edge
//! under the pointer before the click ([`edge_pick::pick`], [`edge_pick::hovered`]). The next click on
//! the sheet places the balloon there with `drawing.balloon.add`: its leader ends on that edge, and it
//! numbers the part the edge is placed through. What a balloon may point at, its number and how it is
//! drawn are the engine's. Its card chooses the table the balloons read, a parts list or a cut list of
//! the drawing, and an edge of something that table doesn't number is refused at the first click. The
//! tool stays in hand for the next balloon; Esc drops the pick, then
//! leaves the tool.
//!
//! A placed balloon's panel shows its number, as `drawing.balloon.inspect` reads it, and chooses the
//! table it reads. Apply and OK send the change through `drawing.balloon.edit`, one undo step.
use serde_json::json;
use solidcraft_engine::doc::{
    drawing::{
        Drawing,
        table::{Kind, SheetTable},
    },
    ids,
};
use solidcraft_kernel::api::record::Vec2;

use super::{close_panel, edge_pick};
use crate::{SolveApp, drawing_sheet_page::OnScreen, ui_kit::Action};

/// The edge picked for the next balloon, on one sheet as of one revision of the design: a moved
/// view or an undo drops it.
pub(super) struct Draft {
    sheet: u64,
    revision: u64,
    view: u64,
    picked: edge_pick::Picked,
    /// Picked on an outline, the edge of its body the balloon is saved by and where its arrow ends on
    /// the sheet; none on an edge.
    outline: Option<(serde_json::Value, Vec2)>,
}

/// A placed balloon's panel fields: the parts list chosen, by its id (none: the one it works out
/// itself), and its number as read at revision `read_at` of the design. An id, not a row, so a
/// list deleted while the panel is open can't move the choice onto another list.
pub(super) struct Edit {
    balloon: u64,
    list: Option<u64>,
    read_at: Option<u64>,
    number: Option<String>,
}

/// Whether an edge is picked for the next balloon.
pub(crate) fn has_pick(app: &SolveApp) -> bool {
    app.drawing_workspace.balloon.is_some()
}

/// Drops the picked edge and keeps the tool: the first Esc, as in the Dimension tool. Whether there
/// was one.
pub(crate) fn clear_picks(app: &mut SolveApp) -> bool {
    app.drawing_workspace.balloon.take().is_some()
}

/// A table a balloon can read: its id, whether it is a cut list, and its name in the panels.
struct Choice {
    id: u64,
    cut: bool,
    label: String,
}

/// The table the next balloons read: the one chosen, while the drawing has it; else the first on the
/// sheet shown, else the first of the drawing. A design that places no component is numbered from its
/// cut list first, any other from its parts list.
fn chosen(app: &SolveApp, tables: &[Choice]) -> Option<usize> {
    let of = |id: u64| tables.iter().position(|t| t.id == id);
    if let Some(at) = app.drawing_workspace.balloon_table.and_then(of) {
        return Some(at);
    }
    let shown = crate::drawing_sheet_page::active_sheet(app);
    let drawing = app.session.drawing("drawing.inspect").ok()?;
    let here = |t: &Choice| drawing.tables.by_id(t.id).is_some_and(|table| Some(table.sheet) == shown);
    let cut_first = app.session.doc.occurrences.is_empty();
    tables.iter().enumerate().min_by_key(|(_, t)| (!here(t), t.cut != cut_first)).map(|(at, _)| at)
}

/// The table chosen for the next balloon and whether it is a cut list, and whether the drawing has one.
fn table_in_hand(app: &SolveApp) -> (Option<(u64, bool)>, bool) {
    let tables = app.session.drawing("drawing.inspect").map(|d| choices(d)).unwrap_or_default();
    let has_cut = tables.iter().any(|t| t.cut);
    (chosen(app, &tables).and_then(|at| tables.get(at)).map(|t| (t.id, t.cut)), has_cut)
}

/// The tool's card: the table its balloons read, the edge picked, in the shared selector (its clear drops the pick, as the first
/// Esc does), what the next click does, then Finish (D08).
pub(super) fn card(app: &mut SolveApp, ctx: &egui::Context) {
    let picked = app.drawing_workspace.balloon.as_ref().map(|draft| draft.picked.body.clone());
    let step = if has_pick(app) { "ui.drawing_balloon_tool.place" } else { "ui.drawing_balloon_tool.pick" };
    let tables = app.session.drawing("drawing.inspect").map(|d| choices(d)).unwrap_or_default();
    let labels: Vec<&str> = tables.iter().map(|t| t.label.as_str()).collect();
    let was = chosen(app, &tables).unwrap_or(0);
    let mut row = was;
    let (clear, answer) = crate::drawing_balloon_tool_panel::placing(app, ctx, &mut row, &labels, picked.as_deref(), step);
    if row != was {
        app.drawing_workspace.balloon_table = tables.get(row).map(|t| t.id);
        // The edge picked was checked against the table before.
        clear_picks(app);
    }
    if clear {
        clear_picks(app);
    }
    if answer.is_some() {
        close_panel(app);
    }
}

/// The tool at paper point `point` of sheet `sheet`: a click within `band` millimetres of an edge of
/// a drawn view picks it, and the next click places the balloon with its centre there. The edge a
/// click would pick, and the one picked, are shaded. With a cut list chosen an outline counts too: the
/// long lines of a pipe, or of a tube with rounded corners, are outlines, and its balloon points where it
/// was clicked. Otherwise an outline line is a curved face's, not an edge,
/// so a balloon's leader can't end on it: the tool passes over it. With no cut list chosen, an edge of
/// the design's own body isn't shaded, and a click on one says what numbers it.
pub(crate) fn on_sheet(app: &mut SolveApp, painter: &egui::Painter, at: OnScreen, sheet: u64, point: Vec2, band: f64, clicked: bool) {
    let revision = app.session.revision;
    let (table, has_cut_list) = table_in_hand(app);
    let on_cut_list = table.is_some_and(|(_, cut)| cut);
    let mut draft = app.drawing_workspace.balloon.take().filter(|d| d.sheet == sheet && d.revision == revision);
    if clicked {
        draft = match draft {
            // Placed or refused, the next click picks again.
            Some(ready) => {
                place(app, ready, point);
                None
            }
            None => match edge_pick::pick(app, sheet, point, band, true)
                .map(|hit| hit.filter(|(_, edge)| on_cut_list || !edge.is_outline() || (has_cut_list && edge.path.is_empty())))
            {
                // A parts list numbers a part placed as a component (the engine's rule, `check_balloon`):
                // an edge of the design's own body is refused here, in plain words, not after the
                // second click in the engine's.
                Ok(Some((_, edge))) if edge.path.is_empty() && !on_cut_list => {
                    let why =
                        if has_cut_list { tr!("ui.drawing_balloon_tool.choose_cut_list") } else { tr!("ui.drawing_balloon_tool.not_component") };
                    app.set_status(why.to_owned(), true);
                    None
                }
                Ok(Some((view, edge)))
                    if table
                        .is_some_and(|(id, _)| !solidcraft_engine::cmd::balloon_table_numbers(&app.session, id, view, &edge.body, &edge.path)) =>
                {
                    let why =
                        if on_cut_list { tr!("ui.drawing_balloon_tool.not_in_cut_list") } else { tr!("ui.drawing_balloon_tool.not_in_parts_list") };
                    app.set_status(why.to_owned(), true);
                    None
                }
                Ok(Some((view, picked))) => {
                    let outline = picked.outline_place(app, point);
                    // An outline whose body has no edge to save it by is passed over.
                    (outline.is_some() || !picked.is_outline()).then_some(Draft { sheet, revision, view, picked, outline })
                }
                Ok(None) => None,
                Err(error) => {
                    app.set_status(error, true);
                    None
                }
            },
        };
    }
    let hovered = edge_pick::hovered(app, at, sheet, point, band, draft.is_none())
        .filter(|(_, edge)| on_cut_list || !(edge.is_outline() || edge.path.is_empty()));
    if let Some((_, edge)) = hovered {
        edge_pick::paint_pick(painter, at, edge.shape, &edge.stroke);
    }
    if let Some(d) = &draft {
        edge_pick::paint_pick(painter, at, d.picked.shape, &d.picked.stroke);
        painter.ctx().request_repaint();
    }
    app.drawing_workspace.balloon = draft;
}

/// Adds the balloon `draft` points, its centre at paper point `point`. A refusal (a body of the
/// design itself, a part its view leaves out) goes on the status line in the engine's words.
fn place(app: &mut SolveApp, draft: Draft, point: Vec2) {
    let centre = app.session.drawing("drawing.inspect").ok().and_then(|drawing| drawing.view_centre(draft.view).ok());
    let Some(centre) = centre else { return };
    // On paper, from the view's centre, so it moves with the view.
    let at = point - centre;
    let mut params = json!({"view": ids::encode(draft.view), "at": [at.x, at.y]});
    params["edge"] = match draft.outline {
        Some((edge, tip)) => {
            let tip = tip - centre;
            params["tip"] = json!([tip.x, tip.y]);
            edge
        }
        None => draft.picked.edge(),
    };
    if let (Some((table, _)), _) = table_in_hand(app) {
        params["parts_list"] = json!(ids::encode(table));
    }
    if let Err(error) = app.run("drawing.balloon.add", params) {
        super::say_refused(app, "drawing.balloon.add", &error);
    }
}

/// The drawing's parts lists and cut lists in order, each with its name in the panels, numbered by
/// kind: "Parts list 2 · Sheet 1", "Cut list 1 · Sheet 1".
fn choices(drawing: &Drawing) -> Vec<Choice> {
    let (mut parts, mut cuts) = (0usize, 0usize);
    let mut one = |table: &SheetTable| {
        let cut = match table.kind {
            Kind::PartsList(_) => false,
            Kind::CutList(_) => true,
            Kind::Revision => return None,
        };
        let count = if cut { &mut cuts } else { &mut parts };
        *count += 1;
        let number = count.to_string();
        let sheet =
            drawing.sheets.iter().find(|sheet| sheet.id == table.sheet).map(|sheet| crate::i18n::tr_sheet_name(&sheet.name)).unwrap_or_default();
        let label = if cut {
            tr!("ui.drawing_balloon.cut_list", number = number.as_str(), sheet = &sheet)
        } else {
            tr!("ui.drawing_balloon.parts_list", number = number.as_str(), sheet = &sheet)
        };
        Some(Choice { id: table.id, cut, label })
    };
    drawing.tables.iter().filter_map(|table| one(table)).collect()
}

/// Balloon `id`'s number as `drawing.balloon.inspect` reads it: its row's item, none without one.
fn number(app: &mut SolveApp, id: u64) -> Option<String> {
    let read = app.run("drawing.balloon.inspect", json!({"balloon": ids::encode(id)})).ok()?;
    read["item"].as_str().map(str::to_owned)
}

/// A placed balloon's card: its number, read again whenever the design changes, and the table
/// it reads. Apply and OK send a changed choice through `drawing.balloon.edit`, one undo step; OK and
/// Cancel close the card, and so does an undo that takes the balloon away.
pub(super) fn editor(app: &mut SolveApp, ctx: &egui::Context, selected: u64) {
    let placed = app.session.drawing("drawing.inspect").ok().and_then(|drawing| {
        let balloon = drawing.balloons.by_id(selected)?;
        // Only a cut list numbers a body of the design itself.
        let own_body = balloon.edge.path.is_empty();
        let lists: Vec<(u64, String)> = choices(drawing).into_iter().filter(|t| t.cut || !own_body).map(|t| (t.id, t.label)).collect();
        Some((balloon.parts_list, lists))
    });
    let Some((named, lists)) = placed else {
        close_panel(app);
        return;
    };
    let mut edit = app.drawing_workspace.balloon_edit.take().filter(|edit| edit.balloon == selected).unwrap_or(Edit {
        balloon: selected,
        list: named,
        read_at: None,
        number: None,
    });
    let revision = app.session.revision;
    if edit.read_at != Some(revision) {
        edit.number = number(app, selected);
        edit.list = named;
        edit.read_at = Some(revision);
    }
    let mut labels = vec![tr!("ui.drawing_panel.auto")];
    labels.extend(lists.iter().map(|(_, label)| label.as_str()));
    // The row of each list: 0 is Auto. A chosen list deleted since falls back to the balloon's own.
    let row_of = |id: Option<u64>| id.and_then(|id| lists.iter().position(|(list, _)| *list == id)).map(|at| at + 1);
    let mut row = if edit.list.is_none() { 0 } else { row_of(edit.list).or_else(|| row_of(named)).unwrap_or(0) };
    let answer = crate::drawing_balloon_tool_panel::editing(app, ctx, edit.number.as_deref(), &mut row, &labels);
    if answer == Some(Action::Cancel) {
        close_panel(app);
        return;
    }
    let wanted = row.checked_sub(1).and_then(|at| lists.get(at)).map(|(id, _)| *id);
    edit.list = wanted;
    app.drawing_workspace.balloon_edit = Some(edit);
    let ok = answer == Some(Action::Ok);
    if !matches!(answer, Some(Action::Ok | Action::Apply)) || wanted == named {
        if ok {
            close_panel(app);
        }
        return;
    }
    match app.run("drawing.balloon.edit", json!({"balloon": ids::encode(selected), "set": {"parts_list": wanted.map(ids::encode)}})) {
        // The number is read again from the balloon as it is now.
        Ok(_) if ok => {
            close_panel(app);
        }
        Ok(_) => {}
        Err(error) => super::say_refused(app, "drawing.balloon.edit", &error),
    }
}

/// The number the open balloon panel shows, for tests: none without a panel, `Some(None)` when it
/// has no number.
#[cfg(test)]
pub(crate) fn number_shown(app: &SolveApp) -> Option<Option<String>> {
    app.drawing_workspace.balloon_edit.as_ref().map(|edit| edit.number.clone())
}
