//! One frame member as a file for the machine that cuts it (#4003): `frame.export_member_step`
//! writes its solid lying along X, `frame.export_member_dxf` its four sides drawn exactly from its
//! edges. The member is found and laid down by its Frame Member's own line and section.

use cad_geom::Aabb2;
use cad_geom::loop_lines::join_stretches;
use cad_geom::split_curve::{ArcPiece, JoinedArcs, joined_arcs};
use cad_values::{Seg2, Vec2, Vec3};
use serde_json::Value;
use solidcraft_geom::prelude::*;
use solidcraft_io::{DxfEntity, DxfLayer, DxfLinetype, DxfShape};
use solidcraft_kernel::hlr::{self, Options, Placement, Visibility};
use solidcraft_kernel::{Body, ExportBody, StepHeader, affine};

use super::CommandSpec;
use super::file::{prove_for_export, publish_export_file, refuse_cancelled_export};
use crate::params::bad;
use crate::schema::frame_export::{ExportMemberDxfParams, ExportMemberStepParams, MemberDxfResult, MemberFile, MemberStepResult, MemberView};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session};

const STEP: &str = "frame.export_member_step";
const DXF: &str = "frame.export_member_dxf";
const STEP_CONTRACT: TypedContract<ExportMemberStepParams> = TypedContract::new();
const DXF_CONTRACT: TypedContract<ExportMemberDxfParams> = TypedContract::new();
/// DXF's `$INSUNITS` for millimetres.
const MILLIMETRES: i32 = 4;
/// How far the arcs that stand for another curve may lie from it (mm).
const ARC_FIT: f64 = 1e-3;
/// A piece of an edge no larger than this (mm) is rounding where two edges meet on screen, not something to cut.
const SPECK: f64 = 1e-4;
/// How near two pieces must be to be one line or lie on one circle (mm).
const JOIN: f64 = 1e-5;
/// How far a member may reach outside its own profile before it isn't where its Frame Member made it (mm).
const SECTION_SLACK: f64 = 1e-3;
/// The largest part of a side's normal that may lie along the member.
const SQUARE: f64 = 1e-6;
/// The height of the names beside the views (mm).
const LABEL_HEIGHT: f64 = 5.0;

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new(STEP, "Export Member as STEP", crate::checked!("frame.export_member_step", export_step))
        .icon("export")
        .noundo()
        .contract(&STEP_CONTRACT)
        .output(output_schema_for::<MemberStepResult>)
        .params("body: a straight frame member, by its body's name; path?: .step file to write (else the STEP text is returned) → {path | text, length, warnings?}: the member's solid alone, lying along +X from x = 0, its section's x and y along Y and Z, ready for a tube laser or a beam line; length: how long it is along X, in mm. The design is not changed"),
    CommandSpec::new(DXF, "Export Member as DXF", crate::checked!("frame.export_member_dxf", export_dxf))
        .icon("export")
        .noundo()
        .contract(&DXF_CONTRACT)
        .output(output_schema_for::<MemberDxfResult>)
        .params("body: a straight frame member, by its body's name; top?: [x, y, z] on the flat side the top view looks at, in mm (default: the side its section's y points out of); hidden?: also draw hidden edges, dashed on layer HIDDEN (default false); path?: .dxf file to write (else the DXF text is returned) → {path | text, length, views: [{view, width, height, at}], uncertain?, warnings?}: the member's four sides at 1:1 in mm, top, front, bottom and back, one below the other, each the one above it rolled a quarter turn, with the length along X from x = 0 so cuts and holes line up. Lines, arcs and circles only, taken from the exact edges: other curves as arcs within 0.001 mm. Layers VISIBLE, HIDDEN, LABELS, and UNCERTAIN for `uncertain` pieces that may be hidden. The design is not changed"),
];

/// A member laid along +X from x = 0, its section's x and y along Y and Z.
struct Laid {
    body: Body,
    length: f64,
}

/// Whether the body shown as `name` is a frame member's, which the exports take.
pub fn is_member(s: &Session, name: &str) -> bool {
    let Ok(world) = s.world_state() else { return false };
    world.body(name).is_some_and(|b| s.model.state().frame_member(b.definition_name()).is_some())
}

/// Whether `point` is on a flat side of member `name`, which the DXF's top view can look at: not
/// one of its ends, nor a round.
pub fn is_side(s: &Session, name: &str, point: Vec3) -> bool {
    laid(s, DXF, name).and_then(|member| side(s, &member, name, point)).is_ok()
}

/// The member shown as `name`, laid along X.
fn laid(s: &Session, cmd: &str, name: &str) -> Result<Laid> {
    let world = s.world_state()?;
    let shown = world.body(name).ok_or_else(|| bad(cmd, format!("no body `{name}`")))?;
    // Its section is in its component's own coordinates, as the model's bodies are.
    let state = s.model.state();
    let own = shown.definition_name();
    let (plane, region) = solidcraft_doc::frame::member_plane(&s.doc, &state, own).map_err(|e| bad(cmd, e.to_string()))?;
    let body = state.body(own).ok_or_else(|| bad(cmd, format!("no body `{own}`")))?;
    let column = |v: Vec3, w: f64| [v.x, v.y, v.z, w];
    let frame = [column(plane.normal(), 0.0), column(plane.x, 0.0), column(plane.y, 0.0), column(plane.origin, 1.0)];
    let lay = |body: &Body, frame: &affine::Matrix| -> Result<Body> {
        let turn = affine::inverse(frame).map_err(|e| bad(cmd, format!("the member's section can't be laid down: {e}")))?;
        Ok(solidcraft_kernel::transform_matrix(body, turn)?)
    };
    let at_line = lay(&body.body, &frame)?;
    let bounds = at_line.exact_bounds()?;
    let section = region.bounds();
    let inside = |lo: f64, hi: f64, from: f64, to: f64| lo >= from - SECTION_SLACK && hi <= to + SECTION_SLACK;
    if !inside(bounds.min.y, bounds.max.y, section.min.x, section.max.x) || !inside(bounds.min.z, bounds.max.z, section.min.y, section.max.y) {
        return Err(bad(
            cmd,
            format!(
                "`{name}` reaches outside its own profile: only a straight member can be exported, where its Frame Member made it and with nothing joined on"
            ),
        ));
    }
    // A mitre or a cope can reach back past the start of the member's line.
    let start = affine::translation([bounds.min.x, 0.0, 0.0]).map_err(|e| bad(cmd, e.to_string()))?;
    Ok(Laid { body: lay(&at_line, &start)?, length: bounds.size().x })
}

/// The direction out of the flat side of `member` that holds `point`, picked on the body shown as `name`.
fn side(s: &Session, member: &Laid, name: &str, point: Vec3) -> Result<Vec3> {
    let world = s.world_state()?;
    let shown = world.body(name).ok_or_else(|| bad(DXF, format!("no body `{name}`")))?;
    let face = solidcraft_doc::appearance::face_index_at(shown, point).ok_or_else(|| bad(DXF, format!("`top` is not on a face of `{name}`")))?;
    // Placing and laying a body down keeps the order of its faces.
    let out = member.body.planar_face(face).ok_or_else(|| bad(DXF, "`top` is on a round face: give a point on a flat side"))?.normal();
    if out.x.abs() > SQUARE {
        return Err(bad(DXF, "`top` is on an end of the member: give a point on one of its sides"));
    }
    Ok(out)
}

/// `text` written to `path`, or handed back without one.
fn written(path: Option<String>, text: String) -> Result<MemberFile> {
    match path.filter(|p| !p.trim().is_empty()) {
        Some(path) => {
            publish_export_file(&path, text.as_bytes(), true)?;
            Ok(MemberFile::Written { path })
        }
        None => Ok(MemberFile::Text { text }),
    }
}

/// The body the model holds for the one shown as `name`, as the certificates name it.
fn own_name(s: &Session, name: &str) -> Result<String> {
    Ok(s.world_state()?.body(name).map_or_else(|| name.to_string(), |b| b.definition_name().to_string()))
}

fn export_step(s: &mut Session, p: &Value) -> Result<Value> {
    let a: ExportMemberStepParams = crate::schema::read(STEP, p)?;
    let member = laid(s, STEP, &a.body)?;
    let warnings = prove_for_export(s, &[own_name(s, &a.body)?])?;
    let body = ExportBody { name: a.body, body: &member.body, color: member.body.color() };
    let text = solidcraft_kernel::step_export_bodies(&[body], &StepHeader { organization: "SolidCraft".into(), ..Default::default() })?;
    let out = MemberStepResult { file: written(a.path, text)?, length: member.length, warnings, param_warnings: Vec::new() };
    serde_json::to_value(out).map_err(|e| bad(STEP, e.to_string()))
}

/// A view's lines on its own screen, each with its layer.
struct Drawn {
    view: &'static str,
    lines: Vec<(&'static str, Seg2)>,
    bounds: Aabb2,
}

fn export_dxf(s: &mut Session, p: &Value) -> Result<Value> {
    let a: ExportMemberDxfParams = crate::schema::read(DXF, p)?;
    let member = laid(s, DXF, &a.body)?;
    let top = match a.top {
        Some(point) => side(s, &member, &a.body, point.0)?,
        None => Vec3::new(0.0, 0.0, 1.0),
    };
    let warnings = prove_for_export(s, &[own_name(s, &a.body)?])?;
    let hidden = a.hidden.unwrap_or(false);
    // Where a flat side runs into a rounded corner there is nothing to cut.
    let options = Options { tangent_edges: false, ..Options::default() };
    let cancel = || solidcraft_doc::progress::cancelled();
    let refused = |e: hlr::HlrError| if cancel() { EngineError::Cancelled("export".into()) } else { bad(DXF, e.to_string()) };
    let freeform = || bad(DXF, "not supported yet: a member with freeform faces");
    let prepared = hlr::prepare_body_unless_freeform(&member.body, &options, &cancel).map_err(refused)?.ok_or_else(freeform)?;
    let prepared = std::slice::from_ref(&prepared);
    let axes = [Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)];
    let placed = [Placement { body: 0, rotation: axes, translation: Vec3::ZERO }];
    // The side a quarter turn on about +X, the member's direction; a view's right is +X in all four.
    let front = Vec3::new(0.0, -top.z, top.y);
    let mut drawn = Vec::new();
    let mut uncertain = 0;
    for (view, look, up) in [("top", -top, -front), ("front", -front, top), ("bottom", top, front), ("back", front, -top)] {
        let screen = hlr::view(look, up).map_err(refused)?;
        let drawing = hlr::hidden_lines(prepared, &placed, &screen, &options, &cancel).map_err(refused)?;
        if !drawing.unsupported.is_empty() {
            return Err(freeform());
        }
        let mut lines = Vec::new();
        for line in &drawing.lines {
            for piece in line.pieces.iter().filter(|piece| !piece.covered) {
                let layer = match piece.visibility {
                    Visibility::Visible => "VISIBLE",
                    Visibility::Hidden if hidden => "HIDDEN",
                    Visibility::Hidden => continue,
                    Visibility::Uncertain => "UNCERTAIN",
                };
                let mut curves = piece.geometry.iter().filter(|curve| curve.bounds().diagonal() > SPECK).peekable();
                if layer == "UNCERTAIN" && curves.peek().is_some() {
                    uncertain += 1;
                }
                for curve in curves {
                    let arcs = curve.fit_arcs(ARC_FIT).ok_or_else(|| bad(DXF, "one of the member's edges can't be written as arcs"))?;
                    lines.extend(arcs.into_iter().map(|arc| (layer, arc)));
                }
            }
        }
        let bounds = lines.iter().fold(Aabb2::EMPTY, |all, (_, curve)| all.union(&curve.bounds()));
        if lines.is_empty() {
            return Err(bad(DXF, format!("the {view} view has no lines, so no file was written")));
        }
        drawn.push(Drawn { view, lines, bounds });
    }
    let (views, entities) = stacked(drawn);
    let layers = [
        DxfLayer::new("VISIBLE", 7),
        DxfLayer { linetype: DxfLinetype::Hidden, ..DxfLayer::new("HIDDEN", 8) },
        DxfLayer::new("UNCERTAIN", 1),
        DxfLayer::new("LABELS", 3),
    ];
    let text = solidcraft_io::write_dxf_drawing_units(&layers, &entities, MILLIMETRES)?;
    refuse_cancelled_export()?;
    let out = MemberDxfResult { file: written(a.path, text)?, length: member.length, views, uncertain, warnings, param_warnings: Vec::new() };
    serde_json::to_value(out).map_err(|e| bad(DXF, e.to_string()))
}

/// The views one below the other, in order, the last on y = 0, each with its name to its left.
fn stacked(drawn: Vec<Drawn>) -> (Vec<MemberView>, Vec<DxfEntity>) {
    let height = |d: &Drawn| d.bounds.size().y;
    let gap = 20.0 + drawn.iter().map(height).fold(0.0, f64::max) / 2.0;
    let mut entities = Vec::new();
    let mut views = Vec::new();
    let mut foot = 0.0;
    for d in drawn.iter().rev() {
        let by = Vec2::new(0.0, foot - d.bounds.min.y);
        for layer in ["VISIBLE", "HIDDEN", "UNCERTAIN"] {
            let mine = d.lines.iter().filter(|(on, _)| *on == layer).map(|(_, curve)| curve);
            entities.extend(shapes(mine, by).into_iter().map(|shape| DxfEntity { layer: layer.into(), shape }));
        }
        let label = DxfShape::Text { at: Vec2::new(-LABEL_HEIGHT * 8.0, foot), height: LABEL_HEIGHT, angle_deg: 0.0, text: d.view.to_uppercase() };
        entities.push(DxfEntity { layer: "LABELS".into(), shape: label });
        views.push(MemberView { view: d.view.into(), width: d.bounds.size().x, height: height(d), at: [d.bounds.min.x, foot] });
        foot += height(d) + gap;
    }
    views.reverse();
    (views, entities)
}

/// `curves`, lines and arcs moved by `by`, with the pieces of one line or of one circle joined, as DXF entities: a
/// hole comes as one circle however many pieces its edge is drawn in.
fn shapes<'a>(curves: impl Iterator<Item = &'a Seg2>, by: Vec2) -> Vec<DxfShape> {
    let (mut lines, mut arcs) = (Vec::new(), Vec::new());
    for curve in curves {
        let (from, to) = (curve.start() + by, curve.end() + by);
        match *curve {
            Seg2::Arc { center, sweep, .. } => {
                // Anticlockwise, as the join and the DXF take them.
                let (from, to) = if sweep >= 0.0 { (from, to) } else { (to, from) };
                arcs.push(ArcPiece { centre: center + by, from, to });
            }
            _ => lines.push([from, to]),
        }
    }
    let mut out: Vec<DxfShape> = join_stretches(lines, JOIN).into_iter().map(|[a, b]| DxfShape::Line(a, b)).collect();
    while let Some(mut arc) = arcs.pop() {
        let mut circle = None;
        while circle.is_none() {
            let next = arcs.iter().enumerate().find_map(|(i, other)| Some((i, joined_arcs(&[arc, *other])?)));
            let Some((i, joined)) = next else { break };
            arcs.swap_remove(i);
            match joined {
                JoinedArcs::Arc(longer) => arc = longer,
                JoinedArcs::Circle { centre, radius } => circle = Some((centre, radius)),
            }
        }
        out.push(match circle {
            Some((c, r)) => {
                // What is left of that circle lies on it.
                arcs.retain(|other| other.centre.dist(c) > JOIN || (other.from.dist(c) - r).abs() > JOIN);
                DxfShape::Circle { c, r }
            }
            None => {
                let turn = |p: Vec2| (p - arc.centre).angle().to_degrees();
                DxfShape::Arc { c: arc.centre, r: arc.from.dist(arc.centre), a0: turn(arc.from), a1: turn(arc.to) }
            }
        });
    }
    out
}

#[cfg(test)]
#[path = "frame_export_tests.rs"]
mod tests;
