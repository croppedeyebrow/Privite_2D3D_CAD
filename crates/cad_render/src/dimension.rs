//! Dimension line, extension, arrow, and label placement.
//!
//! Screen drawing and SVG export both call [`dimension_layout`] so they share
//! one set of model-space millimetre coordinates.

use cad_core::{DimensionKind, DimensionTolerance, LengthMm, Point2};
use cad_geometry::distance;
use cad_tolerance::round_for_display;

pub const ARROW_LENGTH: f64 = 3.5;
pub const ARROW_WIDTH: f64 = 1.2;
pub const TEXT_HEIGHT: f64 = 3.5;
pub const EXT_GAP: f64 = 1.0;
pub const EXT_OVERSHOOT: f64 = 2.0;
pub const TEXT_GAP: f64 = 1.0;
pub const DECIMALS: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub tip: (f64, f64),
    pub base_a: (f64, f64),
    pub base_b: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelAnchor {
    /// Bottom edge centered on [`DimensionLayout::label_pos`].
    BottomCenter,
    /// Bottom-left corner on [`DimensionLayout::label_pos`].
    BottomLeft,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DimensionLayout {
    pub dimension_line: ((f64, f64), (f64, f64)),
    pub extension_lines: Vec<((f64, f64), (f64, f64))>,
    pub arrows: [Arrow; 2],
    pub label: String,
    pub label_pos: (f64, f64),
    /// Radians, kept inside (-90°, 90°].
    pub label_angle: f64,
    pub label_anchor: LabelAnchor,
    /// True when a limit tolerance does not contain the measured length.
    pub limit_outside: bool,
}

#[must_use]
pub fn measured_length(kind: DimensionKind, start: (f64, f64), end: (f64, f64)) -> f64 {
    match kind {
        DimensionKind::Horizontal => (end.0 - start.0).abs(),
        DimensionKind::Vertical => (end.1 - start.1).abs(),
        DimensionKind::Aligned => {
            distance(Point2::new(start.0, start.1), Point2::new(end.0, end.1)).0
        }
    }
}

#[must_use]
pub fn dimension_layout(
    kind: DimensionKind,
    start: (f64, f64),
    end: (f64, f64),
    offset: f64,
    tolerance: &DimensionTolerance,
) -> DimensionLayout {
    let (d, n) = axes(kind, start, end);
    let measured = measured_length(kind, start, end);
    let label = format_label(measured, tolerance);
    let limit_outside = limit_is_outside(measured, tolerance);

    let anchor = max_projection(start, end, n);
    let (line_start, line_end) = dimension_line(kind, start, end, n, d, offset, anchor);
    let extension_lines = extension_lines(start, end, n, anchor + offset);
    let arrows_outside = measured < 2.0 * ARROW_LENGTH;
    let arrows = [
        arrow(line_start, d, n, arrows_outside),
        arrow(line_end, (-d.0, -d.1), n, arrows_outside),
    ];

    let chars = u32::try_from(label.chars().count()).unwrap_or(u32::MAX);
    let text_width = 0.6 * TEXT_HEIGHT * f64::from(chars);
    let text_outside = measured < text_width + 2.0 * TEXT_GAP;
    let (label_pos, label_anchor) = if text_outside {
        (add(line_end, mul(d, TEXT_GAP)), LabelAnchor::BottomLeft)
    } else {
        let mid = (
            (line_start.0 + line_end.0) * 0.5,
            (line_start.1 + line_end.1) * 0.5,
        );
        (add(mid, mul(n, TEXT_GAP)), LabelAnchor::BottomCenter)
    };

    DimensionLayout {
        dimension_line: (line_start, line_end),
        extension_lines,
        arrows,
        label,
        label_pos,
        label_angle: readable_angle(d.1.atan2(d.0)),
        label_anchor,
        limit_outside,
    }
}

fn axes(kind: DimensionKind, start: (f64, f64), end: (f64, f64)) -> ((f64, f64), (f64, f64)) {
    match kind {
        DimensionKind::Horizontal => ((1.0, 0.0), (0.0, 1.0)),
        DimensionKind::Vertical => ((0.0, 1.0), (1.0, 0.0)),
        DimensionKind::Aligned => {
            let d = unit((end.0 - start.0, end.1 - start.1));
            let n = (-d.1, d.0);
            (d, n)
        }
    }
}

fn dimension_line(
    kind: DimensionKind,
    start: (f64, f64),
    end: (f64, f64),
    n: (f64, f64),
    _d: (f64, f64),
    offset: f64,
    anchor: f64,
) -> ((f64, f64), (f64, f64)) {
    match kind {
        DimensionKind::Horizontal => {
            let y = anchor + offset;
            let x0 = start.0.min(end.0);
            let x1 = start.0.max(end.0);
            ((x0, y), (x1, y))
        }
        DimensionKind::Vertical => {
            let x = anchor + offset;
            let y0 = start.1.min(end.1);
            let y1 = start.1.max(end.1);
            ((x, y0), (x, y1))
        }
        DimensionKind::Aligned => (add(start, mul(n, offset)), add(end, mul(n, offset))),
    }
}

fn extension_lines(
    start: (f64, f64),
    end: (f64, f64),
    n: (f64, f64),
    line_n: f64,
) -> Vec<((f64, f64), (f64, f64))> {
    [start, end]
        .into_iter()
        .filter_map(|point| extension_line(point, n, line_n))
        .collect()
}

fn extension_line(
    point: (f64, f64),
    n: (f64, f64),
    line_n: f64,
) -> Option<((f64, f64), (f64, f64))> {
    let delta = line_n - dot(point, n);
    if delta.abs() < 1e-9 {
        return None;
    }
    let np = mul(n, delta.signum());
    let start = add(point, mul(np, EXT_GAP));
    let projection = add(point, mul(n, delta));
    let end = add(projection, mul(np, EXT_OVERSHOOT));
    Some((start, end))
}

fn arrow(tip: (f64, f64), inward: (f64, f64), n: (f64, f64), outside: bool) -> Arrow {
    let direction = if outside {
        (-inward.0, -inward.1)
    } else {
        inward
    };
    let base = add(tip, mul(direction, ARROW_LENGTH));
    let half = mul(n, ARROW_WIDTH * 0.5);
    Arrow {
        tip,
        base_a: add(base, half),
        base_b: sub(base, half),
    }
}

fn format_label(measured: f64, tolerance: &DimensionTolerance) -> String {
    let nominal = format_mm(round_for_display(LengthMm(measured), DECIMALS));
    match tolerance {
        DimensionTolerance::None => nominal,
        DimensionTolerance::Symmetric { plus_minus } => {
            format!("{nominal} ±{}", format_mm(plus_minus.0))
        }
        DimensionTolerance::Bilateral { upper, lower } => {
            format!("{nominal} +{}/-{}", format_mm(upper.0), format_mm(lower.0))
        }
        DimensionTolerance::Limit { min, max } => {
            format!("{} / {}", format_mm(max.0), format_mm(min.0))
        }
    }
}

fn format_mm(value: f64) -> String {
    format!("{value:.2}")
}

fn limit_is_outside(measured: f64, tolerance: &DimensionTolerance) -> bool {
    let DimensionTolerance::Limit { min, max } = tolerance else {
        return false;
    };
    measured < min.0 || measured > max.0
}

fn readable_angle(radians: f64) -> f64 {
    let mut degrees = radians.to_degrees();
    if degrees > 90.0 {
        degrees -= 180.0;
    } else if degrees <= -90.0 {
        degrees += 180.0;
    }
    degrees.to_radians()
}

fn max_projection(start: (f64, f64), end: (f64, f64), n: (f64, f64)) -> f64 {
    dot(start, n).max(dot(end, n))
}

fn unit(v: (f64, f64)) -> (f64, f64) {
    let len = (v.0 * v.0 + v.1 * v.1).sqrt();
    if len < 1e-12 {
        (1.0, 0.0)
    } else {
        (v.0 / len, v.1 / len)
    }
}

fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn add(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

fn mul(a: (f64, f64), scale: f64) -> (f64, f64) {
    (a.0 * scale, a.1 * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    fn close_point(actual: (f64, f64), expected: (f64, f64)) {
        close(actual.0, expected.0);
        close(actual.1, expected.1);
    }

    fn layout(
        kind: DimensionKind,
        start: (f64, f64),
        end: (f64, f64),
        offset: f64,
        tolerance: &DimensionTolerance,
    ) -> DimensionLayout {
        dimension_layout(kind, start, end, offset, tolerance)
    }

    #[test]
    fn horizontal_offset_lays_the_line_above_and_the_extensions_past_it() {
        let placed = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 0.0),
            10.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (0.0, 10.0));
        close_point(placed.dimension_line.1, (100.0, 10.0));
        assert_eq!(placed.label, "100.00");
        assert_eq!(placed.extension_lines.len(), 2);
        close_point(placed.extension_lines[0].0, (0.0, 1.0));
        close_point(placed.extension_lines[0].1, (0.0, 12.0));
        close_point(placed.extension_lines[1].0, (100.0, 1.0));
        close_point(placed.extension_lines[1].1, (100.0, 12.0));
        close(placed.label_angle.to_degrees(), 0.0);
    }

    #[test]
    fn horizontal_uses_the_higher_point_as_the_anchor() {
        let placed = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 20.0),
            10.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (0.0, 30.0));
        close_point(placed.dimension_line.1, (100.0, 30.0));
        assert_eq!(placed.label, "100.00");
        let first = (placed.extension_lines[0].1 .1 - placed.extension_lines[0].0 .1).abs();
        let second = (placed.extension_lines[1].1 .1 - placed.extension_lines[1].0 .1).abs();
        assert!((first - second).abs() > 1.0);
    }

    #[test]
    fn vertical_dimension_is_read_from_the_left() {
        let placed = layout(
            DimensionKind::Vertical,
            (0.0, 0.0),
            (0.0, 60.0),
            10.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (10.0, 0.0));
        close_point(placed.dimension_line.1, (10.0, 60.0));
        assert_eq!(placed.label, "60.00");
        close(placed.label_angle.to_degrees(), 90.0);
    }

    #[test]
    fn aligned_dimension_offsets_along_the_left_normal() {
        let placed = layout(
            DimensionKind::Aligned,
            (0.0, 0.0),
            (30.0, 40.0),
            5.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (-4.0, 3.0));
        close_point(placed.dimension_line.1, (26.0, 43.0));
        assert_eq!(placed.label, "50.00");
    }

    #[test]
    fn negative_offset_places_the_line_below() {
        let placed = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 0.0),
            -10.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (0.0, -10.0));
        close_point(placed.dimension_line.1, (100.0, -10.0));
    }

    #[test]
    fn tolerance_labels_follow_the_three_forms() {
        let symmetric = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 0.0),
            10.0,
            &DimensionTolerance::Symmetric {
                plus_minus: LengthMm(0.2),
            },
        );
        assert_eq!(symmetric.label, "100.00 ±0.20");

        let bilateral = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 0.0),
            10.0,
            &DimensionTolerance::Bilateral {
                upper: LengthMm(0.2),
                lower: LengthMm(0.1),
            },
        );
        assert_eq!(bilateral.label, "100.00 +0.20/-0.10");

        let limit = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 0.0),
            10.0,
            &DimensionTolerance::Limit {
                min: LengthMm(99.9),
                max: LengthMm(100.2),
            },
        );
        assert_eq!(limit.label, "100.20 / 99.90");
        assert!(!limit.limit_outside);
    }

    #[test]
    fn short_dimension_flips_arrows_and_moves_the_label_outside() {
        let placed = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (5.0, 0.0),
            10.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (0.0, 10.0));
        close_point(placed.dimension_line.1, (5.0, 10.0));
        assert_eq!(placed.label, "5.00");
        close_point(placed.arrows[0].tip, (0.0, 10.0));
        close_point(placed.arrows[0].base_a, (-3.5, 10.6));
        assert_eq!(placed.label_anchor, LabelAnchor::BottomLeft);
        close_point(placed.label_pos, (6.0, 10.0));
    }

    #[test]
    fn zero_offset_omits_both_extension_lines() {
        let placed = layout(
            DimensionKind::Horizontal,
            (0.0, 0.0),
            (100.0, 0.0),
            0.0,
            &DimensionTolerance::None,
        );
        close_point(placed.dimension_line.0, (0.0, 0.0));
        close_point(placed.dimension_line.1, (100.0, 0.0));
        assert!(placed.extension_lines.is_empty());
    }
}
