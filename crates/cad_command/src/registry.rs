//! Named drawing commands shared by the GUI and the CLI.
//!
//! A name here builds the same [`DrawingCommand`](crate::DrawingCommand) the
//! canvas would execute. `undo` walks the history of this session only:
//! a file does not store that history, so a script's `undo` reverses an
//! earlier command in the same script.

use cad_core::{
    Circle, Dimension, DimensionId, DimensionKind, DimensionTolerance, Entity, EntityGeometry,
    EntityId, LayerId, LengthMm, Line, Point2, Polyline, DEFAULT_LAYER_ID,
};

use crate::{CommandError, CommandHistory, DrawingCommand, Project};

/// A document change the GUI and `cad_cli run` both know by name.
#[derive(Clone, Debug, PartialEq)]
pub enum NamedCommand {
    Line {
        id: EntityId,
        layer_id: LayerId,
        start: Point2,
        end: Point2,
    },
    Circle {
        id: EntityId,
        layer_id: LayerId,
        center: Point2,
        radius: LengthMm,
    },
    Polyline {
        id: EntityId,
        layer_id: LayerId,
        points: Vec<Point2>,
        closed: bool,
    },
    Move {
        id: EntityId,
        dx: LengthMm,
        dy: LengthMm,
    },
    /// A linear dimension. Tolerance stays unset; the label is the measured length.
    Dimension {
        id: DimensionId,
        kind: DimensionKind,
        layer_id: LayerId,
        start: Point2,
        end: Point2,
        offset: LengthMm,
    },
    Undo,
}

impl NamedCommand {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Line { .. } => "line",
            Self::Circle { .. } => "circle",
            Self::Polyline { .. } => "polyline",
            Self::Move { .. } => "move",
            Self::Dimension { .. } => "dimension",
            Self::Undo => "undo",
        }
    }

    fn drawing_command(&self) -> Option<DrawingCommand> {
        match self {
            Self::Line {
                id,
                layer_id,
                start,
                end,
            } => Some(DrawingCommand::AddEntity(Entity {
                id: *id,
                layer_id: *layer_id,
                geometry: EntityGeometry::Line(Line {
                    start: *start,
                    end: *end,
                }),
            })),
            Self::Circle {
                id,
                layer_id,
                center,
                radius,
            } => Some(DrawingCommand::AddEntity(Entity {
                id: *id,
                layer_id: *layer_id,
                geometry: EntityGeometry::Circle(Circle {
                    center: *center,
                    radius: *radius,
                }),
            })),
            Self::Polyline {
                id,
                layer_id,
                points,
                closed,
            } => Some(DrawingCommand::AddEntity(Entity {
                id: *id,
                layer_id: *layer_id,
                geometry: EntityGeometry::Polyline(Polyline {
                    points: points.clone(),
                    closed: *closed,
                }),
            })),
            Self::Move { id, dx, dy } => Some(DrawingCommand::MoveEntity {
                id: *id,
                dx: *dx,
                dy: *dy,
            }),
            Self::Dimension {
                id,
                kind,
                layer_id,
                start,
                end,
                offset,
            } => Some(DrawingCommand::AddDimension(Dimension {
                id: *id,
                kind: *kind,
                start: *start,
                end: *end,
                offset: *offset,
                tolerance: DimensionTolerance::None,
                layer_id: *layer_id,
            })),
            Self::Undo => None,
        }
    }
}

/// Applies one named command. A failure leaves `project` as it was before
/// this call.
///
/// # Errors
///
/// Returns [`CommandError::NothingToUndo`] when `undo` has no target, or the
/// error from executing the underlying drawing command.
pub fn apply_named(
    history: &mut CommandHistory,
    project: &mut Project,
    command: &NamedCommand,
) -> Result<(), CommandError> {
    match command.drawing_command() {
        Some(drawing_command) => history.execute(project, drawing_command),
        None => {
            if history.undo(project)? {
                Ok(())
            } else {
                Err(CommandError::NothingToUndo)
            }
        }
    }
}

/// Applies `commands` in order on a fresh history.
///
/// Earlier commands stay applied when a later one fails. The failed command
/// itself is not applied.
///
/// # Errors
///
/// Returns the first [`CommandError`].
pub fn apply_script(project: &mut Project, commands: &[NamedCommand]) -> Result<(), CommandError> {
    let mut history = CommandHistory::default();
    for command in commands {
        apply_named(&mut history, project, command)?;
    }
    Ok(())
}

/// Parses `line`, `circle`, `polyline`, `move`, `dimension`, and `undo` tokens.
///
/// Shapes and dimensions are placed on the default layer. Numbers are millimetres.
///
/// ```text
/// line <id> <x1> <y1> <x2> <y2>
/// circle <id> <cx> <cy> <radius>
/// polyline <id> <open|closed> <count> <x> <y> ...
/// move <id> <dx> <dy>
/// dimension <horizontal|vertical|aligned> <id> <x1> <y1> <x2> <y2> <offset>
/// undo
/// ```
///
/// # Errors
///
/// Returns a message when a name is unknown or an argument is missing or not
/// a number.
pub fn parse_script<'a>(
    tokens: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<NamedCommand>, String> {
    let mut tokens = tokens.into_iter();
    let mut commands = Vec::new();
    while let Some(name) = tokens.next() {
        let command = match name {
            "line" => NamedCommand::Line {
                id: token_id(&mut tokens, name)?,
                layer_id: DEFAULT_LAYER_ID,
                start: token_point(&mut tokens, name)?,
                end: token_point(&mut tokens, name)?,
            },
            "circle" => NamedCommand::Circle {
                id: token_id(&mut tokens, name)?,
                layer_id: DEFAULT_LAYER_ID,
                center: token_point(&mut tokens, name)?,
                radius: token_length(&mut tokens, name)?,
            },
            "polyline" => {
                let id = token_id(&mut tokens, name)?;
                let closed = token_closed(&mut tokens)?;
                let count = token_count(&mut tokens)?;
                let mut points = Vec::with_capacity(count);
                for _ in 0..count {
                    points.push(token_point(&mut tokens, name)?);
                }
                NamedCommand::Polyline {
                    id,
                    layer_id: DEFAULT_LAYER_ID,
                    points,
                    closed,
                }
            }
            "move" => NamedCommand::Move {
                id: token_id(&mut tokens, name)?,
                dx: token_length(&mut tokens, name)?,
                dy: token_length(&mut tokens, name)?,
            },
            "dimension" => NamedCommand::Dimension {
                kind: token_dimension_kind(&mut tokens)?,
                id: token_dimension_id(&mut tokens)?,
                layer_id: DEFAULT_LAYER_ID,
                start: token_point(&mut tokens, name)?,
                end: token_point(&mut tokens, name)?,
                offset: token_length(&mut tokens, name)?,
            },
            "undo" => NamedCommand::Undo,
            other => return Err(format!("unknown command '{other}'")),
        };
        commands.push(command);
    }
    Ok(commands)
}

fn token_dimension_kind<'a>(
    tokens: &mut impl Iterator<Item = &'a str>,
) -> Result<DimensionKind, String> {
    match next_token(tokens, "dimension")? {
        "horizontal" => Ok(DimensionKind::Horizontal),
        "vertical" => Ok(DimensionKind::Vertical),
        "aligned" => Ok(DimensionKind::Aligned),
        other => Err(format!(
            "dimension: expected horizontal, vertical, or aligned, got '{other}'"
        )),
    }
}

fn token_dimension_id<'a>(
    tokens: &mut impl Iterator<Item = &'a str>,
) -> Result<DimensionId, String> {
    let raw = next_token(tokens, "dimension")?;
    let id = raw
        .parse::<u64>()
        .map_err(|_| format!("dimension: invalid id '{raw}'"))?;
    Ok(DimensionId::new(id))
}

fn token_id<'a>(
    tokens: &mut impl Iterator<Item = &'a str>,
    command: &str,
) -> Result<EntityId, String> {
    let raw = next_token(tokens, command)?;
    let id = raw
        .parse::<u64>()
        .map_err(|_| format!("{command}: invalid id '{raw}'"))?;
    Ok(EntityId::new(id))
}

fn token_length<'a>(
    tokens: &mut impl Iterator<Item = &'a str>,
    command: &str,
) -> Result<LengthMm, String> {
    let raw = next_token(tokens, command)?;
    let value = raw
        .parse::<f64>()
        .map_err(|_| format!("{command}: invalid number '{raw}'"))?;
    Ok(LengthMm(value))
}

fn token_closed<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<bool, String> {
    match next_token(tokens, "polyline")? {
        "open" => Ok(false),
        "closed" => Ok(true),
        other => Err(format!("polyline: expected open or closed, got '{other}'")),
    }
}

fn token_count<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<usize, String> {
    let raw = next_token(tokens, "polyline")?;
    let count = raw
        .parse::<u64>()
        .map_err(|_| format!("polyline: invalid count '{raw}'"))?;
    let count = usize::try_from(count).map_err(|_| format!("polyline: invalid count '{raw}'"))?;
    if count < 2 {
        return Err(format!("polyline: need at least 2 points, got {count}"));
    }
    Ok(count)
}

fn token_point<'a>(
    tokens: &mut impl Iterator<Item = &'a str>,
    command: &str,
) -> Result<Point2, String> {
    let x = token_length(tokens, command)?;
    let y = token_length(tokens, command)?;
    Ok(Point2::new(x.0, y.0))
}

fn next_token<'a>(
    tokens: &mut impl Iterator<Item = &'a str>,
    command: &str,
) -> Result<&'a str, String> {
    tokens
        .next()
        .ok_or_else(|| format!("{command}: missing argument"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CommandError, CommandHistory};
    use cad_core::Project;

    fn line(id: u64, start: (f64, f64), end: (f64, f64)) -> NamedCommand {
        NamedCommand::Line {
            id: EntityId::new(id),
            layer_id: DEFAULT_LAYER_ID,
            start: Point2::new(start.0, start.1),
            end: Point2::new(end.0, end.1),
        }
    }

    #[test]
    fn parsed_script_matches_named_commands() {
        let script = parse_script([
            "line", "1", "0", "0", "100", "0", "circle", "2", "50", "30", "10", "move", "1", "5",
            "0",
        ])
        .unwrap();

        let mut from_script = Project::default();
        apply_script(&mut from_script, &script).unwrap();

        let mut from_names = Project::default();
        let mut history = CommandHistory::default();
        apply_named(
            &mut history,
            &mut from_names,
            &line(1, (0.0, 0.0), (100.0, 0.0)),
        )
        .unwrap();
        apply_named(
            &mut history,
            &mut from_names,
            &NamedCommand::Circle {
                id: EntityId::new(2),
                layer_id: DEFAULT_LAYER_ID,
                center: Point2::new(50.0, 30.0),
                radius: LengthMm(10.0),
            },
        )
        .unwrap();
        apply_named(
            &mut history,
            &mut from_names,
            &NamedCommand::Move {
                id: EntityId::new(1),
                dx: LengthMm(5.0),
                dy: LengthMm(0.0),
            },
        )
        .unwrap();

        assert_eq!(from_script.drawing, from_names.drawing);
        let EntityGeometry::Line(moved) = &from_names.drawing.entities[0].geometry else {
            panic!("first entity is the moved line");
        };
        assert_eq!(moved.start, Point2::new(5.0, 0.0));
        assert_eq!(moved.end, Point2::new(105.0, 0.0));
    }

    #[test]
    fn undo_restores_the_drawing_before_the_last_command() {
        let mut project = Project::default();
        let mut history = CommandHistory::default();
        apply_named(
            &mut history,
            &mut project,
            &line(1, (0.0, 0.0), (10.0, 0.0)),
        )
        .unwrap();
        let before_move = project.clone();
        apply_named(
            &mut history,
            &mut project,
            &NamedCommand::Move {
                id: EntityId::new(1),
                dx: LengthMm(3.0),
                dy: LengthMm(0.0),
            },
        )
        .unwrap();
        apply_named(&mut history, &mut project, &NamedCommand::Undo).unwrap();
        assert_eq!(project, before_move);
    }

    #[test]
    fn failed_command_leaves_the_previous_drawing() {
        let mut project = Project::default();
        apply_named(
            &mut CommandHistory::default(),
            &mut project,
            &line(1, (0.0, 0.0), (10.0, 0.0)),
        )
        .unwrap();
        let saved = project.clone();

        let error = apply_script(
            &mut project,
            &[NamedCommand::Move {
                id: EntityId::new(9),
                dx: LengthMm(1.0),
                dy: LengthMm(0.0),
            }],
        )
        .unwrap_err();
        assert!(matches!(error, CommandError::Core(_)));
        assert_eq!(project, saved);

        let zero = apply_script(&mut project, &[line(2, (0.0, 0.0), (0.0, 0.0))]).unwrap_err();
        assert!(matches!(zero, CommandError::Validation(_)));
        assert_eq!(project, saved);
    }

    #[test]
    fn undo_with_empty_history_is_an_error() {
        let mut project = Project::default();
        let error = apply_named(
            &mut CommandHistory::default(),
            &mut project,
            &NamedCommand::Undo,
        )
        .unwrap_err();
        assert_eq!(error, CommandError::NothingToUndo);
        assert_eq!(project, Project::default());
    }

    #[test]
    fn polyline_script_adds_a_closed_shape_and_undoes_it() {
        let script = parse_script([
            "polyline", "1", "closed", "3", "0", "0", "10", "0", "10", "10",
        ])
        .unwrap();
        let mut project = Project::default();
        let mut history = CommandHistory::default();
        apply_named(&mut history, &mut project, &script[0]).unwrap();
        assert_eq!(
            project.drawing.entities[0].geometry,
            EntityGeometry::Polyline(Polyline {
                points: vec![
                    Point2::new(0.0, 0.0),
                    Point2::new(10.0, 0.0),
                    Point2::new(10.0, 10.0),
                ],
                closed: true,
            })
        );
        apply_named(&mut history, &mut project, &NamedCommand::Undo).unwrap();
        assert!(project.drawing.entities.is_empty());
    }

    #[test]
    fn dimension_script_adds_a_horizontal_dimension_and_undoes_it() {
        let script =
            parse_script(["dimension", "horizontal", "1", "0", "0", "100", "0", "10"]).unwrap();
        let mut project = Project::default();
        let mut history = CommandHistory::default();
        apply_named(&mut history, &mut project, &script[0]).unwrap();
        assert_eq!(project.drawing.dimensions.len(), 1);
        assert_eq!(
            project.drawing.dimensions[0].kind,
            DimensionKind::Horizontal
        );
        assert_eq!(project.drawing.dimensions[0].offset, LengthMm(10.0));
        apply_named(&mut history, &mut project, &NamedCommand::Undo).unwrap();
        assert!(project.drawing.dimensions.is_empty());
    }

    #[test]
    fn dimension_with_an_unknown_kind_is_rejected() {
        let error =
            parse_script(["dimension", "radius", "1", "0", "0", "10", "0", "10"]).unwrap_err();
        assert!(error.contains("horizontal"));
    }

    #[test]
    fn polyline_with_one_point_is_rejected() {
        let error = parse_script(["polyline", "1", "open", "1", "0", "0"]).unwrap_err();
        assert!(error.contains("at least 2"));
    }
}
