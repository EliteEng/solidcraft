#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cad_values::{Vec2, Vec3};
use serde_json::{Value, json};
use solidcraft_io::Geom2;

use crate::Session;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    s.execute(id, &p).unwrap_err().to_string()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// A 600 × 400 rectangle of 40 × 40 × 3 tubes on their centre lines, mitred.
fn rectangle(s: &mut Session) {
    run(s, "sketch.create", json!({"plane": "XY", "name": "Frame"}));
    run(s, "sketch.rectangle.two_point", json!({"p0": [0, 0], "p1": [600, 400]}));
    run(s, "sketch.finish", json!({}));
    let tube = json!({"kind": "rect_tube", "width": 40, "height": 40, "wall": 3});
    run(s, "frame.member", json!({"sketch": "Frame", "profile": tube, "body_name": "Side", "corner": "mitre"}));
}

/// The body whose box holds `p`.
fn body_at(s: &mut Session, p: [f64; 3]) -> String {
    let r = run(s, "inspect.measure", json!({}));
    let holds = |b: &&Value| (0..3).all(|k| f(&b["bbox"]["min"][k]) - 1e-6 <= p[k] && p[k] <= f(&b["bbox"]["max"][k]) + 1e-6);
    r["bodies"].as_array().unwrap().iter().find(holds).unwrap()["name"].as_str().unwrap().to_string()
}

/// The exact box of the one body in a STEP text.
fn step_box(text: &Value) -> cad_geom::Aabb3 {
    let back = solidcraft_kernel::step_import(text.as_str().unwrap()).unwrap();
    assert_eq!(back.bodies.len(), 1);
    back.bodies[0].body.exact_bounds().unwrap()
}

/// The circles and arcs in the band of a view, as (centre, radius).
fn rounds(text: &Value) -> Vec<(Vec2, f64)> {
    let shapes = solidcraft_io::read_dxf(text.as_str().unwrap()).unwrap();
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Geom2::Circle(c, r) => Some((*c, *r)),
            Geom2::Arc { c, a, .. } => Some((*c, cad_geom::det::hypot(a.x - c.x, a.y - c.y))),
            _ => None,
        })
        .collect()
}

/// A post drawn along Y lies along X in its STEP file, from 0 to its mitres' long points
/// (400 + 2 × 20), its 40 × 40 section about the X axis.
#[test]
fn a_member_is_written_as_step_lying_along_x_from_zero() {
    let mut s = Session::default();
    rectangle(&mut s);
    let post = body_at(&mut s, [600.0, 200.0, 0.0]);
    let before = s.doc.features.len();
    let out = run(&mut s, "frame.export_member_step", json!({"body": post}));
    assert!(near(f(&out["length"]), 440.0), "{}", out["length"]);
    let b = step_box(&out["text"]);
    assert!(near(b.min.x, 0.0) && near(b.max.x, 440.0), "{b:?}");
    assert!(near(b.min.y, -20.0) && near(b.max.y, 20.0) && near(b.min.z, -20.0) && near(b.max.z, 20.0), "{b:?}");
    assert_eq!(s.doc.features.len(), before, "the design is not changed");
}

/// A 640 mm rail (600 + 2 × 20) with a 10 mm hole through its top and bottom walls, 100 mm from the middle: the
/// hole's circle is at the same X in the top and bottom views and in neither of the others, and the
/// views are 40 mm high, one below the other in the order the tube rolls.
#[test]
fn a_member_is_written_as_a_dxf_of_its_four_sides_with_the_length_along_x() {
    let mut s = Session::default();
    rectangle(&mut s);
    let rail = body_at(&mut s, [300.0, 0.0, 0.0]);
    run(&mut s, "solid.hole", json!({"position": [200, 0, 20], "direction": [0, 0, -1], "diameter": 10, "depth": 40}));
    let out = run(&mut s, "frame.export_member_dxf", json!({"body": rail, "top": [300, 0, 20]}));
    assert!(near(f(&out["length"]), 640.0), "{}", out["length"]);
    assert!(out.get("uncertain").is_none(), "{}", out["uncertain"]);
    let views = out["views"].as_array().unwrap();
    assert_eq!(views.iter().map(|v| v["view"].as_str().unwrap()).collect::<Vec<_>>(), ["top", "front", "bottom", "back"]);
    for pair in views.windows(2) {
        assert!(f(&pair[0]["at"][1]) > f(&pair[1]["at"][1]) + f(&pair[1]["height"]), "{views:?}");
    }
    for v in views {
        assert!(near(f(&v["height"]), 40.0), "{v}");
        assert!(near(f(&v["at"][0]), 0.0) && near(f(&v["width"]), 640.0), "{v}");
    }
    let text = out["text"].as_str().unwrap();
    assert!(!text.contains("ELLIPSE") && !text.contains("SPLINE") && !text.contains("POLYLINE"), "lines and arcs only");
    // The hole: 220 mm from one end of the 640, 420 from the other, on the middle of the two views that look at it.
    let holes: Vec<Vec2> = rounds(&out["text"]).into_iter().filter(|(_, r)| near(*r, 5.0)).map(|(c, _)| c).collect();
    for (k, seen) in [(0, true), (1, false), (2, true), (3, false)] {
        let middle = f(&views[k]["at"][1]) + 20.0;
        let mine: Vec<&Vec2> = holes.iter().filter(|c| (c.y - middle).abs() < 20.0).collect();
        assert_eq!(!mine.is_empty(), seen, "view {k}: {holes:?}");
        assert!(mine.iter().all(|c| near(c.y, middle) && (near(c.x, 220.0) || near(c.x, 420.0)) && near(c.x, holes[0].x)), "view {k}: {holes:?}");
    }
    // One circle in each of those two views, not the pieces its edge is drawn in.
    let shapes = solidcraft_io::read_dxf(text).unwrap();
    let circles = shapes.iter().filter(|g| matches!(g, Geom2::Circle(_, r) if near(*r, 5.0))).count();
    assert_eq!((circles, holes.len()), (2, 2), "{shapes:?}");
    // The long lines, each whole. Top and bottom show the mitres: 640 along the outside, 560 along the inside. In front
    // and at the back the outline is the flat top and bottom seen edge-on, which end at the 6 mm rounded corners: at their
    // longest, 6 mm in from the outside, 640 − 2 × 6.
    let long = |length: f64, k: usize| {
        let (foot, head) = (f(&views[k]["at"][1]) - 1e-6, f(&views[k]["at"][1]) + 40.0 + 1e-6);
        let whole =
            |g: &&Geom2| matches!(g, Geom2::Line(a, b) if (foot..head).contains(&a.y) && near(a.y, b.y) && ((a.x - b.x).abs() - length).abs() < 1e-4);
        shapes.iter().filter(whole).count()
    };
    assert_eq!([long(640.0, 0), long(560.0, 0), long(640.0, 2), long(560.0, 2)], [1; 4], "{shapes:?}");
    assert_eq!([long(628.0, 1), long(628.0, 3)], [2; 2], "{shapes:?}");
}

/// The side given as `top` is the one the top view shows: with the hole's side in front, its circle is in the front and
/// back views. Hidden edges are drawn only when asked for.
#[test]
fn the_side_picked_is_the_top_view_and_hidden_edges_are_asked_for() {
    let mut s = Session::default();
    rectangle(&mut s);
    let rail = body_at(&mut s, [300.0, 0.0, 0.0]);
    run(&mut s, "solid.hole", json!({"position": [200, 0, 20], "direction": [0, 0, -1], "diameter": 10, "depth": 40}));
    let out = run(&mut s, "frame.export_member_dxf", json!({"body": rail, "top": [300, -20, 0]}));
    let views = out["views"].as_array().unwrap();
    let holes: Vec<Vec2> = rounds(&out["text"]).into_iter().filter(|(_, r)| near(*r, 5.0)).map(|(c, _)| c).collect();
    let shown = |k: usize| holes.iter().any(|c| (c.y - f(&views[k]["at"][1]) - 20.0).abs() < 20.0);
    assert_eq!([shown(0), shown(1), shown(2), shown(3)], [false, true, false, true], "{holes:?}");
    let on_hidden = |text: &Value| text.as_str().unwrap().matches("\n  8\nHIDDEN\n").count();
    assert_eq!(on_hidden(&out["text"]), 0);
    let out = run(&mut s, "frame.export_member_dxf", json!({"body": rail, "hidden": true}));
    assert!(on_hidden(&out["text"]) > 0);
}

/// A round tube has no flat side to pick, and needs none.
#[test]
fn a_round_tube_is_written_by_its_section() {
    let mut s = Session::default();
    run(&mut s, "sketch.create", json!({"plane": "XZ", "name": "Post"}));
    run(&mut s, "sketch.line", json!({"points": [[0, 0], [0, 500]]}));
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "frame.member", json!({"sketch": "Post", "profile": {"kind": "round_tube", "diameter": 48.3, "wall": 4}, "body_name": "Pipe"}));
    let out = run(&mut s, "frame.export_member_dxf", json!({"body": "Pipe"}));
    for v in out["views"].as_array().unwrap() {
        assert!((f(&v["height"]) - 48.3).abs() < 1e-3 && near(f(&v["width"]), 500.0), "{v}");
    }
    let b = step_box(&run(&mut s, "frame.export_member_step", json!({"body": "Pipe"}))["text"]);
    assert!(near(b.max.x, 500.0) && near(b.max.y - b.min.y, 48.3), "{b:?}");
}

/// A frame in a component turned a quarter about X and moved in the assembly: the side picked where the design shows it
/// is the top view, and the member's file is the same as before it was placed.
#[test]
fn a_member_of_a_turned_component_is_picked_where_it_shows() {
    let mut s = Session::default();
    run(&mut s, "component.create", json!({"name": "Skid"}));
    rectangle(&mut s);
    let rail = body_at(&mut s, [300.0, 0.0, 0.0]);
    run(&mut s, "solid.hole", json!({"position": [200, 0, 20], "direction": [0, 0, -1], "diameter": 10, "depth": 40}));
    let before = run(&mut s, "frame.export_member_dxf", json!({"body": rail, "top": [300, 0, 20]}));
    run(&mut s, "component.activate", json!({"component": 0}));
    run(
        &mut s,
        "occurrence.move",
        json!({"occurrence": "Skid:1", "translate": [100, 20, 30], "axis": [1, 0, 0], "angle": "90 deg", "move_grounded": true}),
    );
    // A quarter turn about X takes +Z to −Y: the side at z = 20 shows at y = 20 − 20.
    let after = run(&mut s, "frame.export_member_dxf", json!({"body": rail, "top": [400, 0, 30]}));
    assert_eq!(before["views"], after["views"]);
    let holes = |out: &Value| rounds(&out["text"]).into_iter().filter(|(_, r)| near(*r, 5.0)).map(|(c, _)| c).collect::<Vec<Vec2>>();
    let (a, b) = (holes(&before), holes(&after));
    assert!(!a.is_empty() && a.len() == b.len() && a.iter().zip(&b).all(|(p, q)| near(p.x, q.x) && near(p.y, q.y)), "{a:?} {b:?}");
}

#[test]
fn what_is_not_a_straight_member_or_a_side_is_refused_with_the_reason() {
    let mut s = Session::default();
    rectangle(&mut s);
    let rail = body_at(&mut s, [300.0, 0.0, 0.0]);
    run(&mut s, "solid.box", json!({"length": 20, "width": 10, "height": 5, "body_name": "Block"}));
    for id in ["frame.export_member_step", "frame.export_member_dxf"] {
        assert!(refused(&mut s, id, json!({"body": "Nope"})).contains("no body `Nope`"));
        assert!(refused(&mut s, id, json!({"body": "Block"})).contains("not a frame member"));
        assert!(refused(&mut s, id, json!({"body": rail, "path": 7})).contains("path"));
    }
    let post = body_at(&mut s, [600.0, 200.0, 0.0]);
    let dxf = "frame.export_member_dxf";
    assert!(refused(&mut s, dxf, json!({"body": rail, "top": [300, 0, 900]})).contains("not on a face"));
    assert!(super::is_member(&s, &rail) && !super::is_member(&s, "Block"));
    assert!(super::is_side(&s, &rail, Vec3::new(300.0, 0.0, 20.0)));
    // A post turned away from where its Frame Member made it no longer lies on its section.
    run(&mut s, "solid.move", json!({"bodies": [post], "axis": [1, 0, 0], "angle": "10 deg"}));
    assert!(refused(&mut s, dxf, json!({"body": post})).contains("outside its own profile"));
}
