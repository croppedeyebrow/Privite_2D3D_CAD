#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cad_core::Project;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "--help".to_owned());

    match run(&command, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        "cad_cli commands:\n\
         \x20 validate <path.cadproj>\n\
         \x20 export <path.cadproj> [output.svg]\n\
         \x20 export-dxf <in.cadproj> <out.dxf>\n\
         \x20 import-dxf <in.dxf> <out.cadproj>\n\
         \x20 batch-export <directory>\n\
         \x20 inspect <path.cadproj>\n\
         \x20 recover <path.cadproj>\n\
         \x20 run <in.cadproj> <out.cadproj> line|circle|polyline|move|dimension|undo ..."
    );
}

fn run(command: &str, args: impl Iterator<Item = String>) -> Result<(), String> {
    match command {
        "--help" | "help" => {
            print_help();
            Ok(())
        }
        "validate" => run_validate(args),
        "export" => run_export(args),
        "export-dxf" => run_export_dxf(args),
        "import-dxf" => run_import_dxf(args),
        "batch-export" => run_batch_export(args),
        "inspect" => run_inspect(args),
        "recover" => run_recover(args),
        "run" => run_script(args),
        other => Err(format!("unknown command '{other}' (see --help)")),
    }
}

fn next_arg(args: &mut impl Iterator<Item = String>, usage: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("usage: cad_cli {usage}"))
}

fn run_validate(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path = next_arg(&mut args, "validate <path.cadproj>")?;
    let project =
        cad_io::load_project(Path::new(&path)).map_err(|e| format!("INVALID: {path}: {e}"))?;
    println!(
        "OK: {path} is valid ({} entities, {} layers, {} dimensions)",
        project.drawing.entities.len(),
        project.drawing.layers.len(),
        project.drawing.dimensions.len()
    );
    Ok(())
}

fn run_export(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path = next_arg(&mut args, "export <path.cadproj> [output.svg]")?;
    let out_path = args
        .next()
        .map_or_else(|| Path::new(&path).with_extension("svg"), PathBuf::from);

    let project = cad_io::load_project(Path::new(&path))
        .map_err(|e| format!("failed to load {path}: {e}"))?;
    cad_io::save_svg(&project, &out_path)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;
    println!("exported {path} -> {}", out_path.display());
    Ok(())
}

fn run_export_dxf(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path = next_arg(&mut args, "export-dxf <in.cadproj> <out.dxf>")?;
    let out_path = next_arg(&mut args, "export-dxf <in.cadproj> <out.dxf>")?;
    let project = cad_io::load_project(Path::new(&path))
        .map_err(|error| format!("failed to load {path}: {error}"))?;
    let report = cad_io::save_dxf(&project, Path::new(&out_path))
        .map_err(|error| format!("failed to write {out_path}: {error}"))?;
    println!("{}", report.table());
    println!("exported {path} -> {out_path}");
    Ok(())
}

fn run_import_dxf(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path = next_arg(&mut args, "import-dxf <in.dxf> <out.cadproj>")?;
    let out_path = next_arg(&mut args, "import-dxf <in.dxf> <out.cadproj>")?;
    let (project, report) = cad_io::load_dxf(Path::new(&path))
        .map_err(|error| format!("failed to read {path}: {error}"))?;
    cad_io::save_project(&project, Path::new(&out_path))
        .map_err(|error| format!("failed to write {out_path}: {error}"))?;
    println!("{}", report.table());
    println!("imported {path} -> {out_path}");
    Ok(())
}

fn run_batch_export(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let dir = next_arg(&mut args, "batch-export <directory>")?;
    let report = cad_batch::export_svg_dir(Path::new(&dir));
    println!(
        "batch-export: {} exported, {} failed",
        report.processed, report.failed
    );
    for failed_path in &report.failed_paths {
        eprintln!("  failed: {}", failed_path.display());
    }
    if report.failed > 0 {
        return Err(format!("{} file(s) failed to export", report.failed));
    }
    Ok(())
}

fn run_inspect(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path = next_arg(&mut args, "inspect <path.cadproj>")?;
    let project = cad_io::load_project(Path::new(&path))
        .map_err(|e| format!("failed to load {path}: {e}"))?;

    println!("project id: {}", project.id);
    println!("drawing id: {}", project.drawing.id);
    println!("layers: {}", project.drawing.layers.len());
    for layer in &project.drawing.layers {
        println!(
            "  - {} (visible={}, locked={})",
            layer.name, layer.visible, layer.locked
        );
    }
    println!("entities: {}", project.drawing.entities.len());
    println!("dimensions: {}", project.drawing.dimensions.len());
    Ok(())
}

/// Replays named commands onto a copy of `input` and writes `output`.
/// The input file is never modified. A failed command writes nothing.
fn run_script(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let input = next_arg(&mut args, "run <in.cadproj> <out.cadproj> <commands...>")?;
    let output = next_arg(&mut args, "run <in.cadproj> <out.cadproj> <commands...>")?;
    let words: Vec<String> = args.collect();
    let borrowed: Vec<&str> = words.iter().map(String::as_str).collect();
    let commands = cad_command::parse_script(borrowed)
        .map_err(|message| format!("could not parse commands: {message}"))?;

    let mut project = cad_io::load_project(Path::new(&input))
        .map_err(|e| format!("failed to load {input}: {e}"))?;
    cad_command::apply_script(&mut project, &commands)
        .map_err(|e| format!("command failed, {output} was not written: {e}"))?;
    cad_io::save_project(&project, Path::new(&output))
        .map_err(|e| format!("failed to write {output}: {e}"))?;
    println!("ran {} command(s): {input} -> {output}", commands.len());
    Ok(())
}

fn run_recover(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path_str = next_arg(&mut args, "recover <path.cadproj>")?;
    let path = Path::new(&path_str);

    if cad_io::load_project(path).is_ok() {
        println!("{path_str} already loads without errors; no recovery needed.");
        return Ok(());
    }

    let autosave = cad_io::autosave_path(path);
    if let Ok(project) = cad_io::load_project(&autosave) {
        return finish_recovery(&project, path, &autosave);
    }

    match cad_io::latest_backup(path) {
        Some(backup_path) => match cad_io::load_project(&backup_path) {
            Ok(project) => finish_recovery(&project, path, &backup_path),
            Err(e) => Err(format!(
                "backup {} also failed to load: {e}",
                backup_path.display()
            )),
        },
        None => Err(format!(
            "no autosave or backup found for {path_str}; nothing to recover from"
        )),
    }
}

/// Writes the recovered project to `<name>.recovered.cadproj`. The original
/// file at `original` is never overwritten — recovery always produces a new
/// file so the user can compare and decide
/// (`05_데이터베이스_파일저장_영속_설계.md` 3절: "Restore는 사용자 승인 후
/// `Recovered Copy` 이름으로 열고 원본 자동 덮어쓰기 금지").
fn finish_recovery(project: &Project, original: &Path, source: &Path) -> Result<(), String> {
    let recovered_path = original.with_extension("recovered.cadproj");
    cad_io::save_project(project, &recovered_path).map_err(|e| {
        format!(
            "recovered project from {} but failed to write {}: {e}",
            source.display(),
            recovered_path.display()
        )
    })?;
    println!(
        "recovered from {} -> wrote {} (original left untouched)",
        source.display(),
        recovered_path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{
        DimensionKind, Entity, EntityGeometry, EntityId, Line, Point2, DEFAULT_LAYER_ID,
    };
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_DIR_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = TEST_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cad_studio_cli_test_{nanos}_{seq}"));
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

    fn args(values: &[&str]) -> impl Iterator<Item = String> {
        values
            .iter()
            .map(|s| (*s).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn validate_succeeds_for_a_valid_project() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        cad_io::save_project(&sample_project(), &path).unwrap();

        let result = run_validate(args(&[path.to_str().unwrap()]));
        assert!(result.is_ok());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn validate_fails_for_a_missing_file() {
        let result = run_validate(args(&["this/does/not/exist.cadproj"]));
        assert!(result.is_err());
    }

    #[test]
    fn export_writes_an_svg_file() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        cad_io::save_project(&sample_project(), &path).unwrap();

        let result = run_export(args(&[path.to_str().unwrap()]));
        assert!(result.is_ok());
        assert!(dir.join("test.svg").exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn inspect_succeeds_for_a_valid_project() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        cad_io::save_project(&sample_project(), &path).unwrap();

        let result = run_inspect(args(&[path.to_str().unwrap()]));
        assert!(result.is_ok());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_reports_no_action_when_original_is_valid() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        cad_io::save_project(&sample_project(), &path).unwrap();

        let result = run_recover(args(&[path.to_str().unwrap()]));
        assert!(result.is_ok());
        assert!(!dir.join("test.recovered.cadproj").exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_falls_back_to_autosave_without_touching_the_original() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        cad_io::autosave_project(&sample_project(), &path).unwrap();

        let result = run_recover(args(&[path.to_str().unwrap()]));
        assert!(result.is_ok());
        assert!(!path.exists());
        assert!(dir.join("test.recovered.cadproj").exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_falls_back_to_latest_backup_when_autosave_is_missing() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");
        let project = sample_project();
        cad_io::save_project(&project, &path).unwrap();
        fs::remove_file(&path).unwrap();

        let result = run_recover(args(&[path.to_str().unwrap()]));
        assert!(result.is_ok());
        assert!(dir.join("test.recovered.cadproj").exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recover_fails_when_nothing_can_be_found() {
        let dir = temp_dir();
        let path = dir.join("test.cadproj");

        let result = run_recover(args(&[path.to_str().unwrap()]));
        assert!(result.is_err());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn batch_export_reports_success_for_a_directory_of_valid_projects() {
        let dir = temp_dir();
        cad_io::save_project(&sample_project(), &dir.join("a.cadproj")).unwrap();

        let result = run_batch_export(args(&[dir.to_str().unwrap()]));
        assert!(result.is_ok());
        assert!(dir.join("a.svg").exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unknown_command_is_an_error() {
        let result = run("does-not-exist", args(&[]));
        assert!(result.is_err());
    }

    #[test]
    fn run_replays_line_circle_move_and_undo() {
        let dir = temp_dir();
        let input = dir.join("in.cadproj");
        let output = dir.join("out.cadproj");
        cad_io::save_project(&Project::default(), &input).unwrap();

        let result = run(
            "run",
            args(&[
                input.to_str().unwrap(),
                output.to_str().unwrap(),
                "line",
                "1",
                "0",
                "0",
                "100",
                "0",
                "circle",
                "2",
                "50",
                "30",
                "10",
                "move",
                "1",
                "5",
                "0",
                "undo",
            ]),
        );
        assert!(result.is_ok(), "{result:?}");

        let loaded = cad_io::load_project(&output).unwrap();
        let mut expected = Project::default();
        let script = cad_command::parse_script([
            "line", "1", "0", "0", "100", "0", "circle", "2", "50", "30", "10", "move", "1", "5",
            "0", "undo",
        ])
        .unwrap();
        cad_command::apply_script(&mut expected, &script).unwrap();
        assert_eq!(loaded.drawing, expected.drawing);
        assert_eq!(loaded.drawing.entities.len(), 2);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn run_replays_a_closed_polyline() {
        let dir = temp_dir();
        let input = dir.join("in.cadproj");
        let output = dir.join("out.cadproj");
        cad_io::save_project(&Project::default(), &input).unwrap();

        let result = run(
            "run",
            args(&[
                input.to_str().unwrap(),
                output.to_str().unwrap(),
                "polyline",
                "1",
                "closed",
                "3",
                "0",
                "0",
                "30",
                "0",
                "30",
                "40",
            ]),
        );
        assert!(result.is_ok(), "{result:?}");
        let loaded = cad_io::load_project(&output).unwrap();
        assert_eq!(
            loaded.drawing.entities[0].geometry,
            EntityGeometry::Polyline(cad_core::Polyline {
                points: vec![
                    Point2::new(0.0, 0.0),
                    Point2::new(30.0, 0.0),
                    Point2::new(30.0, 40.0),
                ],
                closed: true,
            })
        );

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn r1_edits_the_example_drawing_saves_it_and_exports_svg() {
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/d0/baseline.cadproj");
        let original = fs::read(&fixture).unwrap();
        let dir = temp_dir();
        let output = dir.join("edited.cadproj");
        let svg_path = dir.join("edited.svg");
        let script = [
            "line",
            "3",
            "0",
            "0",
            "0",
            "60",
            "dimension",
            "horizontal",
            "1",
            "0",
            "0",
            "100",
            "0",
            "10",
        ];

        let mut run_args = vec![
            fixture.to_str().unwrap().to_owned(),
            output.to_str().unwrap().to_owned(),
        ];
        run_args.extend(script.iter().map(|word| (*word).to_owned()));
        let result = run("run", run_args.into_iter());
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(fs::read(&fixture).unwrap(), original);

        let loaded = cad_io::load_project(&output).unwrap();
        let mut expected = cad_io::load_project(&fixture).unwrap();
        cad_command::apply_script(&mut expected, &cad_command::parse_script(script).unwrap())
            .unwrap();
        assert_eq!(loaded.drawing, expected.drawing);
        assert!(loaded
            .drawing
            .entities
            .iter()
            .any(|entity| entity.id == EntityId::new(1)));
        assert!(loaded
            .drawing
            .entities
            .iter()
            .any(|entity| entity.id == EntityId::new(2)));
        assert_eq!(loaded.drawing.entities.len(), 3);
        assert_eq!(loaded.drawing.dimensions.len(), 1);
        assert_eq!(loaded.drawing.dimensions[0].kind, DimensionKind::Horizontal);

        let exported = run(
            "export",
            args(&[output.to_str().unwrap(), svg_path.to_str().unwrap()]),
        );
        assert!(exported.is_ok(), "{exported:?}");
        let svg = fs::read_to_string(&svg_path).unwrap();
        assert!(svg.contains("x1=\"0\" y1=\"-10\" x2=\"100\" y2=\"-10\""));
        assert!(svg.contains("100.00"));
        assert!(svg.contains("x1=\"0\" y1=\"-0\" x2=\"0\" y2=\"-60\""));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn run_leaves_files_untouched_when_a_command_fails() {
        let dir = temp_dir();
        let input = dir.join("in.cadproj");
        let output = dir.join("out.cadproj");
        cad_io::save_project(&Project::default(), &input).unwrap();
        let original = fs::read(&input).unwrap();

        let result = run(
            "run",
            args(&[
                input.to_str().unwrap(),
                output.to_str().unwrap(),
                "move",
                "1",
                "1",
                "0",
            ]),
        );
        assert!(result.is_err());
        assert!(!output.exists());
        assert_eq!(fs::read(&input).unwrap(), original);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_dxf_keeps_the_native_file_and_import_reads_the_line() {
        let dir = temp_dir();
        let native = dir.join("in.cadproj");
        let dxf = dir.join("out.dxf");
        let back = dir.join("back.cadproj");
        let mut project = Project::default();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(1),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Line(Line {
                    start: Point2::new(0.0, 0.0),
                    end: Point2::new(12.0, 0.0),
                }),
            })
            .unwrap();
        cad_io::save_project(&project, &native).unwrap();
        let original = fs::read(&native).unwrap();

        let exported = run(
            "export-dxf",
            args(&[native.to_str().unwrap(), dxf.to_str().unwrap()]),
        );
        assert!(exported.is_ok(), "{exported:?}");
        assert_eq!(fs::read(&native).unwrap(), original);

        let imported = run(
            "import-dxf",
            args(&[dxf.to_str().unwrap(), back.to_str().unwrap()]),
        );
        assert!(imported.is_ok(), "{imported:?}");
        let loaded = cad_io::load_project(&back).unwrap();
        assert_eq!(loaded.drawing.entities.len(), 1);

        fs::remove_dir_all(&dir).ok();
    }
}
