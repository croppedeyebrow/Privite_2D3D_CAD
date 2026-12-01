//! ASCII DXF R12 subset.
//!
//! The adapter reads and writes `LINE`, `CIRCLE`, `ARC`, and `LAYER`.
//! Everything else stays out of the drawing and is counted in a loss table.
//! A `.cadproj` file is never rewritten by these functions.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use cad_core::{
    AngleRad, Arc, Circle, Entity, EntityGeometry, EntityId, Layer, LayerId, LengthMm, Line,
    Point2, Project,
};
use cad_geometry::{validate_arc, validate_circle, validate_line};

use crate::IoError;

const MAX_DXF_BYTES: usize = 8 * 1024 * 1024;
const MAX_DXF_RECORDS: usize = 100_000;

/// Counts of project objects left out of a DXF file, and DXF entities left
/// out of a project. Keys are geometry names or DXF entity type names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DxfLossReport {
    pub omitted: Vec<(String, u32)>,
    pub skipped: Vec<(String, u32)>,
}

impl DxfLossReport {
    /// Text table for the CLI. The supported records are named in the first line.
    #[must_use]
    pub fn table(&self) -> String {
        format!(
            "DXF R12 subset: LINE, CIRCLE, ARC, LAYER\nomitted {}\nskipped {}",
            format_counts(&self.omitted),
            format_counts(&self.skipped)
        )
    }
}

fn format_counts(items: &[(String, u32)]) -> String {
    if items.is_empty() {
        return "none".to_owned();
    }
    items
        .iter()
        .map(|(kind, count)| format!("{kind}={count}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Writes an ASCII DXF R12 subset. The native project file is not touched.
///
/// # Errors
///
/// Returns an I/O error when `path` cannot be written.
pub fn save_dxf(project: &Project, path: &Path) -> Result<DxfLossReport, IoError> {
    let (text, report) = project_to_dxf(project);
    fs::write(path, text)?;
    Ok(report)
}

/// Reads an ASCII DXF R12 subset into a new project.
///
/// # Errors
///
/// Returns [`IoError::Dxf`] when the file is binary, too large, or not paired
/// group codes. Returns [`IoError::Validation`] when the kept geometry fails
/// structural checks.
pub fn load_dxf(path: &Path) -> Result<(Project, DxfLossReport), IoError> {
    let bytes = fs::read(path)?;
    if bytes.len() > MAX_DXF_BYTES {
        return Err(IoError::Dxf(format!(
            "file is {} bytes; the limit is {MAX_DXF_BYTES}",
            bytes.len()
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| IoError::Dxf("file is not UTF-8 ASCII DXF".to_owned()))?;
    dxf_to_project(&text)
}

/// Builds the DXF text and the list of project objects that were not written.
#[must_use]
pub fn project_to_dxf(project: &Project) -> (String, DxfLossReport) {
    let mut omitted: BTreeMap<String, u32> = BTreeMap::new();
    let mut body = String::new();
    body.push_str(&pair(0, "SECTION"));
    body.push_str(&pair(2, "HEADER"));
    body.push_str(&pair(9, "$INSUNITS"));
    body.push_str(&pair(70, "4"));
    body.push_str(&pair(0, "ENDSEC"));
    body.push_str(&pair(0, "SECTION"));
    body.push_str(&pair(2, "TABLES"));
    body.push_str(&pair(0, "TABLE"));
    body.push_str(&pair(2, "LAYER"));
    body.push_str(&pair(70, project.drawing.layers.len().to_string()));
    for layer in &project.drawing.layers {
        body.push_str(&layer_record(layer));
    }
    body.push_str(&pair(0, "ENDTAB"));
    body.push_str(&pair(0, "ENDSEC"));
    body.push_str(&pair(0, "SECTION"));
    body.push_str(&pair(2, "ENTITIES"));
    for entity in &project.drawing.entities {
        match &entity.geometry {
            EntityGeometry::Line(line) => {
                body.push_str(&line_record(layer_name(project, entity.layer_id), line));
            }
            EntityGeometry::Circle(circle) => {
                body.push_str(&circle_record(layer_name(project, entity.layer_id), circle));
            }
            EntityGeometry::Arc(arc) => {
                body.push_str(&arc_record(layer_name(project, entity.layer_id), arc));
            }
            EntityGeometry::Polyline(_) => bump(&mut omitted, "polyline"),
            EntityGeometry::Rectangle(_) => bump(&mut omitted, "rectangle"),
            EntityGeometry::Text(_) => bump(&mut omitted, "text"),
        }
    }
    if !project.drawing.dimensions.is_empty() {
        omitted.insert(
            "dimension".to_owned(),
            u32::try_from(project.drawing.dimensions.len()).unwrap_or(u32::MAX),
        );
    }
    body.push_str(&pair(0, "ENDSEC"));
    body.push_str(&pair(0, "EOF"));
    let report = DxfLossReport {
        omitted: omitted.into_iter().collect(),
        skipped: Vec::new(),
    };
    (body, report)
}

/// Parses ASCII DXF text. Coordinates are stored as millimetres.
///
/// # Errors
///
/// See [`load_dxf`].
pub fn dxf_to_project(text: &str) -> Result<(Project, DxfLossReport), IoError> {
    if text.starts_with("AutoCAD Binary DXF") {
        return Err(IoError::Dxf(
            "binary DXF is outside the ASCII R12 subset".to_owned(),
        ));
    }
    if text.len() > MAX_DXF_BYTES {
        return Err(IoError::Dxf(format!(
            "text is {} bytes; the limit is {MAX_DXF_BYTES}",
            text.len()
        )));
    }
    let groups = group_codes(text)?;
    let mut skipped: BTreeMap<String, u32> = BTreeMap::new();
    let mut project = Project::default();
    let mut section = Section::None;
    let mut index = 0;
    let mut records = 0usize;
    while index < groups.len() {
        let group = &groups[index];
        if group.code == 0 && group.value == "SECTION" {
            let name = groups
                .get(index + 1)
                .filter(|item| item.code == 2)
                .map_or("", |item| item.value.as_str());
            section = match name {
                "HEADER" => Section::Header,
                "TABLES" => Section::Tables,
                "ENTITIES" => Section::Entities,
                _ => Section::Other,
            };
            index += if name.is_empty() { 1 } else { 2 };
            continue;
        }
        if group.code == 0 && group.value == "ENDSEC" {
            section = Section::None;
            index += 1;
            continue;
        }
        match section {
            Section::Header => {
                if group.code == 9 && group.value == "$INSUNITS" {
                    if let Some(units) = groups.get(index + 1).filter(|item| item.code == 70) {
                        if units.value != "0" && units.value != "4" {
                            bump(&mut skipped, "units");
                        }
                    }
                }
                index += 1;
            }
            Section::Tables if group.code == 0 && group.value == "LAYER" => {
                let (layer, next) = take_record(&groups, index);
                records += 1;
                if records > MAX_DXF_RECORDS {
                    return Err(IoError::Dxf(format!("more than {MAX_DXF_RECORDS} records")));
                }
                apply_layer(&mut project, layer);
                index = next;
            }
            Section::Entities if group.code == 0 && group.value != "ENDSEC" => {
                let entity_type = group.value.clone();
                let (record, next) = take_record(&groups, index);
                records += 1;
                if records > MAX_DXF_RECORDS {
                    return Err(IoError::Dxf(format!("more than {MAX_DXF_RECORDS} records")));
                }
                if !push_entity(&mut project, &entity_type, record) {
                    bump(&mut skipped, &entity_type);
                }
                index = next;
            }
            _ => index += 1,
        }
    }
    let report = project.drawing.validate();
    if report.has_errors() {
        return Err(IoError::Validation(report));
    }
    Ok((
        project,
        DxfLossReport {
            omitted: Vec::new(),
            skipped: skipped.into_iter().collect(),
        },
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    Header,
    Tables,
    Entities,
    Other,
}

struct Group {
    code: i32,
    value: String,
}

fn group_codes(text: &str) -> Result<Vec<Group>, IoError> {
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    if lines.len() < 2 {
        return Err(IoError::Dxf("file has no DXF group codes".to_owned()));
    }
    if !lines.len().is_multiple_of(2) {
        return Err(IoError::Dxf(
            "DXF group code is missing its value".to_owned(),
        ));
    }
    let mut groups = Vec::with_capacity(lines.len() / 2);
    for pair in lines.chunks_exact(2) {
        let code = pair[0]
            .trim()
            .parse::<i32>()
            .map_err(|_| IoError::Dxf(format!("invalid group code '{}'", pair[0])))?;
        groups.push(Group {
            code,
            value: pair[1].trim().to_owned(),
        });
    }
    Ok(groups)
}

fn take_record(groups: &[Group], start: usize) -> (&[Group], usize) {
    let mut index = start + 1;
    while index < groups.len() && groups[index].code != 0 {
        index += 1;
    }
    (&groups[start..index], index)
}

fn apply_layer(project: &mut Project, record: &[Group]) {
    let name = record
        .iter()
        .find(|group| group.code == 2)
        .map(|group| group.value.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "0".to_owned());
    let flags = record
        .iter()
        .find(|group| group.code == 70)
        .and_then(|group| group.value.parse::<i32>().ok())
        .unwrap_or(0);
    let color = record
        .iter()
        .find(|group| group.code == 62)
        .and_then(|group| group.value.parse::<i32>().ok())
        .unwrap_or(7);
    let visible = color >= 0 && flags & 1 == 0;
    let locked = flags & 4 != 0;
    if let Some(layer) = project
        .drawing
        .layers
        .iter_mut()
        .find(|layer| layer.name == name)
    {
        layer.visible = visible;
        layer.locked = locked;
        return;
    }
    let id = next_layer_id(project);
    let mut layer = Layer::new(id, name);
    layer.visible = visible;
    layer.locked = locked;
    let _ = project.drawing.add_layer(layer);
}

fn push_entity(project: &mut Project, entity_type: &str, record: &[Group]) -> bool {
    let layer_name = record
        .iter()
        .find(|group| group.code == 8)
        .map_or("0", |group| group.value.as_str());
    let layer_id = layer_id_by_name(project, layer_name);
    let geometry = match entity_type {
        "LINE" => line_from(record),
        "CIRCLE" => circle_from(record),
        "ARC" => arc_from(record),
        _ => None,
    };
    let Some(geometry) = geometry else {
        return false;
    };
    let id = EntityId::new(
        project
            .drawing
            .entities
            .iter()
            .map(|entity| entity.id.value())
            .max()
            .map_or(1, |max| max + 1),
    );
    project
        .drawing
        .add_entity(Entity {
            id,
            layer_id,
            geometry,
        })
        .is_ok()
}

fn line_from(record: &[Group]) -> Option<EntityGeometry> {
    let line = Line {
        start: Point2::new(number(record, 10)?, number(record, 20)?),
        end: Point2::new(number(record, 11)?, number(record, 21)?),
    };
    validate_line(&line).ok()?;
    Some(EntityGeometry::Line(line))
}

fn circle_from(record: &[Group]) -> Option<EntityGeometry> {
    let circle = Circle {
        center: Point2::new(number(record, 10)?, number(record, 20)?),
        radius: LengthMm(number(record, 40)?),
    };
    validate_circle(&circle).ok()?;
    Some(EntityGeometry::Circle(circle))
}

fn arc_from(record: &[Group]) -> Option<EntityGeometry> {
    let start = number(record, 50)?;
    let end = number(record, 51)?;
    let mut sweep = end - start;
    if sweep <= 1.0e-9 {
        sweep += 360.0;
    }
    let arc = Arc {
        center: Point2::new(number(record, 10)?, number(record, 20)?),
        radius: LengthMm(number(record, 40)?),
        start_angle: AngleRad(start.to_radians()),
        sweep_angle: AngleRad(sweep.to_radians()),
    };
    validate_arc(&arc).ok()?;
    Some(EntityGeometry::Arc(arc))
}

fn number(record: &[Group], code: i32) -> Option<f64> {
    record
        .iter()
        .find(|group| group.code == code)
        .and_then(|group| group.value.parse::<f64>().ok())
}

fn layer_id_by_name(project: &mut Project, name: &str) -> LayerId {
    if let Some(layer) = project
        .drawing
        .layers
        .iter()
        .find(|layer| layer.name == name)
    {
        return layer.id;
    }
    let id = next_layer_id(project);
    let _ = project.drawing.add_layer(Layer::new(id, name));
    id
}

fn next_layer_id(project: &Project) -> LayerId {
    let max = project
        .drawing
        .layers
        .iter()
        .map(|layer| layer.id.value())
        .max()
        .unwrap_or(0);
    LayerId::new(max + 1)
}

fn layer_name(project: &Project, id: LayerId) -> String {
    project
        .drawing
        .layers
        .iter()
        .find(|layer| layer.id == id)
        .map(|layer| layer.name.replace(['\n', '\r'], " "))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "0".to_owned())
}

fn layer_record(layer: &Layer) -> String {
    let flags = if layer.locked { 4 } else { 0 };
    let color = if layer.visible { 7 } else { -7 };
    format!(
        "{}{}{}{}",
        pair(0, "LAYER"),
        pair(2, layer.name.replace(['\n', '\r'], " ")),
        pair(70, flags.to_string()),
        pair(62, color.to_string())
    )
}

fn line_record(layer: String, line: &Line) -> String {
    format!(
        "{}{}{}{}{}{}{}",
        pair(0, "LINE"),
        pair(8, layer),
        pair(10, num(line.start.x.0)),
        pair(20, num(line.start.y.0)),
        pair(11, num(line.end.x.0)),
        pair(21, num(line.end.y.0)),
        ""
    )
}

fn circle_record(layer: String, circle: &Circle) -> String {
    format!(
        "{}{}{}{}{}",
        pair(0, "CIRCLE"),
        pair(8, layer),
        pair(10, num(circle.center.x.0)),
        pair(20, num(circle.center.y.0)),
        pair(40, num(circle.radius.0))
    )
}

fn arc_record(layer: String, arc: &Arc) -> String {
    let start = arc.start_angle.0.to_degrees();
    let sweep = arc.sweep_angle.0.to_degrees();
    let (start, end) = if sweep >= 0.0 {
        (start, start + sweep)
    } else {
        (start + sweep, start)
    };
    format!(
        "{}{}{}{}{}{}{}",
        pair(0, "ARC"),
        pair(8, layer),
        pair(10, num(arc.center.x.0)),
        pair(20, num(arc.center.y.0)),
        pair(40, num(arc.radius.0)),
        pair(50, num(start)),
        pair(51, num(end))
    )
}

fn num(value: f64) -> String {
    format!("{value:.12}")
}

fn pair(code: i32, value: impl std::fmt::Display) -> String {
    format!("{code}\n{value}\n")
}

fn bump(map: &mut BTreeMap<String, u32>, kind: &str) {
    *map.entry(kind.to_owned()).or_insert(0) += 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{
        Dimension, DimensionId, DimensionKind, DimensionTolerance, Polyline, Rectangle, Text,
        DEFAULT_LAYER_ID,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
    }

    fn sample_project() -> Project {
        let mut project = Project::default();
        let notes = LayerId::new(1);
        let mut layer = Layer::new(notes, "notes");
        layer.visible = false;
        layer.locked = true;
        project.drawing.add_layer(layer).unwrap();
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
            .drawing
            .add_entity(Entity {
                id: EntityId::new(3),
                layer_id: notes,
                geometry: EntityGeometry::Arc(Arc {
                    center: Point2::new(0.0, 0.0),
                    radius: LengthMm(5.0),
                    start_angle: AngleRad(0.0),
                    sweep_angle: AngleRad(std::f64::consts::FRAC_PI_2),
                }),
            })
            .unwrap();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(4),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Polyline(Polyline {
                    points: vec![Point2::new(0.0, 0.0), Point2::new(1.0, 1.0)],
                    closed: false,
                }),
            })
            .unwrap();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(5),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Rectangle(Rectangle {
                    origin: Point2::new(0.0, 0.0),
                    width: LengthMm(2.0),
                    height: LengthMm(3.0),
                }),
            })
            .unwrap();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(6),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Text(Text {
                    origin: Point2::new(1.0, 1.0),
                    content: "A".to_owned(),
                    height: LengthMm(2.5),
                }),
            })
            .unwrap();
        project
            .drawing
            .add_dimension(Dimension {
                id: DimensionId::new(1),
                kind: DimensionKind::Horizontal,
                start: Point2::new(0.0, 0.0),
                end: Point2::new(100.0, 0.0),
                offset: LengthMm(10.0),
                tolerance: DimensionTolerance::None,
                layer_id: DEFAULT_LAYER_ID,
            })
            .unwrap();
        project
    }

    #[test]
    fn line_circle_arc_and_layer_round_trip() {
        let project = sample_project();
        let (text, report) = project_to_dxf(&project);
        assert!(text.contains("LINE"));
        assert!(text.contains("CIRCLE"));
        assert!(text.contains("ARC"));
        assert!(text.contains("notes"));
        let table = report.table();
        assert!(table.contains("omitted dimension=1 polyline=1 rectangle=1 text=1"));
        assert!(table.contains("skipped none"));

        let (loaded, imported) = dxf_to_project(&text).unwrap();
        assert_eq!(imported.skipped, Vec::<(String, u32)>::new());
        assert_eq!(loaded.drawing.entities.len(), 3);
        let EntityGeometry::Line(line) = &loaded.drawing.entities[0].geometry else {
            panic!("expected a line");
        };
        close(line.end.x.0, 100.0);
        let EntityGeometry::Circle(circle) = &loaded.drawing.entities[1].geometry else {
            panic!("expected a circle");
        };
        close(circle.radius.0, 10.0);
        let EntityGeometry::Arc(arc) = &loaded.drawing.entities[2].geometry else {
            panic!("expected an arc");
        };
        close(arc.sweep_angle.0.to_degrees(), 90.0);
        let notes = loaded
            .drawing
            .layers
            .iter()
            .find(|layer| layer.name == "notes")
            .unwrap();
        assert!(!notes.visible);
        assert!(notes.locked);
        assert_eq!(loaded.drawing.entities[2].layer_id, notes.id);
        assert!(loaded.drawing.dimensions.is_empty());
    }

    #[test]
    fn unknown_entity_is_counted_and_a_line_is_kept() {
        let text = "\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\n0\n10\n0\n20\n0\n11\n5\n21\n0\n\
0\nSPLINE\n8\n0\n\
0\nENDSEC\n0\nEOF\n";
        let (project, report) = dxf_to_project(text).unwrap();
        assert_eq!(project.drawing.entities.len(), 1);
        assert_eq!(report.skipped, vec![("SPLINE".to_owned(), 1)]);
        assert!(report.table().contains("skipped SPLINE=1"));
    }

    #[test]
    fn binary_dxf_is_rejected() {
        let error = dxf_to_project("AutoCAD Binary DXF\n").unwrap_err();
        assert!(matches!(error, IoError::Dxf(_)));
    }

    #[test]
    fn save_dxf_leaves_the_native_file_unchanged() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("cad_dxf_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let native = dir.join("drawing.cadproj");
        let dxf = dir.join("drawing.dxf");
        crate::save_project(&sample_project(), &native).unwrap();
        let before = fs::read(&native).unwrap();
        let report = save_dxf(&sample_project(), &dxf).unwrap();
        assert!(report.table().contains("polyline=1"));
        assert_eq!(fs::read(&native).unwrap(), before);
        let _ = fs::remove_dir_all(&dir);
    }
}
