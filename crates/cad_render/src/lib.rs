#![forbid(unsafe_code)]

mod dimension;

pub use dimension::{
    dimension_layout, measured_length, Arrow, DimensionLayout, LabelAnchor, ARROW_LENGTH,
    ARROW_WIDTH, DECIMALS, EXT_GAP, EXT_OVERSHOOT, TEXT_GAP, TEXT_HEIGHT,
};

use cad_core::{DimensionKind, DimensionTolerance, Drawing, EntityGeometry, LayerId, Project};

#[derive(Clone, Debug, PartialEq)]
pub enum RenderPrimitive {
    Line {
        start: (f64, f64),
        end: (f64, f64),
    },
    Polyline {
        points: Vec<(f64, f64)>,
        closed: bool,
    },
    Rectangle {
        origin: (f64, f64),
        width: f64,
        height: f64,
    },
    Circle {
        center: (f64, f64),
        radius: f64,
    },
    Arc {
        center: (f64, f64),
        radius: f64,
        start_angle: f64,
        sweep_angle: f64,
    },
    Text {
        origin: (f64, f64),
        content: String,
        height: f64,
    },
    /// Raw dimension record. Placement of the line, arrows, and label is
    /// [`dimension_layout`], shared with SVG export.
    Dimension {
        kind: DimensionKind,
        start: (f64, f64),
        end: (f64, f64),
        offset: f64,
        tolerance: DimensionTolerance,
    },
}

/// Whether `layer_id` is visible (or unknown — treated as visible so nothing
/// silently disappears). Public so other layers checking "would this render"
/// — e.g. `cad_app` deciding whether an entity is selectable — stay in sync
/// with what `build_render_model` actually draws.
#[must_use]
pub fn is_layer_visible(drawing: &Drawing, layer_id: LayerId) -> bool {
    drawing.layer(layer_id).is_none_or(|layer| layer.visible)
}

/// Converts a single geometry value to its render primitive. Public so
/// callers that need to draw or preview one entity at a time (e.g. `cad_app`
/// highlighting a selection or previewing a drag) can reuse the exact same
/// mapping `build_render_model` uses for the whole drawing.
#[must_use]
pub fn geometry_primitive(geometry: &EntityGeometry) -> RenderPrimitive {
    match geometry {
        EntityGeometry::Line(line) => RenderPrimitive::Line {
            start: (line.start.x.0, line.start.y.0),
            end: (line.end.x.0, line.end.y.0),
        },
        EntityGeometry::Polyline(polyline) => RenderPrimitive::Polyline {
            points: polyline.points.iter().map(|p| (p.x.0, p.y.0)).collect(),
            closed: polyline.closed,
        },
        EntityGeometry::Rectangle(rect) => RenderPrimitive::Rectangle {
            origin: (rect.origin.x.0, rect.origin.y.0),
            width: rect.width.0,
            height: rect.height.0,
        },
        EntityGeometry::Circle(circle) => RenderPrimitive::Circle {
            center: (circle.center.x.0, circle.center.y.0),
            radius: circle.radius.0,
        },
        EntityGeometry::Arc(arc) => RenderPrimitive::Arc {
            center: (arc.center.x.0, arc.center.y.0),
            radius: arc.radius.0,
            start_angle: arc.start_angle.0,
            sweep_angle: arc.sweep_angle.0,
        },
        EntityGeometry::Text(text) => RenderPrimitive::Text {
            origin: (text.origin.x.0, text.origin.y.0),
            content: text.content.clone(),
            height: text.height.0,
        },
    }
}

/// Converts a project's drawing into a flat, ordered list of render
/// primitives. Entities and dimensions on a hidden layer (`Layer::visible ==
/// false`) are excluded. The output order always follows the drawing's
/// entity order followed by its dimension order, so the same project
/// produces the same primitive list every time.
#[must_use]
pub fn build_render_model(project: &Project) -> Vec<RenderPrimitive> {
    let drawing = &project.drawing;
    let mut primitives = Vec::with_capacity(drawing.entities.len() + drawing.dimensions.len());

    for entity in &drawing.entities {
        if is_layer_visible(drawing, entity.layer_id) {
            primitives.push(geometry_primitive(&entity.geometry));
        }
    }

    for dimension in &drawing.dimensions {
        if is_layer_visible(drawing, dimension.layer_id) {
            primitives.push(RenderPrimitive::Dimension {
                kind: dimension.kind,
                start: (dimension.start.x.0, dimension.start.y.0),
                end: (dimension.end.x.0, dimension.end.y.0),
                offset: dimension.offset.0,
                tolerance: dimension.tolerance.clone(),
            });
        }
    }

    primitives
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_core::{
        Circle, Dimension, DimensionId, Entity, EntityId, Layer, LengthMm, Line, Point2, Project,
        DEFAULT_LAYER_ID,
    };

    fn line_entity(id: u64, layer_id: LayerId) -> Entity {
        Entity {
            id: EntityId::new(id),
            layer_id,
            geometry: EntityGeometry::Line(Line {
                start: Point2::new(0.0, 0.0),
                end: Point2::new(10.0, 0.0),
            }),
        }
    }

    #[test]
    fn line_entity_maps_to_line_primitive() {
        let mut project = Project::default();
        project
            .drawing
            .add_entity(line_entity(1, DEFAULT_LAYER_ID))
            .unwrap();

        let primitives = build_render_model(&project);
        assert_eq!(
            primitives,
            vec![RenderPrimitive::Line {
                start: (0.0, 0.0),
                end: (10.0, 0.0),
            }]
        );
    }

    #[test]
    fn circle_entity_maps_to_circle_primitive() {
        let mut project = Project::default();
        project
            .drawing
            .add_entity(Entity {
                id: EntityId::new(1),
                layer_id: DEFAULT_LAYER_ID,
                geometry: EntityGeometry::Circle(Circle {
                    center: Point2::new(5.0, 5.0),
                    radius: LengthMm(2.5),
                }),
            })
            .unwrap();

        let primitives = build_render_model(&project);
        assert_eq!(
            primitives,
            vec![RenderPrimitive::Circle {
                center: (5.0, 5.0),
                radius: 2.5,
            }]
        );
    }

    #[test]
    fn dimension_maps_to_dimension_primitive() {
        let mut project = Project::default();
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

        let primitives = build_render_model(&project);
        assert_eq!(
            primitives,
            vec![RenderPrimitive::Dimension {
                kind: DimensionKind::Horizontal,
                start: (0.0, 0.0),
                end: (100.0, 0.0),
                offset: 10.0,
                tolerance: DimensionTolerance::None,
            }]
        );
    }

    #[test]
    fn entities_on_hidden_layer_are_excluded() {
        let mut project = Project::default();
        let hidden_layer = LayerId::new(1);
        let mut layer = Layer::new(hidden_layer, "hidden");
        layer.visible = false;
        project.drawing.add_layer(layer).unwrap();
        project
            .drawing
            .add_entity(line_entity(1, hidden_layer))
            .unwrap();
        project
            .drawing
            .add_entity(line_entity(2, DEFAULT_LAYER_ID))
            .unwrap();

        let primitives = build_render_model(&project);
        assert_eq!(primitives.len(), 1);
    }

    #[test]
    fn dimensions_on_hidden_layer_are_excluded() {
        let mut project = Project::default();
        let hidden_layer = LayerId::new(1);
        let mut layer = Layer::new(hidden_layer, "hidden");
        layer.visible = false;
        project.drawing.add_layer(layer).unwrap();
        project
            .drawing
            .add_dimension(Dimension {
                id: DimensionId::new(1),
                kind: DimensionKind::Aligned,
                start: Point2::new(0.0, 0.0),
                end: Point2::new(1.0, 1.0),
                offset: LengthMm(1.0),
                tolerance: DimensionTolerance::None,
                layer_id: hidden_layer,
            })
            .unwrap();

        assert!(build_render_model(&project).is_empty());
    }

    #[test]
    fn render_order_follows_entities_then_dimensions() {
        let mut project = Project::default();
        project
            .drawing
            .add_entity(line_entity(1, DEFAULT_LAYER_ID))
            .unwrap();
        project
            .drawing
            .add_dimension(Dimension {
                id: DimensionId::new(1),
                kind: DimensionKind::Horizontal,
                start: Point2::new(0.0, 0.0),
                end: Point2::new(10.0, 0.0),
                offset: LengthMm(5.0),
                tolerance: DimensionTolerance::None,
                layer_id: DEFAULT_LAYER_ID,
            })
            .unwrap();
        project
            .drawing
            .add_entity(line_entity(2, DEFAULT_LAYER_ID))
            .unwrap();

        let primitives = build_render_model(&project);
        assert!(matches!(primitives[0], RenderPrimitive::Line { .. }));
        assert!(matches!(primitives[1], RenderPrimitive::Line { .. }));
        assert!(matches!(primitives[2], RenderPrimitive::Dimension { .. }));
    }
}
