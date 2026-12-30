//! Merge Lines on drawn 3D lines: lines joined end to end on one straight line become one line,
//! as the planar Merge Lines does for 2D lines (#20317). A frame run drawn in a 3D sketch as
//! several pieces makes one member per piece; merged, it is one line and one member.
//!
//! The first line keeps its id and runs from one outer end of the run to the other; the others
//! go. What held every piece's direction (along an axis, parallel, an angle, parallel to a plane)
//! moves onto the merged line; what measured one piece (its length, an equal length) goes. A
//! point between two pieces that something else still uses (a third curve joined there, a Fix,
//! a dimension) stays as a 3D point held on the merged line.

use std::collections::HashMap;

use solidcraft_geom::prelude::*;
use solidcraft_kernel::api::record::Vec3;

use crate::model::{Result, Sketch, SketchError};
use crate::wire::drawn_polyline;
use crate::wire_solve::{MEET, WireConstraintKind, WirePoint};

/// How far a line's end may sit off the run's line and still be on it, in mm.
const ON_LINE: f64 = 1e-6;

/// What [`Sketch::merge_drawn_lines`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawnMerge {
    /// The merged line: the first line given.
    pub line: String,
    /// The lines that went.
    pub removed: Vec<String>,
    /// The 3D points kept between pieces, held on the merged line.
    pub kept_points: Vec<String>,
}

/// Where a fit point of a piece goes.
#[derive(Clone, Copy, PartialEq)]
enum Goes {
    /// An end of the merged line (0: start, 1: end).
    End(usize),
    /// The joint between two pieces, by its order along the run.
    Joint(usize),
}

impl Sketch {
    /// Merge the drawn 3D lines `ids`, joined end to end on one straight line, into the first.
    /// Refused, with the reason and with the sketch as it was, where they are not such a run.
    pub fn merge_drawn_lines(&mut self, ids: &[String]) -> Result<DrawnMerge> {
        let bad = |m: String| SketchError::Invalid(m);
        let mut run: Vec<String> = Vec::new();
        for id in ids {
            if !self.is_drawn_line(id) {
                return Err(bad(format!("`{id}` is not a drawn 3D line: only straight lines merge")));
            }
            if !run.contains(id) {
                run.push(id.clone());
            }
        }
        if run.len() < 2 {
            return Err(bad("`curves` must name at least two lines to merge".into()));
        }
        let wire = |id: &str| self.wires.iter().find(|w| w.id == id);
        let ends = |id: &str| -> Result<(Vec3, Vec3)> {
            match wire(id).map(|w| w.fit.as_slice()) {
                Some([a, b]) => Ok((*a, *b)),
                _ => Err(bad(format!("`{id}` is not a drawn 3D line: only straight lines merge"))),
            }
        };
        let kept = run[0].clone();
        let space = wire(&kept).map(|w| w.space).unwrap_or_default();
        if run.iter().any(|id| wire(id).is_some_and(|w| w.space != space)) {
            return Err(bad("these 3D lines are in different coordinate spaces (one fixed in the world, one in its component)".into()));
        }
        let (origin, far) = ends(&kept)?;
        let dir = (far - origin).normalized().ok_or_else(|| bad(format!("`{kept}` has no length")))?;
        // Each piece: where it starts and ends along the run, its low and high end's index, and
        // whether it runs against the kept line.
        struct Piece {
            id: String,
            lo: f64,
            hi: f64,
            i_lo: usize,
            reversed: bool,
        }
        let mut pieces = Vec::new();
        for id in &run {
            let (a, b) = ends(id)?;
            for q in [a, b] {
                let off = (q - origin) - dir * (q - origin).dot(dir);
                if off.len() > ON_LINE * (1.0 + (q - origin).len()) {
                    return Err(bad("these lines don't lie on one straight line".into()));
                }
            }
            let (ta, tb) = ((a - origin).dot(dir), (b - origin).dot(dir));
            pieces.push(if ta <= tb {
                Piece { id: id.clone(), lo: ta, hi: tb, i_lo: 0, reversed: false }
            } else {
                Piece { id: id.clone(), lo: tb, hi: ta, i_lo: 1, reversed: true }
            });
        }
        pieces.sort_by(|x, y| x.lo.total_cmp(&y.lo));
        let end = |wire: &str, index: usize| WirePoint { wire: wire.to_string(), index };
        let joined = |p: &WirePoint, q: &WirePoint| {
            self.wire_constraints
                .iter()
                .any(|c| matches!(&c.kind, WireConstraintKind::Coincident { a, b } if (a == p && b == q) || (a == q && b == p)))
        };
        let mut goes: HashMap<WirePoint, Goes> = HashMap::new();
        let mut joint_at: Vec<Vec3> = Vec::new();
        for (k, w) in pieces.windows(2).enumerate() {
            let [prev, next] = w else { continue };
            let (p, q) = (end(&prev.id, 1 - prev.i_lo), end(&next.id, next.i_lo));
            let fit_at = |w: &WirePoint| wire(&w.wire).and_then(|x| x.fit.get(w.index).copied());
            let (Some(at_p), Some(at_q)) = (fit_at(&p), fit_at(&q)) else {
                return Err(bad("these lines don't join end to end".into()));
            };
            if (at_p.dist(at_q) >= MEET && !joined(&p, &q)) || next.hi <= prev.hi || (next.lo - prev.hi).abs() > MEET.max(ON_LINE) {
                return Err(bad("these lines don't join end to end: each must start where another ends, with nothing overlapping".into()));
            }
            goes.insert(p, Goes::Joint(k));
            goes.insert(q, Goes::Joint(k));
            joint_at.push(at_p);
        }
        let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else { return Err(bad("nothing to merge".into())) };
        let kept_reversed = pieces.iter().find(|p| p.id == kept).is_some_and(|p| p.reversed);
        // The merged line keeps the kept line's direction.
        let (start_end, end_end) = if kept_reversed { (1, 0) } else { (0, 1) };
        goes.insert(end(&first.id, first.i_lo), Goes::End(start_end));
        goes.insert(end(&last.id, 1 - last.i_lo), Goes::End(end_end));
        let lo_at = wire(&first.id).and_then(|w| w.fit.get(first.i_lo).copied()).unwrap_or(origin);
        let hi_at = wire(&last.id).and_then(|w| w.fit.get(1 - last.i_lo).copied()).unwrap_or(far);
        let new_fit = if kept_reversed { [hi_at, lo_at] } else { [lo_at, hi_at] };
        // Against the merged line: a piece drawn the other way from the kept line.
        let flipped: Vec<&str> = pieces.iter().filter(|p| p.reversed != kept_reversed).map(|p| p.id.as_str()).collect();
        let in_run = |id: &str| run.iter().any(|r| r == id);
        // Built on a copy, so a step that fails leaves the sketch as it was.
        let mut sk = self.clone();
        // A joint is named by a stand-in until it is known to be needed.
        let stand_in = |k: usize| WirePoint { wire: format!("\u{0}joint{k}"), index: 0 };
        let map_point = |p: &mut WirePoint| match goes.get(p) {
            Some(Goes::End(i)) => *p = end(&kept, *i),
            Some(Goes::Joint(k)) => *p = stand_in(*k),
            None => {}
        };
        let one_piece = |a: &WirePoint, b: &WirePoint| a.wire == b.wire && in_run(&a.wire);
        let mut kinds: Vec<(String, Option<WireConstraintKind>)> = Vec::new();
        for c in &sk.wire_constraints {
            let mut kind = c.kind.clone();
            let keep = match &mut kind {
                // A piece's length, measured end to end, goes with the piece.
                WireConstraintKind::Distance { a, b, .. } | WireConstraintKind::AxisDistance { a, b, .. } if one_piece(a, b) => false,
                WireConstraintKind::Coincident { a, b }
                | WireConstraintKind::Distance { a, b, .. }
                | WireConstraintKind::AxisDistance { a, b, .. } => {
                    map_point(a);
                    map_point(b);
                    a != b
                }
                WireConstraintKind::Symmetric { a, b, .. } => {
                    map_point(a);
                    map_point(b);
                    true
                }
                // The middle of a piece, or of the line it was, goes with the piece, as its length does.
                WireConstraintKind::Midpoint { line, .. } if in_run(line) => false,
                WireConstraintKind::Midpoint { p, .. } => {
                    map_point(p);
                    true
                }
                WireConstraintKind::PointOnLine { p, line } => {
                    map_point(p);
                    if in_run(line) {
                        *line = kept.clone();
                    }
                    // A merged line's own end on it says nothing.
                    p.wire != *line
                }
                WireConstraintKind::Fix { p, .. }
                | WireConstraintKind::OnPlane { p, .. }
                | WireConstraintKind::PlaneDistance { p, .. }
                | WireConstraintKind::PointOnCurve { p, .. } => {
                    map_point(p);
                    true
                }
                // A curve tangent at a merged piece's end loses the end it was held at: dropped, as a
                // tangent at a piece is; tangent to a merged line, it is tangent to the line kept.
                WireConstraintKind::TangentCurve { curve, .. } | WireConstraintKind::TangentToPlane { curve, .. } if in_run(curve) => false,
                WireConstraintKind::TangentCurve { target, .. } => {
                    if in_run(target) {
                        *target = kept.clone();
                    }
                    true
                }
                WireConstraintKind::TangentToPlane { .. } => true,
                WireConstraintKind::AlongAxis { line, .. }
                | WireConstraintKind::ParallelToPlane { line, .. }
                | WireConstraintKind::PerpendicularToPlane { line, .. } => {
                    if in_run(line) {
                        *line = kept.clone();
                    }
                    true
                }
                WireConstraintKind::PlaneAngle { line, reversed, .. } => {
                    if flipped.contains(&line.as_str()) {
                        *reversed = !*reversed;
                    }
                    if in_run(line) {
                        *line = kept.clone();
                    }
                    true
                }
                WireConstraintKind::Angle { a, b, a_reversed, b_reversed, .. } => {
                    for (line, reversed) in [(&mut *a, &mut *a_reversed), (&mut *b, &mut *b_reversed)] {
                        if flipped.contains(&line.as_str()) {
                            *reversed = !*reversed;
                        }
                        if in_run(line) {
                            *line = kept.clone();
                        }
                    }
                    a != b
                }
                WireConstraintKind::Parallel { a, b } | WireConstraintKind::Perpendicular { a, b } | WireConstraintKind::Collinear { a, b } => {
                    for line in [&mut *a, &mut *b] {
                        if in_run(line) {
                            *line = kept.clone();
                        }
                    }
                    a != b
                }
                // An equal length measured a piece.
                WireConstraintKind::Equal { a, b, arcs: false } if in_run(a) || in_run(b) => false,
                WireConstraintKind::Equal { .. }
                | WireConstraintKind::Radius { .. }
                | WireConstraintKind::Diameter { .. }
                | WireConstraintKind::ArcLength { .. } => true,
                WireConstraintKind::Tangent { line, line_end, arc, .. } if in_run(line) => match goes.get(&end(line, *line_end)) {
                    Some(Goes::End(i)) => {
                        *line = kept.clone();
                        *line_end = *i;
                        true
                    }
                    _ => {
                        return Err(bad(format!("the arc `{arc}` is tangent to `{line}` where two of these lines meet: delete that tangency first")));
                    }
                },
                WireConstraintKind::Tangent { .. } => true,
            };
            // Both points held symmetric are one now, which its own mirror image keeps on the plane.
            if let WireConstraintKind::Symmetric { a, b, plane } = &kind
                && a == b
            {
                kind = WireConstraintKind::OnPlane { p: a.clone(), plane: plane.clone() };
            }
            kinds.push((c.id.clone(), keep.then_some(kind)));
        }
        // The joints something still names stay as 3D points on the merged line.
        let mut kept_points = Vec::new();
        let mut rename: HashMap<WirePoint, WirePoint> = HashMap::new();
        for (k, at) in joint_at.iter().enumerate() {
            let used = kinds.iter().any(|(_, kind)| kind.as_ref().is_some_and(|kind| kind.points().contains(&stand_in(k))));
            if used {
                let point = sk.add_drawn_wire_in(&[*at], space)?;
                rename.insert(stand_in(k), end(&point, 0));
                kept_points.push(point);
            }
        }
        let mut constraints = Vec::new();
        for (id, kind) in kinds {
            let Some(mut kind) = kind else { continue };
            let fix = |p: &mut WirePoint| {
                if let Some(to) = rename.get(p) {
                    *p = to.clone();
                }
            };
            match &mut kind {
                WireConstraintKind::Coincident { a, b }
                | WireConstraintKind::Distance { a, b, .. }
                | WireConstraintKind::AxisDistance { a, b, .. } => {
                    fix(a);
                    fix(b);
                }
                WireConstraintKind::PointOnLine { p, .. }
                | WireConstraintKind::Fix { p, .. }
                | WireConstraintKind::OnPlane { p, .. }
                | WireConstraintKind::PlaneDistance { p, .. }
                | WireConstraintKind::PointOnCurve { p, .. } => fix(p),
                _ => {}
            }
            if let Some(c) = sk.wire_constraints.iter().find(|c| c.id == id) {
                let mut c = c.clone();
                c.kind = kind;
                constraints.push(c);
            }
        }
        // What every piece said (each one along X) is now said of the merged line more than once.
        let mut once: Vec<crate::wire_solve::WireConstraint> = Vec::new();
        for c in constraints {
            if !once.iter().any(|o| o.kind.same_as(&c.kind)) {
                once.push(c);
            }
        }
        sk.wire_constraints = once;
        if let Some(w) = sk.wires.iter_mut().find(|w| w.id == kept) {
            w.fit = new_fit.to_vec();
            w.pts = drawn_polyline(&w.fit)?;
        }
        let removed: Vec<String> = run.iter().filter(|id| **id != kept).cloned().collect();
        sk.wires.retain(|w| !removed.contains(&w.id));
        for point in &kept_points {
            sk.add_wire_constraint(WireConstraintKind::PointOnLine { p: end(point, 0), line: kept.clone() })?;
        }
        sk.prune_wire_constraints();
        sk.validate_wires()?;
        *self = sk;
        Ok(DrawnMerge { line: kept, removed, kept_points })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn path(points: &[Vec3]) -> (Sketch, Vec<String>) {
        let mut sk = Sketch::new();
        let ids: Vec<String> = points.windows(2).map(|w| sk.add_drawn_wire(w).unwrap()).collect();
        sk.join_drawn_ends(&ids).unwrap();
        (sk, ids)
    }

    fn fit(sk: &Sketch, id: &str) -> Vec<Vec3> {
        sk.wires.iter().find(|w| w.id == id).unwrap().fit.clone()
    }

    /// Three pieces along a sloping line merge into the first, which runs the whole length in
    /// its own direction; the joints between the pieces go with nothing else naming them, and the
    /// line still joins the next line of the path at its far end.
    #[test]
    fn three_pieces_on_one_line_become_the_first() {
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(10.0, 20.0, 30.0), v(20.0, 40.0, 60.0), v(30.0, 60.0, 90.0), v(30.0, 60.0, 0.0)]);
        let done = sk.merge_drawn_lines(&ids[..3]).unwrap();
        assert_eq!(done.line, ids[0]);
        assert_eq!(done.removed, vec![ids[1].clone(), ids[2].clone()]);
        assert!(done.kept_points.is_empty());
        assert_eq!(fit(&sk, &ids[0]), vec![v(0.0, 0.0, 0.0), v(30.0, 60.0, 90.0)]);
        let joins_next = sk.wire_constraints.iter().any(|c| {
            matches!(&c.kind, WireConstraintKind::Coincident { a, b }
                if (a.wire == ids[0] && a.index == 1 && b.wire == ids[3] && b.index == 0) || (b.wire == ids[0] && b.index == 1 && a.wire == ids[3] && a.index == 0))
        });
        assert!(joins_next, "{:?}", sk.wire_constraints);
        assert!(sk.wire_constraints_hold(), "{:?}", sk.wire_constraints);
        sk.validate_wire_constraints().unwrap();
    }

    /// Pieces drawn either way, listed in any order, merge in the first one's direction.
    #[test]
    fn the_merged_line_keeps_the_first_lines_direction() {
        let mut sk = Sketch::new();
        let a = sk.add_drawn_wire(&[v(50.0, 0.0, 0.0), v(100.0, 0.0, 0.0)]).unwrap();
        let b = sk.add_drawn_wire(&[v(50.0, 0.0, 0.0), v(0.0, 0.0, 0.0)]).unwrap();
        let done = sk.merge_drawn_lines(&[b.clone(), a]).unwrap();
        assert_eq!(fit(&sk, &done.line), vec![v(100.0, 0.0, 0.0), v(0.0, 0.0, 0.0)]);
        assert_eq!(done.line, b);
    }

    /// A third line joined between two pieces keeps its end there, on a 3D point held on the
    /// merged line; the pieces' lengths go and their direction stays, said once.
    #[test]
    fn a_line_joined_between_pieces_stays_on_a_kept_point() {
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(40.0, 0.0, 0.0), v(100.0, 0.0, 0.0)]);
        let branch = sk.add_drawn_wire(&[v(40.0, 0.0, 0.0), v(40.0, 0.0, 50.0)]).unwrap();
        sk.join_drawn_ends(std::slice::from_ref(&branch)).unwrap();
        let end = |wire: &str, index: usize| WirePoint { wire: wire.to_string(), index };
        for id in &ids {
            sk.add_wire_constraint(WireConstraintKind::AlongAxis { line: id.clone(), axis: crate::Axis::X }).unwrap();
        }
        sk.add_wire_dimension(WireConstraintKind::Distance { a: end(&ids[0], 0), b: end(&ids[0], 1), value: 40.0 }, None, false).unwrap();
        let done = sk.merge_drawn_lines(&ids).unwrap();
        let [point] = done.kept_points.as_slice() else { panic!("{done:?}") };
        assert_eq!(fit(&sk, point), vec![v(40.0, 0.0, 0.0)]);
        let has = |f: &dyn Fn(&WireConstraintKind) -> bool| sk.wire_constraints.iter().filter(|c| f(&c.kind)).count();
        assert_eq!(has(&|k| matches!(k, WireConstraintKind::AlongAxis { line, .. } if *line == ids[0])), 1);
        assert_eq!(has(&|k| matches!(k, WireConstraintKind::Distance { .. })), 0);
        assert_eq!(has(&|k| matches!(k, WireConstraintKind::PointOnLine { p, line } if p.wire == *point && *line == ids[0])), 1);
        assert_eq!(
            has(
                &|k| matches!(k, WireConstraintKind::Coincident { a, b } if (a.wire == *point && b.wire == branch) || (b.wire == *point && a.wire == branch))
            ),
            1,
            "{:?}",
            sk.wire_constraints
        );
        assert!(sk.wire_constraints_hold(), "{:?}", sk.wire_constraints);
        sk.validate_wire_constraints().unwrap();
    }

    /// An angle measured along a piece drawn the other way is turned with it, so it still holds.
    #[test]
    fn an_angle_on_a_piece_drawn_the_other_way_still_holds() {
        let mut sk = Sketch::new();
        let a = sk.add_drawn_wire(&[v(0.0, 0.0, 0.0), v(50.0, 0.0, 0.0)]).unwrap();
        let b = sk.add_drawn_wire(&[v(100.0, 0.0, 0.0), v(50.0, 0.0, 0.0)]).unwrap();
        let other = sk.add_drawn_wire(&[v(0.0, 0.0, 0.0), v(30.0, 0.0, 30.0)]).unwrap();
        let angle = WireConstraintKind::Angle { a: b.clone(), b: other, a_reversed: false, b_reversed: false, value: 0.0 };
        let measured = sk.measure_wire_dimension(&angle).unwrap();
        let angle = match angle {
            WireConstraintKind::Angle { a, b, a_reversed, b_reversed, .. } => {
                WireConstraintKind::Angle { a, b, a_reversed, b_reversed, value: measured }
            }
            k => k,
        };
        sk.add_wire_dimension(angle, None, true).unwrap();
        sk.merge_drawn_lines(&[a, b]).unwrap();
        assert!(sk.wire_constraints_hold(), "{:?}", sk.wire_constraints);
    }

    /// What is not one straight run end to end is refused, and the sketch stays.
    #[test]
    fn what_is_not_one_run_is_refused_and_the_sketch_stays() {
        let refused = |sk: &mut Sketch, ids: &[String], why: &str| {
            let before = sk.clone();
            let e = sk.merge_drawn_lines(ids).unwrap_err().to_string();
            assert!(e.contains(why), "{e}");
            assert_eq!(*sk, before);
        };
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(50.0, 0.0, 0.0), v(50.0, 0.0, 40.0)]);
        refused(&mut sk, &ids, "don't lie on one straight line");
        refused(&mut sk, &ids[..1], "at least two lines");
        refused(&mut sk, &[ids[0].clone(), "nothing".into()], "not a drawn 3D line");
        let gap = sk.add_drawn_wire(&[v(60.0, 0.0, 0.0), v(90.0, 0.0, 0.0)]).unwrap();
        refused(&mut sk, &[ids[0].clone(), gap], "don't join end to end");
        let over = sk.add_drawn_wire(&[v(20.0, 0.0, 0.0), v(70.0, 0.0, 0.0)]).unwrap();
        refused(&mut sk, &[ids[0].clone(), over], "don't join end to end");
        let arc = sk.add_drawn_arc_in(&[v(0.0, 0.0, 0.0), v(-10.0, 0.0, 10.0), v(0.0, 0.0, 20.0)], crate::WireSpace::World).unwrap();
        refused(&mut sk, &[ids[0].clone(), arc], "not a drawn 3D line");
    }
}
