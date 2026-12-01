#![forbid(unsafe_code)]

mod dxf;

pub use dxf::{dxf_to_project, load_dxf, project_to_dxf, save_dxf, DxfLossReport};

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use cad_core::{Project, ValidationReport};
use cad_render::RenderPrimitive;
use serde::{Deserialize, Serialize};

/// The only schema version this build knows how to read and write.
pub const CURRENT_SCHEMA_VERSION: u32 = 2;

/// The only unit this build's schema supports. Stored in the file so a
/// future unit change has an explicit migration signal to key off.
const SUPPORTED_UNITS: &str = "millimeter";

/// Number of most-recent backups kept per project; older ones are pruned.
const MAX_BACKUPS: usize = 10;

#[derive(Serialize)]
struct ProjectFileRef<'a> {
    schema_version: u32,
    units: &'a str,
    project: &'a Project,
}

#[derive(Deserialize)]
struct ProjectFileOwned {
    schema_version: u32,
    units: String,
    project: Project,
}

#[derive(Debug)]
pub enum IoError {
    Io(io::Error),
    Serde(serde_json::Error),
    UnsupportedSchemaVersion(u32),
    UnsupportedUnits(String),
    Validation(ValidationReport),
    /// The temp file that was just written did not deserialize back to an
    /// identical project. Save was aborted before touching the real file.
    RoundTripMismatch,
    /// ASCII DXF R12 subset could not be read, or the file exceeds a limit.
    Dxf(String),
}

impl From<io::Error> for IoError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for IoError {
    fn from(value: serde_json::Error) -> Self {
        Self::Serde(value)
    }
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "file I/O error: {e}"),
            Self::Serde(e) => write!(f, "JSON error: {e}"),
            Self::UnsupportedSchemaVersion(v) => write!(f, "unsupported schema_version: {v}"),
            Self::UnsupportedUnits(u) => write!(f, "unsupported units: {u}"),
            Self::Validation(report) => {
                write!(f, "validation failed with {} issue(s)", report.issues.len())
            }
            Self::RoundTripMismatch => {
                write!(f, "saved file did not round-trip to an identical project")
            }
            Self::Dxf(message) => write!(f, "DXF error: {message}"),
        }
    }
}

impl std::error::Error for IoError {}

fn validate_for_save(project: &Project) -> Result<(), IoError> {
    let report = project.drawing.validate();
    if report.has_errors() {
        Err(IoError::Validation(report))
    } else {
        Ok(())
    }
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut os_string = path.as_os_str().to_owned();
    os_string.push(".tmp");
    PathBuf::from(os_string)
}

/// Writes `project` to `path` following the save pipeline: temp file write,
/// flush, re-read-and-compare, then atomic rename over the real path.
/// Does not touch backups; callers that want a backup call [`save_project`]
/// instead.
///
/// # Errors
///
/// Returns `Validation` if `project` fails structural validation, or an I/O
/// / serialization error if any step of the write fails. On any error the
/// file at `path` is left untouched.
fn write_project_atomically(project: &Project, path: &Path) -> Result<(), IoError> {
    validate_for_save(project)?;

    let file_contents = ProjectFileRef {
        schema_version: CURRENT_SCHEMA_VERSION,
        units: SUPPORTED_UNITS,
        project,
    };
    let json = serde_json::to_string_pretty(&file_contents)?;

    let tmp_path = temp_path_for(path);
    {
        let mut handle = fs::File::create(&tmp_path)?;
        handle.write_all(json.as_bytes())?;
        handle.sync_all()?;
    }

    let round_trip_contents = fs::read_to_string(&tmp_path)?;
    let round_trip: ProjectFileOwned = serde_json::from_str(&round_trip_contents)?;
    if round_trip.project != *project {
        let _ = fs::remove_file(&tmp_path);
        return Err(IoError::RoundTripMismatch);
    }

    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Saves a project: validates, writes it atomically, then rotates a backup
/// copy into the `backups/` folder next to `path` (keeping the most recent
/// [`MAX_BACKUPS`]).
///
/// # Errors
///
/// See [`write_project_atomically`]. Backup I/O errors are also surfaced.
pub fn save_project(project: &Project, path: &Path) -> Result<(), IoError> {
    write_project_atomically(project, path)?;
    update_backup(path)?;
    Ok(())
}

/// A project read from disk, plus how many v1 `linear` dimensions were
/// promoted to horizontal or vertical while reading. The file itself is not
/// rewritten.
pub struct LoadedProject {
    pub project: Project,
    pub migrated_linear_dimensions: u32,
}

/// Loads and validates a project from `path`.
///
/// Schema v1 is still accepted. Its `linear` dimensions are promoted in
/// memory (`|dx| >= |dy|` becomes horizontal, otherwise vertical) and missing
/// tolerances become none. The file is left unchanged until an explicit save,
/// which writes schema v2.
///
/// # Errors
///
/// Returns `UnsupportedSchemaVersion`/`UnsupportedUnits` if the file was
/// written by an incompatible version, `Validation` if the loaded project
/// fails structural validation, or an I/O / parse error.
pub fn load_project(path: &Path) -> Result<Project, IoError> {
    Ok(load_project_with_report(path)?.project)
}

/// Same as [`load_project`], and reports how many v1 linear dimensions were
/// promoted.
///
/// # Errors
///
/// See [`load_project`].
pub fn load_project_with_report(path: &Path) -> Result<LoadedProject, IoError> {
    let contents = fs::read_to_string(path)?;
    parse_project_text(&contents)
}

fn parse_project_text(contents: &str) -> Result<LoadedProject, IoError> {
    let mut value: serde_json::Value = serde_json::from_str(contents)?;
    let version = value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            IoError::Serde(serde_json::from_str::<serde_json::Value>("").unwrap_err())
        })?;
    let migrated = if version == 1 {
        migrate_v1_dimensions(&mut value)
    } else if version == u64::from(CURRENT_SCHEMA_VERSION) {
        0
    } else {
        return Err(IoError::UnsupportedSchemaVersion(
            u32::try_from(version).unwrap_or(u32::MAX),
        ));
    };

    let file: ProjectFileOwned = serde_json::from_value(value)?;
    if u64::from(file.schema_version) != version {
        return Err(IoError::UnsupportedSchemaVersion(file.schema_version));
    }
    if file.units != SUPPORTED_UNITS {
        return Err(IoError::UnsupportedUnits(file.units));
    }
    let report = file.project.drawing.validate();
    if report.has_errors() {
        return Err(IoError::Validation(report));
    }
    Ok(LoadedProject {
        project: file.project,
        migrated_linear_dimensions: migrated,
    })
}

fn migrate_v1_dimensions(value: &mut serde_json::Value) -> u32 {
    let Some(dimensions) = value
        .pointer_mut("/project/drawing/dimensions")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return 0;
    };
    let mut migrated = 0u32;
    for dimension in dimensions {
        let Some(object) = dimension.as_object_mut() else {
            continue;
        };
        if object.get("kind").and_then(serde_json::Value::as_str) == Some("linear") {
            let horizontal = linear_promotes_to_horizontal(object);
            object.insert(
                "kind".to_owned(),
                serde_json::Value::String(
                    if horizontal { "horizontal" } else { "vertical" }.to_owned(),
                ),
            );
            migrated += 1;
        }
        object
            .entry("tolerance")
            .or_insert_with(|| serde_json::json!({ "type": "none" }));
    }
    migrated
}

fn linear_promotes_to_horizontal(dimension: &serde_json::Map<String, serde_json::Value>) -> bool {
    let start = dimension.get("start");
    let end = dimension.get("end");
    let Some((sx, sy)) = start.and_then(point_xy) else {
        return true;
    };
    let Some((ex, ey)) = end.and_then(point_xy) else {
        return true;
    };
    (ex - sx).abs() >= (ey - sy).abs()
}

fn point_xy(value: &serde_json::Value) -> Option<(f64, f64)> {
    Some((value.get("x")?.as_f64()?, value.get("y")?.as_f64()?))
}

/// The autosave path for a project file: `name.cadproj` ->
/// `name.autosave.cadproj`, in the same folder.
#[must_use]
pub fn autosave_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("project");
    let file_name = format!("{stem}.autosave.cadproj");
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(file_name),
        _ => PathBuf::from(file_name),
    }
}

/// Writes `project` to its autosave path. Unlike [`save_project`], this does
/// not rotate a backup — autosaves happen too frequently for that to be
/// useful, and the user's explicit saves are what backups protect.
///
/// # Errors
///
/// See [`write_project_atomically`].
pub fn autosave_project(project: &Project, original_path: &Path) -> Result<(), IoError> {
    write_project_atomically(project, &autosave_path(original_path))
}

fn backups_dir_for(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join("backups"),
        _ => PathBuf::from("backups"),
    }
}

static BACKUP_SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// Builds a lexicographically-sortable, collision-resistant backup file
/// name: fixed-width millisecond timestamp plus a per-process sequence
/// number, so two backups written within the same millisecond still sort
/// and prune correctly.
fn backup_file_name(stem: &str) -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("{stem}_{millis:016}_{seq:06}.cadproj")
}

/// Finds the most recent backup for the project at `path`, if any exist.
#[must_use]
pub fn latest_backup(path: &Path) -> Option<PathBuf> {
    let backups_dir = backups_dir_for(path);
    let stem = path.file_stem()?.to_str()?;
    let prefix = format!("{stem}_");

    let mut names: Vec<String> = fs::read_dir(&backups_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(&prefix) && name.ends_with(".cadproj"))
        .collect();
    names.sort();
    names.pop().map(|name| backups_dir.join(name))
}

fn update_backup(path: &Path) -> Result<(), IoError> {
    let backups_dir = backups_dir_for(path);
    fs::create_dir_all(&backups_dir)?;

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("project");
    let backup_name = backup_file_name(stem);
    fs::copy(path, backups_dir.join(&backup_name))?;

    prune_backups(&backups_dir, stem)
}

fn prune_backups(backups_dir: &Path, stem: &str) -> Result<(), IoError> {
    let prefix = format!("{stem}_");
    let mut names: Vec<String> = fs::read_dir(backups_dir)?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.starts_with(&prefix) && name.ends_with(".cadproj"))
        .collect();
    names.sort();

    if names.len() > MAX_BACKUPS {
        for name in &names[..names.len() - MAX_BACKUPS] {
            fs::remove_file(backups_dir.join(name))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SVG export
// ---------------------------------------------------------------------------

type Bounds = (f64, f64, f64, f64);

fn extend_bounds(bounds: &mut Option<Bounds>, x: f64, y: f64) {
    *bounds = Some(match *bounds {
        None => (x, y, x, y),
        Some((min_x, min_y, max_x, max_y)) => {
            (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
        }
    });
}

fn bounds_of(primitives: &[RenderPrimitive]) -> Option<Bounds> {
    let mut bounds = None;
    for primitive in primitives {
        match primitive {
            RenderPrimitive::Line { start, end } => {
                extend_bounds(&mut bounds, start.0, start.1);
                extend_bounds(&mut bounds, end.0, end.1);
            }
            RenderPrimitive::Dimension {
                kind,
                start,
                end,
                offset,
                tolerance,
            } => {
                let layout = cad_render::dimension_layout(*kind, *start, *end, *offset, tolerance);
                for point in layout_points(&layout) {
                    extend_bounds(&mut bounds, point.0, point.1);
                }
            }
            RenderPrimitive::Polyline { points, .. } => {
                for p in points {
                    extend_bounds(&mut bounds, p.0, p.1);
                }
            }
            RenderPrimitive::Rectangle {
                origin,
                width,
                height,
            } => {
                extend_bounds(&mut bounds, origin.0, origin.1);
                extend_bounds(&mut bounds, origin.0 + width, origin.1 + height);
            }
            RenderPrimitive::Circle { center, radius }
            | RenderPrimitive::Arc { center, radius, .. } => {
                extend_bounds(&mut bounds, center.0 - radius, center.1 - radius);
                extend_bounds(&mut bounds, center.0 + radius, center.1 + radius);
            }
            RenderPrimitive::Text { origin, .. } => {
                extend_bounds(&mut bounds, origin.0, origin.1);
            }
        }
    }
    bounds
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// SVG's sweep-flag for a CAD sweep angle. CAD angles increase
/// counter-clockwise in a Y-up space; this renderer flips Y (`svg_y =
/// -cad_y`) so drawings display right-side-up, which reverses the raw
/// angle direction fed to SVG's `A` path command.
fn svg_sweep_flag(sweep_angle: f64) -> u8 {
    u8::from(sweep_angle <= 0.0)
}

fn svg_large_arc_flag(sweep_angle: f64) -> u8 {
    u8::from(sweep_angle.abs() > std::f64::consts::PI)
}

fn arc_path_svg(center: (f64, f64), radius: f64, start_angle: f64, sweep_angle: f64) -> String {
    let end_angle = start_angle + sweep_angle;
    let start = (
        center.0 + radius * start_angle.cos(),
        center.1 + radius * start_angle.sin(),
    );
    let end = (
        center.0 + radius * end_angle.cos(),
        center.1 + radius * end_angle.sin(),
    );
    format!(
        "  <path d=\"M {} {} A {radius} {radius} 0 {} {} {} {}\" fill=\"none\" stroke=\"black\" />\n",
        start.0,
        -start.1,
        svg_large_arc_flag(sweep_angle),
        svg_sweep_flag(sweep_angle),
        end.0,
        -end.1
    )
}

fn layout_points(layout: &cad_render::DimensionLayout) -> Vec<(f64, f64)> {
    let mut points = vec![
        layout.dimension_line.0,
        layout.dimension_line.1,
        layout.label_pos,
    ];
    for (start, end) in &layout.extension_lines {
        points.push(*start);
        points.push(*end);
    }
    for arrow in &layout.arrows {
        points.push(arrow.tip);
        points.push(arrow.base_a);
        points.push(arrow.base_b);
    }
    points
}

fn svg_line(start: (f64, f64), end: (f64, f64)) -> String {
    format!(
        "  <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"black\" />\n",
        start.0, -start.1, end.0, -end.1
    )
}

fn svg_polygon(arrow: &cad_render::Arrow) -> String {
    format!(
        "  <polygon points=\"{},{} {},{} {},{}\" fill=\"black\" />\n",
        arrow.tip.0, -arrow.tip.1, arrow.base_a.0, -arrow.base_a.1, arrow.base_b.0, -arrow.base_b.1
    )
}

fn svg_label(layout: &cad_render::DimensionLayout) -> String {
    let anchor = match layout.label_anchor {
        cad_render::LabelAnchor::BottomCenter => "middle",
        cad_render::LabelAnchor::BottomLeft => "start",
    };
    let (x, y) = (layout.label_pos.0, -layout.label_pos.1);
    let degrees = -layout.label_angle.to_degrees();
    format!(
        "  <text x=\"{x}\" y=\"{y}\" font-size=\"{}\" text-anchor=\"{anchor}\" dominant-baseline=\"text-after-edge\" transform=\"rotate({degrees} {x} {y})\">{}</text>\n",
        cad_render::TEXT_HEIGHT,
        escape_xml(&layout.label)
    )
}

fn render_layout_svg(layout: &cad_render::DimensionLayout) -> String {
    let mut svg = svg_line(layout.dimension_line.0, layout.dimension_line.1);
    for (start, end) in &layout.extension_lines {
        svg.push_str(&svg_line(*start, *end));
    }
    for arrow in &layout.arrows {
        svg.push_str(&svg_polygon(arrow));
    }
    svg.push_str(&svg_label(layout));
    svg
}

fn render_primitive_svg(primitive: &RenderPrimitive) -> String {
    match primitive {
        RenderPrimitive::Line { start, end } => format!(
            "  <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"black\" />\n",
            start.0, -start.1, end.0, -end.1
        ),
        RenderPrimitive::Polyline { points, closed } => {
            let coords: Vec<String> = points.iter().map(|p| format!("{},{}", p.0, -p.1)).collect();
            let tag = if *closed { "polygon" } else { "polyline" };
            format!(
                "  <{tag} points=\"{}\" fill=\"none\" stroke=\"black\" />\n",
                coords.join(" ")
            )
        }
        RenderPrimitive::Rectangle {
            origin,
            width,
            height,
        } => format!(
            "  <rect x=\"{}\" y=\"{}\" width=\"{width}\" height=\"{height}\" fill=\"none\" stroke=\"black\" />\n",
            origin.0,
            -(origin.1 + height),
        ),
        RenderPrimitive::Circle { center, radius } => format!(
            "  <circle cx=\"{}\" cy=\"{}\" r=\"{radius}\" fill=\"none\" stroke=\"black\" />\n",
            center.0, -center.1,
        ),
        RenderPrimitive::Arc {
            center,
            radius,
            start_angle,
            sweep_angle,
        } => arc_path_svg(*center, *radius, *start_angle, *sweep_angle),
        RenderPrimitive::Text {
            origin,
            content,
            height,
        } => format!(
            "  <text x=\"{}\" y=\"{}\" font-size=\"{height}\">{}</text>\n",
            origin.0,
            -origin.1,
            escape_xml(content)
        ),
        RenderPrimitive::Dimension {
            kind,
            start,
            end,
            offset,
            tolerance,
        } => {
            let layout = cad_render::dimension_layout(*kind, *start, *end, *offset, tolerance);
            render_layout_svg(&layout)
        }
    }
}

/// Renders a project to an SVG document. Coordinates are flipped on Y so the
/// drawing displays right-side-up (SVG's Y axis points down; CAD's points
/// up). Dimension geometry comes from [`cad_render::dimension_layout`], the
/// same placement the canvas draws.
#[must_use]
pub fn export_svg(project: &Project) -> String {
    let primitives = cad_render::build_render_model(project);
    let (min_x, min_y, max_x, max_y) = bounds_of(&primitives).unwrap_or((0.0, 0.0, 100.0, 100.0));
    let width = (max_x - min_x).max(1.0);
    let height = (max_y - min_y).max(1.0);
    let view_box_y = -max_y;

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{min_x} {view_box_y} {width} {height}\">\n"
    );
    for primitive in &primitives {
        svg.push_str(&render_primitive_svg(primitive));
    }
    svg.push_str("</svg>\n");
    svg
}

/// Renders `project` to SVG and writes it to `path`. This is a derived
/// export, not the project's source of truth, so it is written directly
/// without the temp-file/backup pipeline used by [`save_project`].
///
/// # Errors
///
/// Returns an I/O error if the file cannot be written.
pub fn save_svg(project: &Project, path: &Path) -> Result<(), IoError> {
    fs::write(path, export_svg(project))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{
        Circle, Dimension, DimensionId, DimensionKind, DimensionTolerance, Entity, EntityGeometry,
        EntityId, Layer, LayerId, LengthMm, Line, Point2, DEFAULT_LAYER_ID,
    };
    use std::sync::atomic::AtomicU64;

    /// The drawing committed at `fixtures/d0/baseline.cadproj`.
    /// A 100 mm line and a circle on the default layer, plus an empty
    /// annotations layer. This is the D0 sample, not a product template.
    fn baseline_project() -> Project {
        let mut project = Project::default();
        project
            .drawing
            .add_layer(Layer::new(LayerId::new(1), "annotations"))
            .unwrap();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(1),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Line(Line {
                    start: Point2::new(0.0, 0.0),
                    end: Point2::new(100.0, 0.0),
                }),
            })
            .unwrap();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(2),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Circle(Circle {
                    center: Point2::new(50.0, 30.0),
                    radius: LengthMm(10.0),
                }),
            })
            .unwrap();
        project
    }

    fn baseline_fixture_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/d0/baseline.cadproj")
    }

    #[test]
    fn d0_baseline_fixture_round_trips() {
        let path = baseline_fixture_path();
        let loaded = load_project(&path).unwrap();
        let expected = baseline_project();
        assert_eq!(loaded, expected);
        assert_eq!(loaded.drawing.entities.len(), 2);
        assert_eq!(loaded.drawing.layers.len(), 2);

        let dir = temp_dir();
        let saved = dir.join("baseline.cadproj");
        save_project(&loaded, &saved).unwrap();
        let again = load_project(&saved).unwrap();
        assert_eq!(again, expected);

        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"schema_version\": 1"));
        assert!(raw.contains("\"units\": \"millimeter\""));

        fs::remove_dir_all(&dir).ok();
    }

    /// Rewrites `fixtures/d0/baseline.cadproj` from [`baseline_project`].
    /// Not part of `cargo test --workspace`. Run with:
    /// `cargo test -p cad_io --lib regenerate_d0_baseline_fixture -- --ignored`
    #[test]
    #[ignore = "rewrites the committed schema v1 fixture"]
    fn regenerate_d0_baseline_fixture() {
        let path = baseline_fixture_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        save_project(&baseline_project(), &path).unwrap();
        if let Some(parent) = path.parent() {
            fs::remove_dir_all(parent.join("backups")).ok();
        }
    }

    static TEST_DIR_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = TEST_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cad_studio_io_test_{nanos}_{seq}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_project() -> Project {
        let mut project = Project::default();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(1),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Line(Line {
                    start: Point2::new(0.0, 0.0),
                    end: Point2::new(10.0, 0.0),
                }),
            })
            .unwrap();
        project
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        let project = sample_project();

        save_project(&project, &path).unwrap();
        let loaded = load_project(&path).unwrap();
        assert_eq!(loaded, project);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_rejects_invalid_project_and_writes_nothing() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        let mut project = Project::default();
        project.drawing.entities.push(Entity {
            id: EntityId::new(1),
            layer_id: LayerId::new(99),
            geometry: EntityGeometry::Line(Line {
                start: Point2::new(0.0, 0.0),
                end: Point2::new(1.0, 0.0),
            }),
        });

        let result = save_project(&project, &path);
        assert!(matches!(result, Err(IoError::Validation(_))));
        assert!(!path.exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn load_rejects_unsupported_schema_version() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        fs::write(
            &path,
            r#"{"schema_version":999,"units":"millimeter","project":{"id":0,"drawing":{"id":0,"entities":[],"layers":[{"id":0,"name":"0","visible":true,"locked":false}],"dimensions":[]}}}"#,
        )
        .unwrap();

        let result = load_project(&path);
        assert!(matches!(
            result,
            Err(IoError::UnsupportedSchemaVersion(999))
        ));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn autosave_path_uses_autosave_suffix() {
        let path = Path::new("house.cadproj");
        assert_eq!(autosave_path(path), Path::new("house.autosave.cadproj"));
    }

    #[test]
    fn save_creates_a_backup_file() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        save_project(&sample_project(), &path).unwrap();

        let backups_dir = dir.join("backups");
        let backups: Vec<_> = fs::read_dir(&backups_dir).unwrap().collect();
        assert_eq!(backups.len(), 1);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn latest_backup_finds_the_most_recent_one() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        let project = sample_project();
        save_project(&project, &path).unwrap();
        save_project(&project, &path).unwrap();

        let found = latest_backup(&path);
        assert!(found.is_some());
        assert!(found.unwrap().starts_with(dir.join("backups")));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn latest_backup_is_none_when_no_backups_exist() {
        let dir = temp_dir();
        let path = dir.join("untouched.cadproj");
        assert!(latest_backup(&path).is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn backups_are_pruned_to_max_count() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        let project = sample_project();
        for _ in 0..(MAX_BACKUPS + 3) {
            save_project(&project, &path).unwrap();
        }

        let backups_dir = dir.join("backups");
        let backups: Vec<_> = fs::read_dir(&backups_dir).unwrap().collect();
        assert_eq!(backups.len(), MAX_BACKUPS);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_svg_contains_expected_elements() {
        let svg = export_svg(&sample_project());
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<line"));
        assert!(svg.ends_with("</svg>\n"));
    }

    #[test]
    fn export_svg_skips_entities_on_hidden_layers() {
        let mut project = Project::default();
        let hidden = LayerId::new(1);
        let mut layer = Layer::new(hidden, "hidden");
        layer.visible = false;
        project.drawing.add_layer(layer).unwrap();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(1),
                layer_id: hidden,
                geometry: EntityGeometry::Line(Line {
                    start: Point2::new(0.0, 0.0),
                    end: Point2::new(1.0, 1.0),
                }),
            })
            .unwrap();

        assert!(!export_svg(&project).contains("<line"));
    }

    #[test]
    fn svg_sweep_flag_matches_cad_ccw_convention() {
        assert_eq!(svg_sweep_flag(1.0), 0);
        assert_eq!(svg_sweep_flag(-1.0), 1);
    }

    #[test]
    fn svg_large_arc_flag_reflects_sweep_magnitude() {
        assert_eq!(svg_large_arc_flag(std::f64::consts::PI * 1.5), 1);
        assert_eq!(svg_large_arc_flag(std::f64::consts::FRAC_PI_2), 0);
    }

    #[test]
    fn v1_linear_dimension_promotes_without_rewriting_the_file() {
        let dir = temp_dir();
        let path = dir.join("v1.cadproj");
        let raw = r#"{
  "schema_version": 1,
  "units": "millimeter",
  "project": {
    "id": 0,
    "drawing": {
      "id": 0,
      "entities": [],
      "layers": [{"id": 0, "name": "0", "visible": true, "locked": false}],
      "dimensions": [{
        "id": 1,
        "kind": "linear",
        "start": {"x": 0.0, "y": 0.0},
        "end": {"x": 100.0, "y": 20.0},
        "offset": 10.0,
        "layer_id": 0
      }]
    }
  }
}"#;
        fs::write(&path, raw).unwrap();
        let loaded = load_project_with_report(&path).unwrap();
        assert_eq!(loaded.migrated_linear_dimensions, 1);
        assert_eq!(
            loaded.project.drawing.dimensions[0].kind,
            DimensionKind::Horizontal
        );
        assert_eq!(
            loaded.project.drawing.dimensions[0].tolerance,
            DimensionTolerance::None
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), raw);

        save_project(&loaded.project, &path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("\"schema_version\": 2"));
        assert!(saved.contains("\"kind\": \"horizontal\""));
        let again = load_project(&path).unwrap();
        assert_eq!(again.drawing.dimensions[0].kind, DimensionKind::Horizontal);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn svg_uses_the_same_dimension_line_as_the_layout() {
        let mut project = Project::default();
        project
            .drawing
            .add_dimension(Dimension {
                id: DimensionId::new(1),
                kind: DimensionKind::Horizontal,
                start: Point2::new(0.0, 0.0),
                end: Point2::new(100.0, 0.0),
                offset: LengthMm(10.0),
                tolerance: DimensionTolerance::Symmetric {
                    plus_minus: LengthMm(0.2),
                },
                layer_id: DEFAULT_LAYER_ID,
            })
            .unwrap();
        let svg = export_svg(&project);
        assert!(svg.contains("x1=\"0\" y1=\"-10\" x2=\"100\" y2=\"-10\""));
        assert!(svg.contains("100.00 ±0.20"));
        assert!(svg.contains("x1=\"0\" y1=\"-1\" x2=\"0\" y2=\"-12\""));
    }
}
