//! The design's profile library (#4003): `frame.library.list`, `.add`, `.edit`, `.remove` and
//! `.replace` keep the named frame profiles members are made from, `.import` and `.export` move them
//! through library files (`solidcraft-frame-profiles/1`), and `frame.profile.points` lists a
//! profile's placement points. A member made from a library profile (`frame.member` with
//! `library`) follows every edit to it.
//!
//! The personal library (`frame.personal.*`) is the app's: library files in your profile folders,
//! whose subfolders are the categories (in the browser, kept with the preferences), offered in
//! every design. The engine holds no preferences and no folders, so those commands only check their
//! parameters and build what they are given (a design's entry, a library file, a sketch's section);
//! the desktop and web apps act on the reply (`frame_personal` in the UI crate). Run without an app,
//! they change nothing.

use serde_json::{Value, json};
use solidcraft_doc::FeatureKind;
use solidcraft_doc::expr::Kind;
use solidcraft_doc::frame::{self, MemberProfile, ProfileSpec};
use solidcraft_doc::frame_library::{self as library, LibraryFile, LibraryProfile, LibrarySection, MAX_LIBRARY_PROFILES, NamedPoint};
use solidcraft_doc::library_origin::LibraryOrigin;
use solidcraft_io::catalog::Definition;

use super::CommandSpec;
use crate::params::bad;
use crate::schema::frame::ProfileOut;
use crate::schema::frame_library::{
    EntryJson, ImportedOut, LibraryAddParams, LibraryEditParams, LibraryEntryOut, LibraryEntryResult, LibraryExportParams, LibraryExportResult,
    LibraryFeatureError, LibraryFileJson, LibraryImportParams, LibraryImportResult, LibraryListParams, LibraryListResult, LibraryRemoveParams,
    LibraryRemoveResult, LibraryReplaceParams, LibraryReplaceResult, PersonalAddParams, PersonalExportParams, PersonalFoldersParams,
    PersonalFoldersResult, PersonalListParams, PersonalProfilesResult, PersonalRemoveParams, PersonalRemoveResult, PersonalSaveParams, PointOut,
    PointParam, ProfilePointsParams, ProfilePointsResult, SectionOut, typed,
};
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Session};

#[cfg(test)]
#[path = "frame_library_tests.rs"]
mod tests;

const LIST_CONTRACT: TypedContract<LibraryListParams> = TypedContract::new();
const ADD_CONTRACT: TypedContract<LibraryAddParams> = TypedContract::new();
const EDIT_CONTRACT: TypedContract<LibraryEditParams> = TypedContract::new();
const REMOVE_CONTRACT: TypedContract<LibraryRemoveParams> = TypedContract::new();
const REPLACE_CONTRACT: TypedContract<LibraryReplaceParams> = TypedContract::new();
const POINTS_CONTRACT: TypedContract<ProfilePointsParams> = TypedContract::new();
const IMPORT_CONTRACT: TypedContract<LibraryImportParams> = TypedContract::new();
const EXPORT_CONTRACT: TypedContract<LibraryExportParams> = TypedContract::new();
const PERSONAL_LIST_CONTRACT: TypedContract<PersonalListParams> = TypedContract::new();
const PERSONAL_ADD_CONTRACT: TypedContract<PersonalAddParams> = TypedContract::new();
const PERSONAL_REMOVE_CONTRACT: TypedContract<PersonalRemoveParams> = TypedContract::new();
const PERSONAL_EXPORT_CONTRACT: TypedContract<PersonalExportParams> = TypedContract::new();
const PERSONAL_SAVE_CONTRACT: TypedContract<PersonalSaveParams> = TypedContract::new();
const PERSONAL_FOLDERS_CONTRACT: TypedContract<PersonalFoldersParams> = TypedContract::new();

/// The keys add and edit share, as their parameter docs list them.
macro_rules! entry_doc {
    () => {
        "category?: [levels, outermost first, at most 3]; profile?: a built-in profile ({kind, …dimensions}: numbers in the design's units or length expressions) | profile_sketch?: a sketch whose section (its material, or `profiles` picked as solid.extrude takes them) is copied into the entry; points?: [{name, at: [x, y] mm} | {name, sketch_point: id with profile_sketch}] (placement points it names, beyond those every profile has and those its kind generates); default_point?: the placement point members sit on unless they name another (\"\" clears); material?, description?, stock_length? (a length expression; \"\" clears each)"
    };
}

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("frame.library.list", "List Library Profiles", crate::checked!("frame.library.list", list))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&LIST_CONTRACT)
        .output(output_schema_for::<LibraryListResult>)
        .params("Returns profiles: [{id, name, category, section, profile (built-in, in mm), points (every placement point: [{name, at}]), named_points, default_point, material, description, stock_length, stock_length_mm, area, used_by (features), error}]: the design's profile library"),
    CommandSpec::new("frame.library.add", "Add Library Profile", crate::checked!("frame.library.add", add))
        .icon("library")
        .contract(&ADD_CONTRACT)
        .output(output_schema_for::<LibraryEntryResult>)
        .params(concat!(
            "name (unique in the library ignoring case); ",
            entry_doc!(),
            ". One of profile and profile_sketch. Returns the profile as frame.library.list lists it; members use it by id (frame.member library)"
        )),
    CommandSpec::new("frame.library.edit", "Edit Library Profile", crate::checked!("frame.library.edit", edit))
        .icon("library")
        .contract(&EDIT_CONTRACT)
        .output(output_schema_for::<LibraryEntryResult>)
        .params(concat!(
            "id (its id or name); name? (a new name); ",
            entry_doc!(),
            ". Keys left out keep their values; every member made from it is rebuilt. Returns the profile and the features that failed to rebuild"
        )),
    CommandSpec::new("frame.library.remove", "Remove Library Profile", crate::checked!("frame.library.remove", remove))
        .icon("library")
        .contract(&REMOVE_CONTRACT)
        .output(output_schema_for::<LibraryRemoveResult>)
        .params("id (its id or name). Refused while members are made from it: frame.library.replace moves them to another profile first"),
    CommandSpec::new("frame.library.replace", "Replace Library Profile", crate::checked!("frame.library.replace", replace))
        .icon("library")
        .contract(&REPLACE_CONTRACT)
        .output(output_schema_for::<LibraryReplaceResult>)
        .params("from, to (library profiles, by id or name): every member made from `from` is made from `to` instead. Returns the features moved"),
    CommandSpec::new("frame.profile.points", "Profile Placement Points", crate::checked!("frame.profile.points", points))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&POINTS_CONTRACT)
        .output(output_schema_for::<ProfilePointsResult>)
        .params("profile: a built-in profile | library: a library profile's id or name, or a library entry's id, one of them. Returns points: [{name, at: [x, y] mm}]: every placement point, those every profile has (origin, center, centroid, the corners and edge middles of its bounding box), then those its kind generates (an angle's heel, heel_inside, toe_x…), then those a library profile names"),
    CommandSpec::new("frame.library.import", "Import Library Profiles", crate::checked!("frame.library.import", import))
        .icon("import")
        .contract(&IMPORT_CONTRACT)
        .output(output_schema_for::<LibraryImportResult>)
        .params("path: a library file | library: the library itself ({format: \"solidcraft-frame-profiles/1\", profiles: [...]}), one of them; names?: [only these profiles]. Adds its profiles to the design's library: a profile the library has already (the same apart from its id) is reused, a name it has for another profile takes ` (2)`…. Returns profiles: [{from, id, name, reused}]"),
    CommandSpec::new("frame.library.export", "Export Library Profiles", crate::checked!("frame.library.export", export))
        .icon("export")
        .noundo()
        .doc_only()
        .contract(&EXPORT_CONTRACT)
        .output(output_schema_for::<LibraryExportResult>)
        .params("ids?: [profiles by id or name; default all], path?: file → library (a `solidcraft-frame-profiles/1` file), written to `path` when given; never opens a dialog. Expressions that read the design's parameters are written as their values"),
    CommandSpec::new("frame.personal.list", "Personal Library Profiles", crate::checked!("frame.personal.list", personal_list))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&PERSONAL_LIST_CONTRACT)
        .output(output_schema_for::<PersonalProfilesResult>)
        .params("refresh?: bool (read the folders again first). Returns profiles: [entries as saved, each with folder and file]: the personal library, the library files in your profile folders (their subfolders are the categories), offered in every design (empty without an app); folders: [{path, writable, profiles, error?}]; skipped: [{path, reason}] (files not read). frame.member takes an entry as `library`, adding it to the design's library"),
    CommandSpec::new("frame.personal.add", "Add to Personal Library", crate::checked!("frame.personal.add", personal_add))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&PERSONAL_ADD_CONTRACT)
        .output(output_schema_for::<PersonalProfilesResult>)
        .params("id: a profile of the design's library | path: a library file | library: the library itself, one of them; replace?: bool (default false: a personal profile of the same name is refused); folder?: a profile folder (path or number from 1; default the first you can write to). Each profile is written as a file of its own in the subfolders its category names. Returns profiles: [the entries added]; expressions that read the design's parameters are kept as their values"),
    CommandSpec::new("frame.personal.remove", "Remove from Personal Library", crate::checked!("frame.personal.remove", personal_remove))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&PERSONAL_REMOVE_CONTRACT)
        .output(output_schema_for::<PersonalRemoveResult>)
        .params("name → removed: its file is deleted (refused in a folder you can't write to); designs that use the profile keep their own copy"),
    CommandSpec::new("frame.personal.export", "Export Personal Library", crate::checked!("frame.personal.export", personal_export))
        .icon("export")
        .noundo()
        .doc_only()
        .contract(&PERSONAL_EXPORT_CONTRACT)
        .output(output_schema_for::<LibraryExportResult>)
        .params("names?: [personal profiles; default all], path?: file → library (a `solidcraft-frame-profiles/1` file), written to `path` when given; never opens a dialog"),
    CommandSpec::new("frame.personal.save", "Save as Weldment Profile", crate::checked!("frame.personal.save", personal_save))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&PERSONAL_SAVE_CONTRACT)
        .output(output_schema_for::<PersonalProfilesResult>)
        .params(concat!(
            "name (unique in your personal library ignoring case); folder?: a profile folder (path or number from 1; default the first you can write to); replace?: bool; ",
            entry_doc!(),
            ". One of profile and profile_sketch; category names the subfolders the file goes in. The design doesn't change. Returns profiles: [the entry saved, with folder and file]"
        )),
    CommandSpec::new("frame.personal.folders", "Profile Folders", crate::checked!("frame.personal.folders", personal_folders))
        .icon("library")
        .noundo()
        .doc_only()
        .contract(&PERSONAL_FOLDERS_CONTRACT)
        .output(output_schema_for::<PersonalFoldersResult>)
        .params("folders?: [paths, in order; empty: the default folder in SolidCraft's data folder] sets them. Returns folders: [{path, writable, profiles, error?}]. Each folder's subfolders, up to three levels, are the categories its profiles are filed under; where two folders have a profile of the same name, the earlier one's is offered"),
];

fn reply(cmd: &str, r: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(r).map_err(|e| bad(cmd, e.to_string()))
}

/// A stored length expression worked out in this design.
fn length(s: &Session, e: &str) -> std::result::Result<f64, String> {
    value(s, e, Kind::Length)
}

/// A stored expression's value in this design. A bare number is in mm: one given to a command gets
/// the design's unit written in before it is stored ([`in_design_units`]), and a library's has none.
fn value(s: &Session, e: &str, kind: Kind) -> std::result::Result<f64, String> {
    let doc = &s.doc;
    doc.eval(e, kind).map_err(|err| err.to_string())
}

fn point_out(points: &[(String, solidcraft_kernel::api::Vec2)]) -> Vec<PointOut> {
    points.iter().map(|(name, at)| PointOut { name: name.clone(), at: [at.x, at.y] }).collect()
}

/// An entry as the commands report it, worked out in this design.
fn entry_out(s: &Session, e: &LibraryProfile) -> LibraryEntryOut {
    let resolved = e.resolve(|label, ex, kind| value(s, ex, kind).map_err(|err| solidcraft_doc::DocError::Invalid(format!("`{label}`: {err}"))));
    let used_by = s.doc.features_using_library_profile(&e.id).into_iter().filter_map(|id| s.doc.feature(id).map(|f| f.name.clone())).collect();
    let (points, profile, area, error) = match &resolved {
        Ok(r) => (
            point_out(&r.points),
            r.builtin.as_ref().map(|p| ProfileOut(p.filled())),
            Some(r.regions.iter().map(|g| frame::section(g).area).sum()),
            None,
        ),
        Err(err) => (Vec::new(), None, None, Some(err.to_string())),
    };
    LibraryEntryOut {
        id: e.id.clone(),
        name: e.name.clone(),
        category: e.category.clone(),
        section: SectionOut(serde_json::to_value(&e.section).unwrap_or(Value::Null)),
        profile,
        points,
        named_points: e.points.iter().map(|p| PointOut { name: p.name.clone(), at: p.at }).collect(),
        default_point: e.default_point.clone(),
        material: e.material.clone(),
        description: e.description.clone(),
        stock_length: e.stock_length.as_ref().map(|x| x.to_string()),
        stock_length_mm: e.stock_length.as_ref().and_then(|x| length(s, x).ok()),
        area,
        used_by,
        error,
    }
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.list";
    let _: LibraryListParams = typed(cmd, p)?;
    let profiles = s.doc.frame_profiles.iter().map(|e| entry_out(s, e)).collect();
    reply(cmd, LibraryListResult { profiles, param_warnings: Vec::new() })
}

/// The library entry `key` names, by id or name.
fn find(s: &Session, cmd: &str, key: &str) -> Result<LibraryProfile> {
    library::find(&s.doc.frame_profiles, key).cloned().ok_or_else(|| {
        let names: Vec<&str> = s.doc.frame_profiles.iter().map(|p| p.name.as_str()).collect();
        if names.is_empty() {
            bad(cmd, format!("no library profile `{key}`: the library is empty (frame.library.add adds one)"))
        } else {
            bad(cmd, format!("no library profile `{key}` (the library has {})", names.join(", ")))
        }
    })
}

/// `spec` as given to a command: a bare length in it is in the design's units, so it gets that unit.
fn in_design_units(s: &Session, spec: &ProfileSpec) -> ProfileSpec {
    let mut spec = spec.clone();
    for (name, e) in &mut spec.dims {
        *e = solidcraft_doc::Expr::new(s.doc.with_design_unit(e, frame::dimension_kind(name)));
    }
    spec
}

/// Optional text: `None` keeps the value, empty text clears it, other text is trimmed.
fn text(v: &Option<String>) -> Option<Option<String>> {
    v.as_ref().map(|t| Some(t.trim().to_string()).filter(|t| !t.is_empty()))
}

/// What add and edit take, applied to `e`. The section is replaced when one is given; the named
/// points when `points` is given.
struct Changes<'a> {
    category: &'a Option<Vec<String>>,
    profile: Option<&'a ProfileSpec>,
    profile_sketch: Option<&'a str>,
    profiles: Option<&'a Value>,
    points: &'a Option<Vec<PointParam>>,
    default_point: &'a Option<String>,
    material: &'a Option<String>,
    description: &'a Option<String>,
    stock_length: &'a Option<String>,
}

fn apply(s: &Session, cmd: &str, e: &mut LibraryProfile, c: &Changes) -> Result<()> {
    if let Some(levels) = c.category {
        e.category = levels.iter().map(|l| l.trim().to_string()).collect();
    }
    let mut sketch = None;
    match (c.profile, c.profile_sketch) {
        (Some(_), Some(_)) => return Err(bad(cmd, "give `profile` (a built-in profile) or `profile_sketch` (a sketch), not both")),
        (Some(spec), None) => {
            if c.profiles.is_some() {
                return Err(bad(cmd, "`profiles` picks among a `profile_sketch`'s profiles; it isn't used with `profile`"));
            }
            e.section = LibrarySection::BuiltIn { profile: in_design_units(s, spec) };
        }
        (None, Some(key)) => {
            let f = s
                .doc
                .find_feature(key)
                .filter(|f| matches!(f.kind, FeatureKind::Sketch { .. }))
                .ok_or_else(|| bad(cmd, format!("no sketch `{key}`")))?;
            let id = solidcraft_doc::SketchId(f.id);
            let sel = match c.profiles {
                Some(v) => super::feature_profiles(&json!({ "profiles": v }), cmd)?,
                None => solidcraft_doc::ProfileSel::All,
            };
            let st = s.model.state();
            let regions = frame::sketch_section(&s.doc, &st, id, &sel).map_err(|err| bad(cmd, format!("`profile_sketch`: {err}")))?;
            e.section = LibrarySection::Drawn { regions };
            sketch = Some(id);
        }
        (None, None) if c.profiles.is_some() => return Err(bad(cmd, "`profiles` picks among a `profile_sketch`'s profiles; give the sketch too")),
        (None, None) => {}
    }
    if let Some(points) = c.points {
        let st = s.model.state();
        e.points = points
            .iter()
            .map(|p| {
                let at = match (&p.at, &p.sketch_point, sketch) {
                    (Some(at), None, _) => *at,
                    (None, Some(id), Some(sk)) => {
                        let v = frame::sketch_point(&st, sk, id)
                            .ok_or_else(|| bad(cmd, format!("placement point `{}`: the sketch has no point `{id}`", p.name)))?;
                        [v.x, v.y]
                    }
                    (None, Some(_), None) => {
                        return Err(bad(cmd, format!("placement point `{}`: `sketch_point` needs `profile_sketch` in the same call", p.name)));
                    }
                    _ => return Err(bad(cmd, format!("placement point `{}`: give `at` or `sketch_point`, one of them", p.name))),
                };
                Ok(NamedPoint { name: p.name.trim().to_string(), at })
            })
            .collect::<Result<_>>()?;
    }
    if let Some(v) = text(c.default_point) {
        e.default_point = v;
    }
    if let Some(v) = text(c.material) {
        e.material = v;
    }
    if let Some(v) = text(c.description) {
        e.description = v;
    }
    if let Some(v) = text(c.stock_length) {
        let v = v.map(|x| s.doc.with_design_unit(&x, Kind::Length));
        if let Some(x) = &v {
            let mm = length(s, x).map_err(|err| bad(cmd, format!("`stock_length`: {err}")))?;
            if !(mm > 0.0) {
                return Err(bad(cmd, "`stock_length` must be a positive length"));
            }
        }
        e.stock_length = v.map(solidcraft_doc::Expr::new);
    }
    e.check().map_err(|err| bad(cmd, err.to_string()))?;
    let r = e
        .resolve(|label, ex, kind| value(s, ex, kind).map_err(|err| solidcraft_doc::DocError::Invalid(format!("profile `{label}`: {err}"))))
        .map_err(|err| bad(cmd, err.to_string()))?;
    e.check_member_section(&r).map_err(|err| match r.regions.len() {
        1 => bad(cmd, err.to_string()),
        _ => bad(cmd, format!("{err} (pick one with `profiles`)")),
    })
}

/// The name is free in the library (ignoring case), apart from entry `except`.
fn check_free(s: &Session, cmd: &str, name: &str, except: Option<&str>) -> Result<()> {
    match s.doc.frame_profiles.iter().find(|p| p.name.eq_ignore_ascii_case(name) && Some(p.id.as_str()) != except) {
        Some(p) => Err(bad(cmd, format!("the library already has a profile named `{}`", p.name))),
        None => Ok(()),
    }
}

/// The features using entry `id` that failed after a rebuild.
fn feature_errors(s: &Session, id: &str) -> Vec<LibraryFeatureError> {
    let using = s.doc.features_using_library_profile(id);
    s.model
        .results
        .iter()
        .filter(|r| using.contains(&r.id))
        .filter_map(|r| r.error.as_ref().map(|e| LibraryFeatureError { feature: r.name.clone(), error: e.clone() }))
        .collect()
}

fn add(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.add";
    let a: LibraryAddParams = typed(cmd, p)?;
    if s.doc.frame_profiles.len() >= MAX_LIBRARY_PROFILES {
        return Err(bad(cmd, format!("the library holds at most {MAX_LIBRARY_PROFILES} profiles")));
    }
    if a.profile.is_none() && a.profile_sketch.is_none() {
        return Err(bad(cmd, "give `profile` (a built-in profile) or `profile_sketch` (a sketch), one of them"));
    }
    let name = a.name.trim().to_string();
    check_free(s, cmd, &name, None)?;
    let mut e = LibraryProfile {
        // Given once the entry is accepted, so a refused add uses up no id.
        id: String::new(),
        name,
        category: Vec::new(),
        // Replaced by `apply`, which requires a section here.
        section: LibrarySection::Drawn { regions: Vec::new() },
        points: Vec::new(),
        default_point: None,
        material: None,
        description: None,
        stock_length: None,
        origin: None,
    };
    let changes = Changes {
        category: &a.category,
        profile: a.profile.as_ref().map(|x| &x.0),
        profile_sketch: a.profile_sketch.as_ref().map(|x| x.0.as_str()),
        profiles: a.profiles.as_ref().map(|x| &x.0),
        points: &a.points,
        default_point: &a.default_point,
        material: &a.material,
        description: &a.description,
        stock_length: &a.stock_length,
    };
    apply(s, cmd, &mut e, &changes)?;
    e.id = s.doc_mut().allocate_library_id().map_err(|err| bad(cmd, err.to_string()))?;
    s.doc_mut().frame_profiles.push(e.clone());
    s.refresh();
    reply(cmd, LibraryEntryResult { profile: entry_out(s, &e), errors: Vec::new(), param_warnings: Vec::new() })
}

fn edit(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.edit";
    let a: LibraryEditParams = typed(cmd, p)?;
    let mut e = find(s, cmd, &a.id)?;
    if let Some(name) = &a.name {
        let name = name.trim().to_string();
        check_free(s, cmd, &name, Some(&e.id))?;
        e.name = name;
    }
    let changes = Changes {
        category: &a.category,
        profile: a.profile.as_ref().map(|x| &x.0),
        profile_sketch: a.profile_sketch.as_ref().map(|x| x.0.as_str()),
        profiles: a.profiles.as_ref().map(|x| &x.0),
        points: &a.points,
        default_point: &a.default_point,
        material: &a.material,
        description: &a.description,
        stock_length: &a.stock_length,
    };
    apply(s, cmd, &mut e, &changes)?;
    let id = e.id.clone();
    if let Some(slot) = s.doc_mut().frame_profiles.iter_mut().find(|x| x.id == id) {
        *slot = e.clone();
    }
    s.refresh();
    let errors = feature_errors(s, &id);
    reply(cmd, LibraryEntryResult { profile: entry_out(s, &e), errors, param_warnings: Vec::new() })
}

fn remove(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.remove";
    let a: LibraryRemoveParams = typed(cmd, p)?;
    let e = find(s, cmd, &a.id)?;
    let using: Vec<String> =
        s.doc.features_using_library_profile(&e.id).into_iter().filter_map(|id| s.doc.feature(id).map(|f| f.name.clone())).collect();
    if !using.is_empty() {
        return Err(bad(
            cmd,
            format!("{} is used by {}: move those members to another profile first (frame.library.replace)", e.name, using.join(", ")),
        ));
    }
    s.doc_mut().frame_profiles.retain(|x| x.id != e.id);
    s.refresh();
    reply(cmd, LibraryRemoveResult { removed: e.id, param_warnings: Vec::new() })
}

fn replace(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.replace";
    let a: LibraryReplaceParams = typed(cmd, p)?;
    let (from, to) = (find(s, cmd, &a.from)?, find(s, cmd, &a.to)?);
    if from.id == to.id {
        return Err(bad(cmd, "`from` and `to` are the same profile"));
    }
    let using = s.doc.features_using_library_profile(&from.id);
    let features: Vec<String> = using.iter().filter_map(|id| s.doc.feature(*id).map(|f| f.name.clone())).collect();
    if !using.is_empty() {
        for f in s.doc_mut().features.iter_mut().filter(|f| using.contains(&f.id)) {
            if let FeatureKind::FrameMember { profile: MemberProfile::LibraryProfile { id }, .. } = &mut f.kind {
                *id = to.id.clone();
            }
        }
        s.refresh();
    }
    let errors = feature_errors(s, &to.id);
    reply(cmd, LibraryReplaceResult { features, errors, param_warnings: Vec::new() })
}

fn points(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.profile.points";
    let a: ProfilePointsParams = typed(cmd, p)?;
    let pts = match (&a.profile, &a.library) {
        (Some(spec), None) => {
            let pr = spec
                .0
                .resolve(|name, ex, kind| {
                    value(s, &s.doc.with_design_unit(ex, kind), kind)
                        .map_err(|err| solidcraft_doc::DocError::Invalid(format!("profile `{name}`: {err}")))
                })
                .map_err(|err| bad(cmd, err.to_string()))?;
            let region = pr.region().map_err(|err| bad(cmd, err.to_string()))?;
            library::placement_points(std::slice::from_ref(&region), Some(&pr), &[])
        }
        (None, Some(key)) => {
            let e = profile_named(s, cmd, key)?;
            e.resolve(|label, ex, kind| value(s, ex, kind).map_err(|err| solidcraft_doc::DocError::Invalid(format!("profile `{label}`: {err}"))))
                .map_err(|err| bad(cmd, err.to_string()))?
                .points
        }
        _ => return Err(bad(cmd, "give `profile` (a built-in profile) or `library` (a library profile), one of them")),
    };
    reply(cmd, ProfilePointsResult { points: point_out(&pts), param_warnings: Vec::new() })
}

/// The profile `key` names: the design's own ([`find`], or its copy of the library entry `key`), or
/// the library entry `key` as its library has it, with no copy made.
fn profile_named(s: &Session, cmd: &str, key: &str) -> Result<LibraryProfile> {
    let missing = match find(s, cmd, key) {
        Ok(e) => return Ok(e),
        Err(missing) => missing,
    };
    if let Some(copy) = copy_of(s, key) {
        return Ok(copy.clone());
    }
    if !key.contains('/') {
        return Err(missing);
    }
    let entry = super::library_copy::usable(s, cmd, key)?;
    match &entry.definition {
        Definition::Profile(profile) => Ok((**profile).clone()),
        _ => Err(super::library_copy::wrong_kind(cmd, &entry)),
    }
}

/// The design's copy of the library entry `id`, when it has one.
fn copy_of<'a>(s: &'a Session, id: &str) -> Option<&'a LibraryProfile> {
    s.doc.frame_profiles.iter().find(|p| p.origin.as_ref().is_some_and(|o| o.entry() == id))
}

/// The library profile a `frame.member` call names (`library`, by id or name, or the library entry
/// id a design copy was taken from), as the member's profile and what its members are named after.
pub(super) fn member_profile(s: &Session, cmd: &str, key: &str) -> Result<(MemberProfile, String)> {
    let e = match find(s, cmd, key) {
        Ok(e) => e,
        Err(not_in_design) => copy_of(s, key).cloned().ok_or(not_in_design)?,
    };
    Ok((MemberProfile::LibraryProfile { id: e.id.clone() }, e.name))
}

/// Before `frame.member` reads its `library`: a key that is a library entry id
/// (`<library id>/<entry id>`) the design has no copy of yet takes that entry from the library
/// places into the design ([`copy_entry`]), so the member is made from the design's own copy.
pub(super) fn take_member_entry(s: &mut Session, cmd: &str, p: &Value) -> Result<()> {
    let Some(key) = p.get("library").and_then(Value::as_str).map(str::trim) else { return Ok(()) };
    if !key.contains('/') || member_profile(s, cmd, key).is_ok() {
        return Ok(());
    }
    let entry = super::library_copy::usable(s, cmd, key)?;
    let origin = super::library_copy::receipt(cmd, &entry)?;
    copy_entry(s, cmd, &entry, Some(origin))?;
    Ok(())
}

/// The design's copy of a library profile entry, made now unless the design has one already, and
/// whether it had. A copy already taken from the entry is reused whatever its revision: the design
/// builds from its own copy, and taking a newer revision is an explicit step
/// (`library.entry.update`). A profile of the same name and values made here is the same profile,
/// and becomes the copy; one with other values is refused, never replaced. `origin` is the copy's
/// receipt, none for an entry of a library file.
pub(super) fn copy_entry(
    s: &mut Session,
    cmd: &str,
    entry: &solidcraft_io::catalog::Entry,
    origin: Option<LibraryOrigin>,
) -> Result<(LibraryProfile, bool)> {
    let Definition::Profile(profile) = &entry.definition else {
        return Err(super::library_copy::wrong_kind(cmd, entry));
    };
    if let Some(copy) = copy_of(s, &entry.id) {
        return Ok((copy.clone(), true));
    }
    if let Some(same) = s.doc.frame_profiles.iter().find(|p| p.name.eq_ignore_ascii_case(&profile.name)).cloned() {
        if same.for_library() != (LibraryProfile { name: same.name.clone(), ..profile.for_library() }) {
            return Err(bad(cmd, format!("this design already has another profile called {}: rename it first (frame.library.edit)", same.name)));
        }
        if same.origin.is_some() || origin.is_none() {
            return Ok((same, true));
        }
        let copy = LibraryProfile { origin, ..same };
        if let Some(slot) = s.doc_mut().frame_profiles.iter_mut().find(|p| p.id == copy.id) {
            *slot = copy.clone();
        }
        return Ok((copy, true));
    }
    if s.doc.frame_profiles.len() >= MAX_LIBRARY_PROFILES {
        return Err(bad(cmd, format!("the design holds at most {MAX_LIBRARY_PROFILES} profiles")));
    }
    let mut copy = profile.for_library();
    copy.check_library_entry().map_err(|err| bad(cmd, err.to_string()))?;
    copy.origin = origin;
    copy.id = s.doc_mut().allocate_library_id().map_err(|err| bad(cmd, err.to_string()))?;
    s.doc_mut().frame_profiles.push(copy.clone());
    s.refresh();
    Ok((copy, false))
}

/// The design's library with a whole profile a `frame.member` call gave, and the materials the
/// profile brings that the design hasn't got.
pub(super) struct JoinedLibrary {
    pub(super) profiles: Vec<LibraryProfile>,
    pub(super) materials: Vec<solidcraft_doc::UserMaterial>,
}

/// The materials `profiles` name that the design hasn't got: those `given` with their densities,
/// so members weigh what they should, and a warning for each that isn't given either.
fn missing_materials<'a>(
    s: &Session,
    cmd: &str,
    profiles: impl IntoIterator<Item = &'a LibraryProfile>,
    given: &[library::LibraryMaterial],
) -> Result<(Vec<solidcraft_doc::UserMaterial>, Vec<String>)> {
    let mut new: Vec<solidcraft_doc::UserMaterial> = Vec::new();
    let mut warnings = Vec::new();
    for e in profiles {
        let Some(name) = e.material.as_deref().map(str::trim).filter(|m| !m.is_empty()) else { continue };
        if s.doc.material_name(name).is_some() || new.iter().any(|m| m.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        match given.iter().find(|m| m.name.trim().eq_ignore_ascii_case(name)) {
            Some(m) => new.push(solidcraft_doc::UserMaterial {
                name: m.name.trim().to_string(),
                density: m.density_g_cm3,
                appearance: None,
                physical_card: None,
                origin: None,
            }),
            None => warnings.push(format!(
                "{}: its material `{name}` is in neither the design nor the library file, so its members are the default material until one of that name is made (material.create)",
                e.name
            )),
        }
    }
    if s.doc.user_materials.len() + new.len() > solidcraft_doc::MAX_USER_MATERIALS {
        return Err(bad(cmd, format!("a design holds at most {} materials of its own", solidcraft_doc::MAX_USER_MATERIALS)));
    }
    Ok((new, warnings))
}

/// A whole entry a `frame.member` call gives as `library` (a personal profile): the design's library
/// with it added (or the same entry there reused), the member's profile and its name. The caller
/// keeps the library once the member is made.
pub(super) fn member_entry(s: &Session, cmd: &str, v: &Value) -> Result<(JoinedLibrary, MemberProfile, String)> {
    let mut v = v.clone();
    let mut given = None;
    if let Some(o) = v.as_object_mut() {
        o.insert("id".into(), json!(""));
        given = o.remove("materials").filter(|m| !m.is_null());
    }
    let given: Vec<library::LibraryMaterial> = match given {
        Some(m) => serde_json::from_value(m).map_err(|err| bad(cmd, format!("`library`: `materials`: {err}")))?,
        None => Vec::new(),
    };
    library::check_materials(&given).map_err(|err| bad(cmd, format!("`library`: {err}")))?;
    let e: LibraryProfile = serde_json::from_value(v).map_err(|err| bad(cmd, format!("`library`: {err}")))?;
    e.check().map_err(|err| bad(cmd, format!("`library`: {err}")))?;
    admit(s, cmd, &e)?;
    let mut lib = s.doc.frame_profiles.clone();
    // The design's copy of this section from before it named a material takes the material, rather
    // than a second profile being added beside it: every member made from it is then weighed right.
    let unnamed = |had: &&mut LibraryProfile| had.material.is_none() && had.name.eq_ignore_ascii_case(&e.name) && had.section == e.section;
    let id = match lib.iter_mut().find(unnamed).filter(|_| e.material.is_some()) {
        Some(had) => {
            had.material = e.material.clone();
            had.id.clone()
        }
        None => library::merge(&mut lib, s.doc.frame_profiles_issued, e).map_err(|err| bad(cmd, err.to_string()))?.0,
    };
    let entry = lib.iter().find(|x| x.id == id);
    let name = entry.map(|x| x.name.clone()).unwrap_or_default();
    let (materials, _) = missing_materials(s, cmd, entry, &given)?;
    Ok((JoinedLibrary { profiles: lib, materials }, MemberProfile::LibraryProfile { id }, name))
}

/// Length expressions worked out in this design, for [`LibraryProfile::resolve`] and
/// [`LibraryProfile::portable`].
fn mm(s: &Session) -> impl FnMut(&str, &solidcraft_doc::Expr, Kind) -> solidcraft_doc::Result<f64> + '_ {
    move |label, ex, kind| value(s, ex, kind).map_err(|err| solidcraft_doc::DocError::Invalid(format!("`{label}`: {err}")))
}

/// An entry coming into this design works out here as one piece, with its default point.
fn admit(s: &Session, cmd: &str, e: &LibraryProfile) -> Result<()> {
    let r = e.resolve(mm(s)).map_err(|err| bad(cmd, format!("{}: {err}", e.name)))?;
    if r.regions.len() != 1 {
        return Err(bad(cmd, format!("{}: the section is {} separate pieces, not one", e.name, r.regions.len())));
    }
    if let Some(point) = &e.default_point {
        library::find_point(&r.points, point).map_err(|err| bad(cmd, format!("{}: `default_point`: {err}", e.name)))?;
    }
    Ok(())
}

/// A library file: read from `path`, or given as `library`.
fn library_from(cmd: &str, path: &Option<String>, given: &Option<LibraryFileJson>) -> Result<LibraryFile> {
    match (path, given) {
        (Some(path), None) => {
            let bytes = solidcraft_io::vfs::read(path, library::MAX_LIBRARY_FILE).map_err(|e| bad(cmd, format!("{path}: {e}")))?;
            let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad(cmd, format!("{path}: not a JSON file: {e}")))?;
            LibraryFile::from_json(v).map_err(|e| bad(cmd, format!("{path}: {e}")))
        }
        (None, Some(v)) => LibraryFile::from_json(v.0.clone()).map_err(|e| bad(cmd, format!("`library`: {e}"))),
        _ => Err(bad(cmd, "give `path` (a library file) or `library` (the library itself), one of them")),
    }
}

const BAD_PATH: &str = "`path` must be a file path of at most 4096 bytes";

fn import(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.import";
    let a: LibraryImportParams = typed(cmd, p)?;
    if !a.path_ok() {
        return Err(bad(cmd, BAD_PATH));
    }
    let file = library_from(cmd, &a.path, &a.library)?;
    if let Some(names) = &a.names
        && let Some(missing) = names.iter().find(|n| !file.profiles.iter().any(|e| e.name.eq_ignore_ascii_case(n.trim())))
    {
        let there: Vec<&str> = file.profiles.iter().map(|e| e.name.as_str()).collect();
        return Err(bad(cmd, format!("the library file has no profile `{missing}` (it has {})", there.join(", "))));
    }
    let wanted: Vec<LibraryProfile> = file
        .profiles
        .into_iter()
        .filter(|e| a.names.as_ref().is_none_or(|names| names.iter().any(|n| n.trim().eq_ignore_ascii_case(&e.name))))
        .collect();
    if wanted.is_empty() {
        return Err(bad(cmd, "the library file has no profiles"));
    }
    // The materials the profiles name: one the design hasn't got comes from the file, with its
    // density, so their members weigh what they should; one neither has is a warning.
    let (new_materials, param_warnings) = missing_materials(s, cmd, &wanted, &file.materials)?;
    let mut lib = s.doc.frame_profiles.clone();
    let mut profiles = Vec::new();
    for e in wanted {
        admit(s, cmd, &e)?;
        let from = e.name.clone();
        let (id, reused) = library::merge(&mut lib, s.doc.frame_profiles_issued, e).map_err(|err| bad(cmd, err.to_string()))?;
        let name = lib.iter().find(|x| x.id == id).map(|x| x.name.clone()).unwrap_or_default();
        profiles.push(ImportedOut { from, id, name, reused });
    }
    if lib != s.doc.frame_profiles || !new_materials.is_empty() {
        s.doc_mut().user_materials.extend(new_materials);
        s.doc_mut().frame_profiles = lib;
        s.doc_mut().note_library_ids();
        s.refresh();
    }
    reply(cmd, LibraryImportResult { profiles, param_warnings })
}

/// `file` as a reply, written to `path` when there is one.
fn write_library(cmd: &str, file: &LibraryFile, path: Option<String>) -> Result<Value> {
    if let Some(path) = &path {
        let text = serde_json::to_string_pretty(file).map_err(|e| bad(cmd, e.to_string()))?;
        solidcraft_io::vfs::write(path, text.as_bytes()).map_err(|e| bad(cmd, format!("{path}: {e}")))?;
    }
    let library = LibraryFileJson(serde_json::to_value(file).map_err(|e| bad(cmd, e.to_string()))?);
    reply(cmd, LibraryExportResult { library, names: None, path, param_warnings: Vec::new() })
}

fn export(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.library.export";
    let a: LibraryExportParams = typed(cmd, p)?;
    if !a.path_ok() {
        return Err(bad(cmd, BAD_PATH));
    }
    let mut entries: Vec<LibraryProfile> = match &a.ids {
        None => s.doc.frame_profiles.clone(),
        Some(ids) => ids.iter().map(|k| find(s, cmd, k)).collect::<Result<_>>()?,
    };
    let mut seen = std::collections::HashSet::new();
    entries.retain(|e| seen.insert(e.id.clone()));
    if entries.is_empty() {
        return Err(bad(cmd, "the library is empty: there is nothing to export"));
    }
    let profiles = entries.iter().map(|e| e.portable(mm(s)).map_err(|err| bad(cmd, format!("{}: {err}", e.name)))).collect::<Result<Vec<_>>>()?;
    let mut file = LibraryFile::new(profiles);
    file.materials = library_materials(s, &file.profiles);
    write_library(cmd, &file, a.path)
}

fn personal_list(_s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.personal.list";
    let _: PersonalListParams = typed(cmd, p)?;
    reply(
        cmd,
        PersonalProfilesResult {
            profiles: Vec::new(),
            materials: Vec::new(),
            replace: false,
            folder: None,
            folders: Vec::new(),
            skipped: Vec::new(),
            param_warnings: Vec::new(),
        },
    )
}

fn personal_add(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.personal.add";
    let a: PersonalAddParams = typed(cmd, p)?;
    if !a.path_ok() {
        return Err(bad(cmd, BAD_PATH));
    }
    let mut materials = Vec::new();
    let entries = match (&a.id, &a.path, &a.library) {
        (Some(key), None, None) => {
            let e = find(s, cmd, key)?;
            vec![e.portable(mm(s)).map_err(|err| bad(cmd, format!("{}: {err}", e.name)))?]
        }
        (None, _, _) => {
            let file = library_from(cmd, &a.path, &a.library)?;
            materials = file.materials;
            file.profiles
        }
        _ => return Err(bad(cmd, "give `id` (a profile of the design's library), `path` (a library file) or `library`, one of them")),
    };
    // A material the design has under the same name fills in one the file doesn't give.
    for m in library_materials(s, &entries) {
        if !materials.iter().any(|x| x.name.trim().eq_ignore_ascii_case(&m.name)) {
            materials.push(m);
        }
    }
    let folder = folder_key(cmd, a.folder)?;
    personal_reply(cmd, &entries, materials, a.replace.unwrap_or(false), folder)
}

/// The profiles `add` and `save` give the app, with what the call asked for.
fn personal_reply(
    cmd: &str,
    entries: &[LibraryProfile],
    materials: Vec<library::LibraryMaterial>,
    replace: bool,
    folder: Option<String>,
) -> Result<Value> {
    let profiles = entries.iter().map(|e| serde_json::to_value(e).map(EntryJson).map_err(|err| bad(cmd, err.to_string()))).collect::<Result<_>>()?;
    reply(
        cmd,
        PersonalProfilesResult {
            profiles,
            materials: materials.into_iter().map(Into::into).collect(),
            replace,
            folder,
            folders: Vec::new(),
            skipped: Vec::new(),
            param_warnings: Vec::new(),
        },
    )
}

/// A `folder` as given: a path, or a number in the folder list from 1; not blank.
fn folder_key(cmd: &str, folder: Option<String>) -> Result<Option<String>> {
    match folder.map(|f| f.trim().to_string()) {
        Some(f) if f.is_empty() || f.len() > 4096 => Err(bad(cmd, "`folder` is a profile folder's path or its number from 1")),
        f => Ok(f),
    }
}

/// `frame.personal.save`: the entry a sketch's section (or a built-in profile) makes, with the
/// design's parameters kept as their values, for the app to write to a profile folder. The design
/// doesn't change.
fn personal_save(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.personal.save";
    let a: PersonalSaveParams = typed(cmd, p)?;
    if a.profile.is_none() && a.profile_sketch.is_none() {
        return Err(bad(cmd, "give `profile` (a built-in profile) or `profile_sketch` (a sketch), one of them"));
    }
    let name = personal_name(cmd, &a.name)?.to_string();
    // The entry goes to a profile folder, not this design: its id only has to differ from the design's.
    let largest = s.doc.frame_profiles.iter().filter_map(|p| p.id.strip_prefix("lp")?.parse::<u64>().ok()).max().unwrap_or(0);
    let mut e = LibraryProfile {
        id: format!("lp{}", largest.max(s.doc.frame_profiles_issued).saturating_add(1)),
        name,
        category: Vec::new(),
        section: LibrarySection::Drawn { regions: Vec::new() },
        points: Vec::new(),
        default_point: None,
        material: None,
        description: None,
        stock_length: None,
        origin: None,
    };
    let changes = Changes {
        category: &a.category,
        profile: a.profile.as_ref().map(|x| &x.0),
        profile_sketch: a.profile_sketch.as_ref().map(|x| x.0.as_str()),
        profiles: a.profiles.as_ref().map(|x| &x.0),
        points: &a.points,
        default_point: &a.default_point,
        material: &a.material,
        description: &a.description,
        stock_length: &a.stock_length,
    };
    apply(s, cmd, &mut e, &changes)?;
    let e = e.portable(mm(s)).map_err(|err| bad(cmd, format!("{}: {err}", e.name)))?;
    let folder = folder_key(cmd, a.folder)?;
    let entries = [e];
    let materials = library_materials(s, &entries);
    personal_reply(cmd, &entries, materials, a.replace.unwrap_or(false), folder)
}

/// `frame.personal.folders`: the folders asked for, checked; the app sets and reads them.
fn personal_folders(_s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.personal.folders";
    let a: PersonalFoldersParams = typed(cmd, p)?;
    if !a.paths_ok() {
        return Err(bad(
            cmd,
            format!("`folders` is at most {} paths, none blank or over 4096 bytes", crate::schema::frame_library::MAX_PROFILE_FOLDERS),
        ));
    }
    let set = a.folders.is_some();
    let folders = a
        .folders
        .unwrap_or_default()
        .into_iter()
        .map(|path| crate::schema::frame_library::FolderOut { path: path.trim().to_string(), writable: false, profiles: 0, error: None })
        .collect();
    reply(cmd, PersonalFoldersResult { folders, set, param_warnings: Vec::new() })
}

/// A personal profile's name as given: trimmed, 1…96 bytes.
fn personal_name<'a>(cmd: &str, name: &'a str) -> Result<&'a str> {
    let name = name.trim();
    if name.is_empty() || name.len() > library::MAX_LIBRARY_NAME {
        return Err(bad(cmd, format!("a personal profile's name is 1…{} bytes", library::MAX_LIBRARY_NAME)));
    }
    Ok(name)
}

fn personal_remove(_s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.personal.remove";
    let a: PersonalRemoveParams = typed(cmd, p)?;
    let removed = personal_name(cmd, &a.name)?.to_string();
    reply(cmd, PersonalRemoveResult { removed, param_warnings: Vec::new() })
}

fn personal_export(_s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "frame.personal.export";
    let a: PersonalExportParams = typed(cmd, p)?;
    if !a.path_ok() {
        return Err(bad(cmd, BAD_PATH));
    }
    let names = a.names.map(|names| names.iter().map(|n| personal_name(cmd, n).map(str::to_string)).collect::<Result<Vec<_>>>()).transpose()?;
    // Without an app there is no personal library, so the file is empty and nothing is written; the
    // app fills it from `names` and writes it to `path`.
    let library = LibraryFileJson(json!({"format": library::LIBRARY_FILE_FORMAT, "profiles": []}));
    reply(cmd, LibraryExportResult { library, names, path: a.path, param_warnings: Vec::new() })
}

/// The design's own materials `profiles` name, with their densities, for a library file: a
/// built-in material needs none, as every design has it.
fn library_materials(s: &Session, profiles: &[LibraryProfile]) -> Vec<library::LibraryMaterial> {
    let mut out: Vec<library::LibraryMaterial> = Vec::new();
    for name in profiles.iter().filter_map(|e| e.material.as_deref()) {
        let Some(m) = s.doc.user_material(name.trim()) else { continue };
        if !out.iter().any(|o| o.name.eq_ignore_ascii_case(&m.name)) {
            out.push(library::LibraryMaterial { name: m.name.clone(), density_g_cm3: m.density });
        }
    }
    out
}
