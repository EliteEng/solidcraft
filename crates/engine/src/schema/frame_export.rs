//! Contracts for the commands in `cmd/frame_export.rs`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::types::Point3;

/// Save one straight frame member as a STEP file for a tube laser or a beam line: its solid alone,
/// lying along +X from x = 0, its section's x and y along Y and Z. It goes to the file `path`, or,
/// without it, as text in the reply. The design is not changed.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ExportMemberStepParams {
    /// The member's body, by name.
    pub body: String,
    /// The file to write. Default (also when blank): none, and the STEP text is returned.
    #[serde(default)]
    pub path: Option<String>,
}

/// Save one straight frame member as a DXF of its four sides at real size, in mm: top, front, bottom
/// and back, one below the other, each the one above it rolled a quarter turn, with the length
/// along X from x = 0 so its cuts and holes line up. They are drawn from the member's exact edges
/// as lines, arcs and circles. The drawing goes to the file `path`, or, without it, as text in the
/// reply. The design is not changed.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct ExportMemberDxfParams {
    /// The member's body, by name.
    pub body: String,
    /// A point on the flat side the top view looks at, in mm. Default: the side its section's y
    /// points out of.
    #[serde(default)]
    pub top: Option<Point3>,
    /// Also draw the hidden edges, dashed on layer HIDDEN. Default: false.
    #[serde(default)]
    pub hidden: Option<bool>,
    /// The file to write. Default (also when blank): none, and the DXF text is returned.
    #[serde(default)]
    pub path: Option<String>,
}

/// Where a member's file went.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum MemberFile {
    /// With a `path`: the file was written.
    Written {
        /// The file written, as given.
        path: String,
    },
    /// Without one: its text.
    Text {
        /// The file's text.
        text: String,
    },
}

/// What `frame.export_member_step` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberStepResult {
    #[serde(flatten)]
    pub file: MemberFile,
    /// How long the member is along X, in mm.
    pub length: f64,
    /// With Certify Geometry on: what could not be proved about the member's faces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// One view of a member's DXF.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberView {
    /// `top`, `front`, `bottom` or `back`.
    pub view: String,
    /// Its size in the drawing, in mm.
    pub width: f64,
    pub height: f64,
    /// Its lower left corner in the drawing, in mm.
    pub at: [f64; 2],
}

/// What `frame.export_member_dxf` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MemberDxfResult {
    #[serde(flatten)]
    pub file: MemberFile,
    /// How long the member is along X, in mm.
    pub length: f64,
    /// The views, top first.
    pub views: Vec<MemberView>,
    /// Pieces of edges that may be hidden, drawn on layer UNCERTAIN.
    #[serde(default, skip_serializing_if = "none")]
    pub uncertain: usize,
    /// With Certify Geometry on: what could not be proved about the member's faces.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

fn none(count: &usize) -> bool {
    *count == 0
}
