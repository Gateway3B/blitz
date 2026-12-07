use euclid::default::{Rect, Transform3D};
use kurbo::{Affine, BezPath, Point, SvgArc, Vec2};
use style::values::computed::transform::TransformOperation;
use style::values::generics::basic_shape::{
    ArcSize, ArcSweep, AxisEndPoint, CommandEndPoint, ControlPoint, ControlReference,
    GenericShapeCommand,
};
use style::values::generics::position::GenericPosition;
use style::values::generics::transform::GenericTransform;
use style::{
    properties::generated::style_structs::Box as BoxStyleStruct,
    values::{
        computed::{CSSPixelLength, Rotate},
        generics::transform::{Scale, Translate},
    },
};

// 6. Current Transformation Matrix
//
// The transformation matrix is computed from the transform, transform-origin, translate, rotate, scale, and offset properties as follows:
//
//   - Start with the identity matrix.
//   - Translate by the computed X, Y, and Z values of transform-origin.
//   - Translate by the computed X, Y, and Z values of translate.
//   - Rotate by the computed <angle> about the specified axis of rotate.
//   - Scale by the computed X, Y, and Z values of scale.
//   - Translate and rotate by the transform specified by offset.
//   - Multiply by each of the transform functions in transform from left to right.
//   - Translate by the negated computed X, Y and Z values of transform-origin.
//
// <https://drafts.csswg.org/css-transforms-2/#ctm>
//
// TODO: support the "offset" property
// <https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/offset>
pub fn resolve_transform_3d(
    box_styles: &BoxStyleStruct,
    reference_box: Rect<CSSPixelLength>,
) -> Option<Transform3D<f64>> {
    let mut ops: Vec<TransformOperation> = Vec::new();
    if let Translate::Translate(x, y, z) = &box_styles.translate {
        ops.push(TransformOperation::Translate3D(x.clone(), y.clone(), *z));
    }
    match &box_styles.rotate {
        Rotate::None => {}
        Rotate::Rotate(angle) => ops.push(TransformOperation::Rotate(*angle)),
        Rotate::Rotate3D(x, y, z, angle) => {
            ops.push(TransformOperation::Rotate3D(*x, *y, *z, *angle))
        }
    }
    if let Scale::Scale(x, y, z) = &box_styles.scale {
        ops.push(TransformOperation::Scale3D(*x, *y, *z));
    }
    ops.extend(box_styles.transform.0.iter().cloned());
    if ops.is_empty() {
        return None;
    }
    let (matrix, _) = GenericTransform::<TransformOperation>(ops.into())
        .to_transform_3d_matrix_f64(Some(&reference_box))
        .ok()?;

    // `transform-origin` is a point in the reference box, which need not
    // start at the element's origin (an SVG shape's fill box).
    let origin = &box_styles.transform_origin;
    let ox =
        (reference_box.origin.x + origin.horizontal.resolve(reference_box.width())).px() as f64;
    let oy = (reference_box.origin.y + origin.vertical.resolve(reference_box.height())).px() as f64;
    let oz = origin.depth.px() as f64;
    let resolved = Transform3D::translation(-ox, -oy, -oz)
        .then(&matrix)
        .then(&Transform3D::translation(ox, oy, oz));
    (resolved != Transform3D::identity()).then_some(resolved)
}

/// The 2D transform a 3D one draws as, near the point `center` (in the coordinates it
/// transforms from). Outside a 3D rendering context a 3D transform is flattened onto the
/// plane (css-transforms-2, "3D Transform Rendering"): without perspective that is exact
/// (z is dropped), and `rotateX(60deg)` draws as half the height. With perspective the
/// projection is not affine: it is taken exactly at `center`, with the rate it stretches
/// there, which is what a small box like a picker's row needs. A box turned away behind
/// the viewer is drawn at no size.
pub fn flatten_transform(m: &Transform3D<f64>, center: (f64, f64)) -> Affine {
    if m.m14 == 0.0 && m.m24 == 0.0 && m.m44 == 1.0 {
        return Affine::new([m.m11, m.m12, m.m21, m.m22, m.m41, m.m42]);
    }
    let (cx, cy) = center;
    let w = cx * m.m14 + cy * m.m24 + m.m44;
    if w <= 1e-9 {
        return Affine::scale(0.0);
    }
    let x = cx * m.m11 + cy * m.m21 + m.m41;
    let y = cx * m.m12 + cy * m.m22 + m.m42;
    let (px, py) = (x / w, y / w);
    // The derivative of (x / w, y / w) at the center.
    let a = (m.m11 * w - x * m.m14) / (w * w);
    let b = (m.m12 * w - y * m.m14) / (w * w);
    let c = (m.m21 * w - x * m.m24) / (w * w);
    let d = (m.m22 * w - y * m.m24) / (w * w);
    Affine::new([a, b, c, d, px - a * cx - c * cy, py - b * cx - d * cy])
}

/// [`resolve_transform_3d`] flattened onto the plane at the reference box's center, as it is
/// drawn when nothing gives it perspective.
pub fn resolve_2d_transform(
    box_styles: &BoxStyleStruct,
    reference_box: Rect<CSSPixelLength>,
) -> Option<Affine> {
    let matrix = resolve_transform_3d(box_styles, reference_box)?;
    let center = (
        (reference_box.origin.x.px() + reference_box.width().px() / 2.0) as f64,
        (reference_box.origin.y.px() + reference_box.height().px() / 2.0) as f64,
    );
    let affine = flatten_transform(&matrix, center);
    (affine != Affine::IDENTITY).then_some(affine)
}

/// Convert an SVG path() to a kurbo BezPath.
/// The returned path is in the path's own coordinate system (origin at 0,0).
/// The caller is responsible for translating it to the reference box origin.
pub fn svg_path_to_bezpath<Angle: Copy, N>(
    commands: &[GenericPathCommand<Angle, N>],
    resolve_x: impl Fn(&N) -> f64,
    resolve_y: impl Fn(&N) -> f64,
    resolve_angle: impl Fn(&Angle) -> f64,
) -> Option<BezPath> {
    if commands.is_empty() {
        return None;
    }

    let mut bez = BezPath::new();
    let mut cur = Point::ZERO;
    let mut subpath_start = cur;
    // Tracks the last control point for smooth continuation.
    let mut last_control: Option<Point> = None;

    for cmd in commands {
        match &cmd {
            GenericShapeCommand::Close => {
                bez.close_path();
                cur = subpath_start;
                last_control = None;
            }
            GenericShapeCommand::Move { point } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                bez.move_to(p);
                cur = p;
                subpath_start = p;
                last_control = None;
            }
            GenericShapeCommand::Line { point } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                bez.line_to(p);
                cur = p;
                last_control = None;
            }
            GenericShapeCommand::HLine { x } => {
                cur.x = resolve_axis_endpoint(x, cur.x, &resolve_x);
                bez.line_to(cur);
                last_control = None;
            }
            GenericShapeCommand::VLine { y } => {
                cur.y = resolve_axis_endpoint(y, cur.y, &resolve_y);
                bez.line_to(cur);
                last_control = None;
            }
            GenericShapeCommand::CubicCurve {
                point,
                control1,
                control2,
            } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c1 = resolve_control_point(control1, cur, p, &resolve_x, &resolve_y);
                let c2 = resolve_control_point(control2, cur, p, &resolve_x, &resolve_y);
                bez.curve_to(c1, c2, p);
                last_control = Some(c2);
                cur = p;
            }
            GenericShapeCommand::QuadCurve { point, control1 } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c1 = resolve_control_point(control1, cur, p, &resolve_x, &resolve_y);
                bez.quad_to(c1, p);
                last_control = Some(c1);
                cur = p;
            }
            GenericShapeCommand::SmoothCubic { point, control2 } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c2 = resolve_control_point(control2, cur, p, &resolve_x, &resolve_y);
                let c1 = reflect_point(last_control, cur);
                bez.curve_to(c1, c2, p);
                last_control = Some(c2);
                cur = p;
            }
            GenericShapeCommand::SmoothQuad { point } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                let c1 = reflect_point(last_control, cur);
                bez.quad_to(c1, p);
                last_control = Some(c1);
                cur = p;
            }
            GenericShapeCommand::Arc {
                point,
                radii,
                arc_sweep,
                arc_size,
                rotate,
            } => {
                let p = resolve_endpoint(point, cur, &resolve_x, &resolve_y);
                // https://svgwg.org/svg2-draft/paths.html#ArcOutOfRangeParameters
                // Coincident end points omit the segment; a zero radius is a
                // straight line.
                if p == cur {
                    continue;
                }
                let svg_arc = SvgArc {
                    from: cur,
                    to: p,
                    radii: Vec2 {
                        x: resolve_x(&radii.rx),
                        y: resolve_y(radii.ry.as_ref().unwrap_or(&radii.rx)),
                    },
                    x_rotation: resolve_angle(rotate),
                    large_arc: match arc_size {
                        ArcSize::Large => true,
                        ArcSize::Small => false,
                    },
                    // Stylo's `Cw` is the SVG sweep flag `1`, which is what
                    // kurbo's `sweep` means (positive-angle direction, i.e.
                    // clockwise with y down).
                    sweep: match arc_sweep {
                        ArcSweep::Cw => true,
                        ArcSweep::Ccw => false,
                    },
                };
                match kurbo::Arc::from_svg_arc(&svg_arc) {
                    Some(arc) => {
                        for el in arc.append_iter(0.1) {
                            bez.push(el);
                        }
                    }
                    None => bez.line_to(p),
                }
                last_control = None;
                cur = p;
            }
        }
    }

    Some(bez)
}

pub type GenericPathCommand<Angle, N> = GenericShapeCommand<Angle, N, GenericPosition<N, N>, N>;

/// Resolve a CommandEndPoint to an absolute Point.
/// `ToPosition` is absolute; `ByCoordinate` is relative to `cur`.
fn resolve_endpoint<N>(
    endpoint: &CommandEndPoint<GenericPosition<N, N>, N>,
    cur: Point,
    resolve_x: impl Fn(&N) -> f64,
    resolve_y: impl Fn(&N) -> f64,
) -> Point {
    match endpoint {
        CommandEndPoint::ToPosition(pos) => {
            Point::new(resolve_x(&pos.horizontal), resolve_y(&pos.vertical))
        }
        CommandEndPoint::ByCoordinate(coord) => {
            Point::new(cur.x + resolve_x(&coord.x), cur.y + resolve_y(&coord.y))
        }
    }
}

/// Resolve a ControlPoint to an absolute Point.
/// - `Absolute`: uses the position directly.
/// - `Relative`: the coordinate pair is offset from a base point determined by `ControlReference`:
///   - `Start` (default): relative to the command's starting point (`cur`).
///   - `End`: relative to the command's end point (`end`).
///   - `Origin`: relative to the reference box origin (0,0 in path coordinates).
fn resolve_control_point<N>(
    control_point: &ControlPoint<GenericPosition<N, N>, N>,
    cur: Point,
    end: Point,
    resolve_x: impl Fn(&N) -> f64,
    resolve_y: impl Fn(&N) -> f64,
) -> Point {
    match control_point {
        ControlPoint::Absolute(pos) => {
            Point::new(resolve_x(&pos.horizontal), resolve_y(&pos.vertical))
        }
        ControlPoint::Relative(rel) => {
            let base = match rel.reference {
                ControlReference::Start => cur,
                ControlReference::End => end,
                ControlReference::Origin => Point::ZERO,
            };
            Point::new(
                base.x + resolve_x(&rel.coord.x),
                base.y + resolve_y(&rel.coord.y),
            )
        }
    }
}

/// Reflect a previous control point around the current point.
/// If there is no previous control point (previous command wasn't the matching curve type),
/// returns the current point itself.
fn reflect_point(last_control: Option<Point>, cur: Point) -> Point {
    match last_control {
        Some(ctrl) => Point::new(2.0 * cur.x - ctrl.x, 2.0 * cur.y - ctrl.y),
        None => cur,
    }
}

/// Resolve an AxisEndPoint to an absolute value.
/// `ToPosition` is absolute; `ByCoordinate` is relative to `cur_val`.
fn resolve_axis_endpoint<N>(
    endpoint: &AxisEndPoint<N, N>,
    cur_val: f64,
    resolve: impl Fn(&N) -> f64,
) -> f64 {
    match endpoint {
        AxisEndPoint::ToPosition(pos) => resolve(pos),
        AxisEndPoint::ByCoordinate(val) => cur_val + resolve(val),
    }
}
