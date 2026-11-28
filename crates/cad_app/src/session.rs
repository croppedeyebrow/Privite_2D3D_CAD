//! The drawing that is open in the GUI, and the file it belongs to.
//!
//! Commands still change the [`Project`](cad_core::Project). This type only
//! remembers the path, whether that file is behind the drawing, and when the
//! autosave copy was last written.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cad_core::Project;
use cad_io::IoError;

/// How long a dirty, already-saved document waits between autosave copies.
pub const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);

/// Open document plus the path of its `.cadproj`, if it has been saved.
pub struct DocumentSession {
    pub project: Project,
    pub path: Option<PathBuf>,
    dirty: bool,
    /// v1 `linear` dimensions promoted while opening. Cleared after a successful save.
    migrated_linear_dimensions: u32,
    /// True after an autosave of the current edits, until the next edit or save.
    autosaved: bool,
    last_autosave_attempt: Option<Instant>,
}

impl DocumentSession {
    /// An empty drawing with no file yet. Nothing needs saving.
    #[must_use]
    pub fn blank() -> Self {
        Self {
            project: Project::default(),
            path: None,
            dirty: false,
            migrated_linear_dimensions: 0,
            autosaved: false,
            last_autosave_attempt: None,
        }
    }

    /// Loads `path` and treats that file as the current save target.
    ///
    /// # Errors
    ///
    /// Returns the [`cad_io`] error when the file cannot be read or validated.
    /// The caller keeps its previous session in that case.
    pub fn open(path: &Path) -> Result<Self, IoError> {
        let loaded = cad_io::load_project_with_report(path)?;
        let migrated = loaded.migrated_linear_dimensions;
        Ok(Self {
            project: loaded.project,
            path: Some(path.to_path_buf()),
            dirty: migrated > 0,
            migrated_linear_dimensions: migrated,
            autosaved: false,
            last_autosave_attempt: None,
        })
    }

    /// How many schema v1 linear dimensions were promoted on open.
    #[must_use]
    pub fn migrated_linear_dimensions(&self) -> u32 {
        self.migrated_linear_dimensions
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the open file as behind the in-memory drawing.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.autosaved = false;
    }

    /// Status for the window and the status bar.
    #[must_use]
    pub fn save_label(&self) -> &'static str {
        if self.path.is_none() && !self.dirty {
            "새 문서"
        } else if self.dirty && self.autosaved {
            "자동저장됨"
        } else if self.dirty {
            "수정됨"
        } else {
            "저장됨"
        }
    }

    /// Writes the drawing to its current path.
    ///
    /// # Errors
    ///
    /// Returns [`IoError`] when there is no path yet, or when [`cad_io::save_project`]
    /// fails. A failure leaves `path`, the dirty flag, and the existing file unchanged.
    pub fn save(&mut self) -> Result<(), IoError> {
        let Some(path) = self.path.clone() else {
            return Err(IoError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "document has no path; choose a file before saving",
            )));
        };
        self.save_to(&path)
    }

    /// Writes the drawing to `path` and, on success, makes that the current file.
    ///
    /// # Errors
    ///
    /// Returns the [`cad_io`] error. The previous path and file stay in place.
    pub fn save_to(&mut self, path: &Path) -> Result<(), IoError> {
        cad_io::save_project(&self.project, path)?;
        self.path = Some(path.to_path_buf());
        self.dirty = false;
        self.migrated_linear_dimensions = 0;
        self.autosaved = false;
        Ok(())
    }

    /// Writes `name.autosave.cadproj` beside the current file when the drawing
    /// is dirty and `now` is at least [`AUTOSAVE_INTERVAL`] after the previous attempt.
    ///
    /// The main file is not replaced, and the document stays dirty.
    ///
    /// # Errors
    ///
    /// Returns the [`cad_io`] error when the autosave file cannot be written.
    /// The attempt is still recorded so a failure is not retried every frame.
    pub fn autosave_if_due(&mut self, now: Instant) -> Result<bool, IoError> {
        let Some(path) = self.path.clone() else {
            return Ok(false);
        };
        if !self.dirty {
            return Ok(false);
        }
        if let Some(previous) = self.last_autosave_attempt {
            if now.saturating_duration_since(previous) < AUTOSAVE_INTERVAL {
                return Ok(false);
            }
        }
        self.last_autosave_attempt = Some(now);
        cad_io::autosave_project(&self.project, &path)?;
        self.autosaved = true;
        Ok(true)
    }
}

/// Adds `.cadproj` when the dialog returns a name without that extension.
#[must_use]
pub fn ensure_cadproj(path: PathBuf) -> PathBuf {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("cadproj") => path,
        _ => path.with_extension("cadproj"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{Entity, EntityGeometry, EntityId, LayerId, Line, Point2, DEFAULT_LAYER_ID};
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
        let dir = std::env::temp_dir().join(format!("cad_studio_d1_{nanos}_{seq}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn line_entity(id: u64) -> Entity {
        Entity {
            id: EntityId::new(id),
            layer_id: DEFAULT_LAYER_ID,
            geometry: EntityGeometry::Line(Line {
                start: Point2::new(0.0, 0.0),
                end: Point2::new(10.0, 0.0),
            }),
        }
    }

    #[test]
    fn blank_document_has_no_path_and_is_not_dirty() {
        let session = DocumentSession::blank();
        assert!(session.path.is_none());
        assert!(!session.is_dirty());
        assert!(session.project.drawing.entities.is_empty());
        assert_eq!(session.save_label(), "새 문서");
    }

    #[test]
    fn open_baseline_fixture_is_clean() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/d0/baseline.cadproj");
        let session = DocumentSession::open(&path).unwrap();
        assert_eq!(session.project.drawing.entities.len(), 2);
        assert!(!session.is_dirty());
        assert_eq!(session.save_label(), "저장됨");
    }

    #[test]
    fn save_then_open_round_trips() {
        let dir = temp_dir();
        let path = dir.join("plate.cadproj");
        let mut session = DocumentSession::blank();
        session.project.drawing.add_entity(line_entity(1)).unwrap();
        session.mark_dirty();

        session.save_to(&path).unwrap();
        assert!(!session.is_dirty());
        assert_eq!(session.path.as_deref(), Some(path.as_path()));

        let opened = DocumentSession::open(&path).unwrap();
        assert_eq!(opened.project, session.project);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn failed_save_leaves_the_original_bytes() {
        let dir = temp_dir();
        let path = dir.join("kept.cadproj");
        let mut session = DocumentSession::blank();
        session.project.drawing.add_entity(line_entity(1)).unwrap();
        session.save_to(&path).unwrap();
        let original = fs::read(&path).unwrap();

        session.project.drawing.entities.push(Entity {
            id: EntityId::new(2),
            layer_id: LayerId::new(99),
            geometry: EntityGeometry::Line(Line {
                start: Point2::new(0.0, 0.0),
                end: Point2::new(1.0, 0.0),
            }),
        });
        session.mark_dirty();

        let error = session.save().unwrap_err();
        assert!(matches!(error, IoError::Validation(_)));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(session.is_dirty());
        assert_eq!(session.path.as_deref(), Some(path.as_path()));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn failed_save_as_does_not_replace_the_current_path() {
        let dir = temp_dir();
        let path = dir.join("kept.cadproj");
        let mut session = DocumentSession::blank();
        session.project.drawing.add_entity(line_entity(1)).unwrap();
        session.save_to(&path).unwrap();
        let original = fs::read(&path).unwrap();
        session.mark_dirty();

        let missing = dir.join("no_such_dir").join("next.cadproj");
        assert!(session.save_to(&missing).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(session.path.as_deref(), Some(path.as_path()));
        assert!(session.is_dirty());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn autosave_writes_a_sibling_and_leaves_the_original() {
        let dir = temp_dir();
        let path = dir.join("house.cadproj");
        let mut session = DocumentSession::blank();
        session.project.drawing.add_entity(line_entity(1)).unwrap();
        session.save_to(&path).unwrap();
        let original = fs::read(&path).unwrap();

        session.project.drawing.add_entity(line_entity(2)).unwrap();
        session.mark_dirty();

        let now = Instant::now();
        assert!(session.autosave_if_due(now).unwrap());
        assert!(!session.autosave_if_due(now).unwrap());
        assert!(session.is_dirty());
        assert_eq!(session.save_label(), "자동저장됨");
        assert_eq!(fs::read(&path).unwrap(), original);

        let autosaved = DocumentSession::open(&cad_io::autosave_path(&path)).unwrap();
        assert_eq!(autosaved.project.drawing.entities.len(), 2);
        assert_eq!(
            DocumentSession::open(&path)
                .unwrap()
                .project
                .drawing
                .entities
                .len(),
            1
        );

        assert!(session.autosave_if_due(now + AUTOSAVE_INTERVAL).unwrap());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn autosave_without_a_path_does_nothing() {
        let mut session = DocumentSession::blank();
        session.mark_dirty();
        assert!(!session.autosave_if_due(Instant::now()).unwrap());
    }

    #[test]
    fn ensure_cadproj_adds_the_extension_once() {
        assert_eq!(
            ensure_cadproj(PathBuf::from("drawing"))
                .extension()
                .unwrap(),
            "cadproj"
        );
        assert_eq!(
            ensure_cadproj(PathBuf::from("drawing.cadproj")),
            PathBuf::from("drawing.cadproj")
        );
    }
}
