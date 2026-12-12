//! Sketch Chamfer on two drawn 3D lines: the corner where they meet is cut by a drawn 3D line,
//! for the bevelled corners of a frame or a mitred bend in a 3D path.
//!
//! Each line is shortened by its distance from the corner and joined to an end of the new line.
//! The sharp corner stays as a 3D point on both lines, as the planar chamfer keeps it, so the
//! caller can dimension each distance from it and the cut follows the lines when the 3D
//! constraints are solved.

use cad_geom::det::DetMath;
use solidcraft_geom::prelude::*;

use crate::model::{Result, Sketch, SketchError};
use crate::wire_fillet::CornerFinish;
use crate::wire_solve::{ACCEPT, WireConstraintKind, WirePoint};

/// How far along the second line a 3D chamfer cuts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrawnChamferSecond {
    /// As far as along the first line.
    Equal,
    /// This far (mm) along the second line.
    Distance(f64),
    /// Where the cut meets the first line at this angle (radians), measured inside the corner
    /// between the first line and the cut.
    Angle(f64),
}

/// What [`Sketch::chamfer_drawn_lines`] made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawnChamfer {
    /// The line that cuts the corner, from the first line to the second.
    pub line: String,
    /// The Coincident constraints that join each shortened line to an end of the cut.
    pub joints: Vec<String>,
    /// The 3D point kept at the sharp corner, on both lines.
    pub corner: String,
    /// The constraints that now hold that point instead of a line's end.
    pub moved: Vec<String>,
    /// The distance cut off the first line and off the second (mm).
    pub distances: [f64; 2],
    /// The Angle (value set) that holds the angle of a [`DrawnChamferSecond::Angle`] cut, for the
    /// caller to add as a dimension.
    pub angle: Option<WireConstraintKind>,
}

impl Sketch {
    /// Cut the corner where the drawn 3D lines `a` and `b` share an end point: `a` is shortened
    /// by `distance` (mm), `b` by the length `second` gives, and a new drawn 3D line joins their
    /// new ends. The sharp corner stays as a 3D point on both lines, which takes what held the
    /// corner. The distances (or the angle) are the caller's to dimension. Refused, with the
    /// reason and with the sketch as it was, where there is no such corner or the cut does not
    /// fit.
    pub fn chamfer_drawn_lines(&mut self, a: &str, b: &str, distance: f64, second: DrawnChamferSecond) -> Result<DrawnChamfer> {
        let bad = |m: String| SketchError::Invalid(m);
        let c = self.drawn_corner(a, b, CornerFinish::Cut)?;
        if !(distance.is_finite() && distance > 0.0) {
            return Err(bad("the distance must be positive".into()));
        }
        let (Some(u), Some(v)) = ((c.far_a - c.corner).normalized(), (c.far_b - c.corner).normalized()) else {
            return Err(bad("a 3D line of no length has no corner to cut".into()));
        };
        let corner_angle = u.cross(v).len().det_atan2(u.dot(v));
        if corner_angle < 2e-6 {
            return Err(bad("the lines lie on each other: there is no corner to cut".into()));
        }
        if corner_angle > std::f64::consts::PI - 2e-6 {
            return Err(bad("the lines continue each other in one straight line: there is no corner to cut".into()));
        }
        let (second_distance, angle) = match second {
            DrawnChamferSecond::Equal => (distance, None),
            DrawnChamferSecond::Distance(d) => {
                if !(d.is_finite() && d > 0.0) {
                    return Err(bad("the second distance must be positive".into()));
                }
                (d, None)
            }
            DrawnChamferSecond::Angle(angle) => {
                // Triangle corner, on_a, on_b: the angle is at on_a.
                let opposite = std::f64::consts::PI - angle - corner_angle;
                if !(angle.is_finite() && angle > 1e-6 && opposite > 1e-6) {
                    return Err(bad("that angle does not meet the other line".into()));
                }
                (distance * angle.det_sin() / opposite.det_sin(), Some(angle))
            }
        };
        for (id, far, d) in [(a, c.far_a, distance), (b, c.far_b, second_distance)] {
            let length = c.corner.dist(far);
            if d >= length - 1e-7 * (1.0 + length) {
                return Err(bad(format!(
                    "the chamfer is too large for that corner (it needs {d:.3} mm of `{id}`, and must leave some of it, which is {length:.3} mm long)"
                )));
            }
        }
        let (on_a, on_b) = (c.corner + u * distance, c.corner + v * second_distance);
        // Built on a copy, so a step that fails leaves the sketch as it was.
        let mut sk = self.clone();
        let line = sk.add_drawn_wire_in(&[on_a, on_b], c.space)?;
        let (corner, moved) = sk.shorten_at_drawn_corner(a, b, &c, on_a, on_b, true)?;
        let corner = corner.ok_or_else(|| bad("the sharp corner was not kept".into()))?;
        let end = |wire: &str, index: usize| WirePoint { wire: wire.to_string(), index };
        let joints = vec![
            sk.add_wire_constraint(WireConstraintKind::Coincident { a: end(a, c.ia), b: end(&line, 0) })?,
            sk.add_wire_constraint(WireConstraintKind::Coincident { a: end(b, c.ib), b: end(&line, 1) })?,
        ];
        // The first line's direction toward the corner, and the cut's from the first line on.
        let angle =
            angle.map(|value| WireConstraintKind::Angle { a: a.to_string(), b: line.clone(), a_reversed: c.ia == 0, b_reversed: false, value });
        let holding = sk.wire_constraints_holding();
        let held = |kind: &WireConstraintKind| sk.measure_wire_dimension(kind);
        let measured_angle = angle.as_ref().map(held);
        let angle_holds = match (&angle, measured_angle) {
            (Some(WireConstraintKind::Angle { value, .. }), Some(Some(m))) => (m - value).abs() <= 1e-7,
            (None, _) => true,
            _ => false,
        };
        if joints.iter().any(|j| !holding.contains(j)) || !angle_holds || (on_a.dist(on_b) <= ACCEPT) {
            return Err(bad("the lines are too nearly in one straight line there for a chamfer of that size".into()));
        }
        *self = sk;
        Ok(DrawnChamfer { line, joints, corner, moved, distances: [distance, second_distance], angle })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solidcraft_kernel::api::record::Vec3;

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

    /// A square corner cut 20 mm back on each line: the lines end at (80, 0, 0) and (100, 0, 20),
    /// a line of 20√2 joins them, the sharp corner stays at (100, 0, 0) on both lines, and every
    /// constraint holds as built, so a solve moves nothing.
    #[test]
    fn a_square_corner_is_cut_by_a_line_and_the_corner_is_kept() {
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(100.0, 0.0, 0.0), v(100.0, 0.0, 80.0)]);
        let done = sk.chamfer_drawn_lines(&ids[0], &ids[1], 20.0, DrawnChamferSecond::Equal).unwrap();
        assert_eq!(fit(&sk, &ids[0])[1], v(80.0, 0.0, 0.0));
        assert!(fit(&sk, &ids[1])[0].dist(v(100.0, 0.0, 20.0)) < 1e-9);
        let cut = fit(&sk, &done.line);
        assert!((cut[0].dist(cut[1]) - 20.0 * 2f64.sqrt()).abs() < 1e-9);
        assert_eq!(fit(&sk, &done.corner), vec![v(100.0, 0.0, 0.0)]);
        assert_eq!(done.distances, [20.0, 20.0]);
        assert!(sk.wire_constraints_hold(), "{:?}", sk.wire_constraints);
        sk.validate_wires().unwrap();
        sk.validate_wire_constraints().unwrap();
        let before = sk.clone();
        assert!(sk.solve_wires(None).ok);
        assert_eq!(sk.wires, before.wires, "a solve moves nothing");
    }

    /// Two distances, either way the lines were drawn: 30 mm off the first, 10 mm off the second.
    #[test]
    fn two_distances_cut_each_line_by_its_own_length() {
        let (corner, p, q) = (v(60.0, 0.0, 0.0), v(0.0, 0.0, 0.0), v(60.0, 40.0, 30.0));
        for (first, second) in [([p, corner], [corner, q]), ([corner, p], [q, corner])] {
            let mut sk = Sketch::new();
            let (a, b) = (sk.add_drawn_wire(&first).unwrap(), sk.add_drawn_wire(&second).unwrap());
            let done = sk.chamfer_drawn_lines(&a, &b, 30.0, DrawnChamferSecond::Distance(10.0)).unwrap();
            let cut = fit(&sk, &done.line);
            assert!(cut[0].dist(v(30.0, 0.0, 0.0)) < 1e-9, "{cut:?}");
            assert!(cut[1].dist(v(60.0, 8.0, 6.0)) < 1e-9, "{cut:?}");
            assert!(sk.wire_constraints_hold(), "{:?}", sk.wire_constraints);
        }
    }

    /// A distance and an angle: at a square corner, 20 mm at 30° reaches 20·tan 30° along the
    /// other line, and the Angle it gives measures 30° as built.
    #[test]
    fn a_distance_and_angle_reach_the_other_line_where_the_angle_says() {
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(100.0, 0.0, 0.0), v(100.0, 0.0, 80.0)]);
        let angle = 30f64.to_radians();
        let done = sk.chamfer_drawn_lines(&ids[0], &ids[1], 20.0, DrawnChamferSecond::Angle(angle)).unwrap();
        assert!((done.distances[1] - 20.0 * angle.det_tan()).abs() < 1e-9, "{:?}", done.distances);
        let kind = done.angle.clone().unwrap();
        assert!((sk.measure_wire_dimension(&kind).unwrap() - angle).abs() < 1e-9);
        // Drawn the other way round, the angle still measures inside the corner.
        let (mut sk, ids) = path(&[v(100.0, 0.0, 80.0), v(100.0, 0.0, 0.0), v(0.0, 0.0, 0.0)]);
        let done = sk.chamfer_drawn_lines(&ids[1], &ids[0], 20.0, DrawnChamferSecond::Angle(angle)).unwrap();
        assert!((sk.measure_wire_dimension(&done.angle.unwrap()).unwrap() - angle).abs() < 1e-9);
    }

    /// What held the corner holds the kept point: a third line joined there ends on it.
    #[test]
    fn a_third_line_at_the_corner_ends_on_the_kept_point() {
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(100.0, 0.0, 0.0), v(100.0, 0.0, 80.0)]);
        let third = sk.add_drawn_wire(&[v(100.0, 0.0, 0.0), v(100.0, 50.0, 0.0)]).unwrap();
        sk.join_drawn_ends(std::slice::from_ref(&third)).unwrap();
        let done = sk.chamfer_drawn_lines(&ids[0], &ids[1], 10.0, DrawnChamferSecond::Equal).unwrap();
        let at = WirePoint { wire: done.corner.clone(), index: 0 };
        let third_start = WirePoint { wire: third.clone(), index: 0 };
        assert!(
            sk.wire_constraints.iter().any(
                |c| matches!(&c.kind, WireConstraintKind::Coincident { a, b } if (*a == at && *b == third_start) || (*b == at && *a == third_start))
            ),
            "{:?}",
            sk.wire_constraints
        );
        assert!(!done.moved.is_empty());
        assert!(sk.wire_constraints_hold(), "{:?}", sk.wire_constraints);
    }

    /// No corner, no fit: refused with the reason, and the sketch is as it was.
    #[test]
    fn what_cannot_be_cut_is_refused_and_the_sketch_stays() {
        let refused = |sk: &mut Sketch, a: &str, b: &str, d: f64, second: DrawnChamferSecond, why: &str| {
            let before = sk.clone();
            let e = sk.chamfer_drawn_lines(a, b, d, second).unwrap_err().to_string();
            assert!(e.contains(why), "{e}");
            assert_eq!(*sk, before);
        };
        let eq = DrawnChamferSecond::Equal;
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(100.0, 0.0, 0.0), v(100.0, 0.0, 80.0)]);
        refused(&mut sk, &ids[0], &ids[0], 5.0, eq, "two different 3D lines");
        refused(&mut sk, &ids[0], "nothing", 5.0, eq, "two drawn 3D lines");
        refused(&mut sk, &ids[0], &ids[1], 80.0, eq, "too large for that corner");
        refused(&mut sk, &ids[0], &ids[1], 5.0, DrawnChamferSecond::Distance(90.0), "too large for that corner");
        for d in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            refused(&mut sk, &ids[0], &ids[1], d, eq, "distance must be positive");
            refused(&mut sk, &ids[0], &ids[1], 5.0, DrawnChamferSecond::Distance(d), "second distance must be positive");
        }
        for angle in [0.0, -0.5, std::f64::consts::FRAC_PI_2, 3.0, f64::NAN] {
            refused(&mut sk, &ids[0], &ids[1], 5.0, DrawnChamferSecond::Angle(angle), "does not meet the other line");
        }
        let apart = sk.add_drawn_wire(&[v(0.0, 50.0, 0.0), v(0.0, 50.0, 40.0)]).unwrap();
        refused(&mut sk, &ids[0], &apart, 5.0, eq, "a chamfer cuts the corner where two 3D lines meet");
        let equal = sk.add_wire_constraint(WireConstraintKind::Equal { a: ids[1].clone(), b: apart.clone(), arcs: false }).unwrap();
        refused(&mut sk, &ids[0], &ids[1], 5.0, eq, &format!("held equal in length to `{apart}` by `{equal}`, and a chamfer shortens it"));
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(10.0, 0.0, 5.0), v(20.0, 0.0, 10.0)]);
        refused(&mut sk, &ids[0], &ids[1], 2.0, eq, "one straight line");
        let (mut sk, ids) = path(&[v(0.0, 0.0, 0.0), v(10.0, 0.0, 5.0), v(4.0, 0.0, 2.0)]);
        refused(&mut sk, &ids[0], &ids[1], 2.0, eq, "lie on each other");
    }
}
