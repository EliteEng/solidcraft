//! A drawing's balloons on paper (#3874): one group for each balloon, a circle round its number
//! at its place, with a leader from where its arrow ends now to the circle's rim, ending as its
//! sheet's dimensions end. Its number is set in the drawing's lettering by the dimension's text rule
//! ([`Text::set`]), at a dimension's cap height. The circle is [`RADIUS_MM`] in radius, or more when
//! its number needs it, a gap clear of the number's corners. A cut list's balloon is a hexagon as wide
//! across its flats as that circle, so it is told from a parts list's on the same sheet.
//!
//! A lost balloon keeps its circle and number where they are, with no leader, as a lost note keeps
//! its text. One with no row to read keeps an empty circle. A balloon is centred on its view, as the
//! view's lines are, and the scene moves it to the view's centre.

use cad_geom::annotation::{hexagon, hexagon_reach};
use cad_values::Seg2;
use solidcraft_doc::drawing::balloon::Balloon;
use solidcraft_geom::paper::annotate::{EndStyle, Leader};
use solidcraft_geom::paper::{Group, Item, ObjectKind};
use solidcraft_geom::prelude::*;
use solidcraft_kernel::api::record::{Loop2, Vec2};
use solidcraft_sketch::{PaperFonts, TextStyle};

use crate::drawing_dimension_paper::{GAP_MM, Layout, LineRole, OnPaper, TEXT_MM, Text, placed, terminator, text_box};

/// A balloon's radius, or more when its number needs it.
const RADIUS_MM: f64 = 5.0;

/// A balloon's outline: a parts list's, or a cut list's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outline {
    Circle,
    Hexagon,
}

impl Outline {
    /// Its path round `centre`, `radius` from it (to a hexagon's flats).
    fn path(self, centre: Vec2, radius: f64) -> Vec<Seg2> {
        match self {
            Outline::Circle => Loop2::circle(centre, radius).segs,
            Outline::Hexagon => {
                let corners = hexagon(centre, radius);
                corners.iter().zip(corners.iter().cycle().skip(1)).map(|(a, b)| Seg2::Line { a: *a, b: *b }).collect()
            }
        }
    }

    /// How far from its centre its rim is along unit direction `dir`.
    fn reach(self, dir: Vec2, radius: f64) -> f64 {
        match self {
            Outline::Circle => radius,
            Outline::Hexagon => hexagon_reach(dir, radius),
        }
    }
}

/// `balloon`, its outline `outline`, showing `item` (none when it has no row to read), at its place from its view's centre,
/// in lines `line_mm` wide and its number `cap_mm` high, its leader ending at `tip` when its edge
/// was found: its group.
pub fn balloon_group(
    balloon: &Balloon,
    outline: Outline,
    item: Option<&str>,
    tip: Option<Vec2>,
    line_mm: f64,
    style: EndStyle,
    lettering: &PaperFonts,
    cap_mm: f64,
) -> OnPaper {
    let centre = Vec2::new(balloon.at[0], balloon.at[1]);
    let text = Text::set(item, cap_mm, lettering, &TextStyle::default());
    // Round the number's corners, a gap clear of them.
    let radius = RADIUS_MM.max(text.half.len() + GAP_MM);
    let mut items = vec![Item::Stroke { path: outline.path(centre, radius), closed: true, width_mm: line_mm, pattern: None }];
    let mut why = text.why;
    // Its box is the square round its circle, which holds its number: what a centre style that
    // breaks at text keeps its centre lines out of.
    let mut layout = Layout { text_boxes: vec![text_box(centre, Vec2::X, Vec2::new(radius, radius))], ..Layout::default() };
    if let Some(tip) = tip {
        match leader(tip, centre, outline, radius, line_mm, style) {
            Some((leader_items, rim, dir)) => {
                items.extend(leader_items);
                layout.lines.push((LineRole::Leader, vec![tip, rim]));
                layout.arrows.push((tip, dir));
            }
            None => why = why.or_else(|| Some("its arrow ends too near its circle to draw".to_string())),
        }
    }
    items.extend(placed(text.runs, text.half, cap_mm, centre, Vec2::X));
    let group = Group { object: balloon.id, kind: ObjectKind::Balloon, items };
    OnPaper { group, fonts: text.fonts, why, pending: text.pending, layout }
}

/// The leader from `tip` to the rim of `outline`, `radius` round `centre`, along the line to the
/// centre. None when `tip` is inside it or nearer its rim than an arrowhead.
fn leader(tip: Vec2, centre: Vec2, outline: Outline, radius: f64, line_mm: f64, style: EndStyle) -> Option<(Vec<Item>, Vec2, Vec2)> {
    let dir = (tip - centre).normalized()?;
    let reach = outline.reach(dir, radius);
    if tip.dist(centre) <= reach {
        return None;
    }
    let rim = centre + dir * reach;
    let items = Leader { points: vec![tip, rim], landing_mm: None, terminator: terminator(style, line_mm), width_mm: line_mm }.items().ok()?;
    Some((items, rim, dir))
}

#[cfg(test)]
#[path = "drawing_balloon_paper_tests.rs"]
mod tests;
