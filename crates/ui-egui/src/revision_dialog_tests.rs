#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;

use super::*;
use crate::scenario::Harness;

/// A box's drawing open in the drawing workspace, with the name "Sam Rivera" set in Preferences.
fn drawing() -> Harness {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.call("ui.prefs", json!({"author_name": "Sam Rivera"}));
    h.app.run("solid.box", json!({"length": 40, "width": 20, "height": 3})).unwrap();
    crate::drawing_workspace::enter(&mut h.app, true).unwrap();
    h.frames(4);
    h.app.run("drawing.create", json!({})).unwrap();
    h.frames(6);
    h
}

/// Add Drawing Revision on Drawing Review opens the window with today's date and the name from
/// Preferences; OK adds the row with what was typed, and the revision is the drawing's next one.
#[test]
fn add_revision_opens_with_today_and_your_name_and_adds_the_row() {
    let mut h = drawing();
    h.app.ui.tab = "DRAWING REVIEW".into();
    h.frames(4);
    assert!(crate::scenario::handle_at("button:drawing.revision").is_some(), "Add Drawing Revision is on DRAWING REVIEW");
    h.step(&json!({"click": {"handle": "button:drawing.revision"}})).unwrap();
    h.frames(3);
    let window = h.app.revision_dialog.clone().expect("the window is open");
    assert_eq!((window.date.as_str(), window.designer.as_str()), (today().as_str(), "Sam Rivera"));
    if let Some(w) = h.app.revision_dialog.as_mut() {
        w.description = "First issue".into();
        w.checker = "Alex".into();
    }
    h.step(&json!({"widget": "OK"})).unwrap();
    h.frames(3);
    assert!(h.app.revision_dialog.is_none(), "OK closes it");
    let rows = h.app.run("drawing.inspect", json!({})).unwrap()["revisions"]["rows"].clone();
    assert_eq!(rows.as_array().map(Vec::len), Some(1), "{rows}");
    let row = &rows[0];
    assert_eq!(
        (&row["description"], &row["designer"], &row["checker"], &row["date"]),
        (&json!("First issue"), &json!("Sam Rivera"), &json!("Alex"), &json!(today())),
        "{row}"
    );
}

/// Revision Table on Drawing Parts puts the drawing's revision table on the sheet shown, at its
/// bottom left, in one click; Esc closes Add Drawing Revision with nothing added.
#[test]
fn revision_table_goes_on_the_sheet_and_esc_closes_the_window() {
    let mut h = drawing();
    h.app.ui.tab = "DRAWING PARTS".into();
    h.frames(4);
    h.step(&json!({"click": {"handle": "button:drawing.revision_table"}})).unwrap();
    h.frames(3);
    let d = h.app.session.drawing("test").unwrap();
    assert_eq!(d.tables.iter().filter(|t| matches!(t.kind, solidcraft_engine::doc::drawing::table::Kind::Revision)).count(), 1);
    open(&mut h.app);
    h.frames(2);
    h.step(&json!({"key": "Escape"})).unwrap();
    h.frames(2);
    assert!(h.app.revision_dialog.is_none(), "Esc closes the window");
    assert_eq!(h.app.run("drawing.inspect", json!({})).unwrap()["revisions"]["rows"].as_array().map(Vec::len), Some(0));
}

/// A revision's date is written as the computer's region writes dates.
#[test]
fn a_revisions_date_follows_the_region() {
    let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
    for (locale, want) in [
        (Some("en-AU"), "02/12/2026"),
        (Some("en_AU.UTF-8"), "02/12/2026"),
        (Some("en-GB"), "02/12/2026"),
        (Some("en-US"), "12/02/2026"),
        (Some("de-DE"), "02.12.2026"),
        (Some("ja-JP"), "2026/12/02"),
        (Some("sv-SE"), "2026-12-02"),
        (Some("zh-Hans-CN"), "2026/12/02"),
        (Some("en"), "2026-12-02"),
        (None, "2026-12-02"),
    ] {
        assert_eq!(date_for(locale, date), want, "{locale:?}");
    }
}
