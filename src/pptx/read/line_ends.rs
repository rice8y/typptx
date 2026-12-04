//! Import DrawingML line decorations as editable vector paths.
use super::package::child;
use crate::ir::{Element, PathCommand, Rect, Stroke, VectorShape};
use anyhow::{Result, bail};
use kurbo::{BezPath, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Shape, Vec2};
use roxmltree::Node;

#[derive(Clone, Default)]
pub(super) struct Ends([End; 2]);

#[derive(Clone, Default)]
struct End {
    kind: String,
    width: String,
    length: String,
}

impl Ends {
    pub(super) fn overlay(&mut self, line: Node<'_, '_>) {
        for (end, name) in self.0.iter_mut().zip(["headEnd", "tailEnd"]) {
            if let Some(node) = child(line, name) {
                for (key, value) in [
                    ("type", &mut end.kind),
                    ("w", &mut end.width),
                    ("len", &mut end.length),
                ] {
                    if let Some(attr) = node.attribute(key) {
                        *value = attr.into();
                    }
                }
            }
        }
    }

    pub(super) fn apply(&self, elements: &mut Vec<Element>) -> Result<()> {
        if self
            .0
            .iter()
            .all(|e| matches!(e.kind.as_str(), "" | "none"))
        {
            return Ok(());
        }
        let mut output = Vec::new();
        for mut element in std::mem::take(elements) {
            let Element::Shape(shape) = &mut element else {
                output.push(element);
                continue;
            };
            let Some(stroke) = shape.stroke.clone().filter(|s| s.width > 0.) else {
                output.push(element);
                continue;
            };
            let path = path(&shape.commands);
            let mut shaft = Vec::new();
            let mut decorations = Vec::new();
            for subpath in path.subpaths() {
                if subpath.last() == Some(&PathEl::ClosePath) {
                    shaft.extend(subpath.iter().copied().map(command));
                    continue;
                }
                let segments: Vec<_> = kurbo::segments(subpath.iter().copied()).collect();
                let lengths: Vec<_> = segments.iter().map(|s| s.arclen(1e-6)).collect();
                let total: f64 = lengths.iter().sum();
                if total <= 1e-8 {
                    shaft.extend(subpath.iter().copied().map(command));
                    continue;
                }
                let mut cuts = [0.; 2];
                for (index, end) in self.0.iter().enumerate() {
                    let reverse = index == 0;
                    let iter: Box<dyn Iterator<Item = &PathSeg>> = if reverse {
                        Box::new(segments.iter())
                    } else {
                        Box::new(segments.iter().rev())
                    };
                    let direction = iter.filter_map(|s| tangent(*s, reverse)).next();
                    if let Some(direction) = direction {
                        let tip = if reverse {
                            segments[0].start()
                        } else {
                            segments.last().unwrap().end()
                        };
                        if let Some((head, cut)) =
                            end.shape(tip, direction, &stroke, shape.bounds)?
                        {
                            decorations.push(Element::Shape(head));
                            cuts[index] = cut;
                        }
                    }
                }
                let mut distance = 0.;
                for (segment, length) in segments.iter().zip(lengths) {
                    let start = cuts[0].max(distance);
                    let end = (total - cuts[1]).min(distance + length);
                    if end > start + 1e-8 {
                        let piece = segment.subsegment(
                            segment.inv_arclen(start - distance, 1e-6)
                                ..segment.inv_arclen(end - distance, 1e-6),
                        );
                        if start == cuts[0] || distance == 0. {
                            shaft.push(PathCommand::Move(point(piece.start())));
                        }
                        shaft.push(command(piece.as_path_el()));
                    }
                    distance += length;
                }
            }
            if decorations.is_empty() {
                output.push(element);
                continue;
            }
            // A path can also have a fill. Preserve its original contour while
            // shortening only the stroked shaft under closed decorations.
            if let Some(fill) = shape.fill.take() {
                output.push(Element::Shape(VectorShape {
                    bounds: shape.bounds,
                    commands: shape.commands.clone(),
                    fill: Some(fill),
                    stroke: None,
                }));
            }
            shape.commands = shaft;
            if let Some(stroke) = &mut shape.stroke {
                // Caps must not protrude into a translucent arrowhead.
                stroke.cap = "flat".into();
            }
            if !shape.commands.is_empty() {
                output.push(element);
            }
            output.extend(decorations);
        }
        *elements = output;
        Ok(())
    }
}

fn point(p: Point) -> [f64; 2] {
    [p.x, p.y]
}

fn path(commands: &[PathCommand]) -> BezPath {
    let mut path = BezPath::new();
    for command in commands {
        match command {
            PathCommand::Move(p) => path.move_to((p[0], p[1])),
            PathCommand::Line(p) => path.line_to((p[0], p[1])),
            PathCommand::Cubic(p) => {
                path.curve_to((p[0][0], p[0][1]), (p[1][0], p[1][1]), (p[2][0], p[2][1]))
            }
            PathCommand::Close => path.close_path(),
        }
    }
    path
}

fn command(element: PathEl) -> PathCommand {
    match element {
        PathEl::MoveTo(p) => PathCommand::Move(point(p)),
        PathEl::LineTo(p) => PathCommand::Line(point(p)),
        PathEl::CurveTo(a, b, c) => PathCommand::Cubic([point(a), point(b), point(c)]),
        PathEl::ClosePath => PathCommand::Close,
        PathEl::QuadTo(..) => unreachable!("import paths contain only cubic curves"),
    }
}

fn tangent(segment: PathSeg, reverse: bool) -> Option<Vec2> {
    let curve = if reverse { segment.reverse() } else { segment }.to_cubic();
    // Repeated endpoint control points still have a well-defined direction.
    [curve.p2, curve.p1, curve.p0]
        .into_iter()
        .map(|p| curve.p3 - p)
        .find(|v| v.hypot() > 1e-8)
        .map(|v| v / v.hypot())
}

impl End {
    fn shape(
        &self,
        tip: Point,
        direction: Vec2,
        stroke: &Stroke,
        bounds: Rect,
    ) -> Result<Option<(VectorShape, f64)>> {
        let factor = |value: &str| match value {
            "sm" => 2.,
            "lg" => 5.,
            _ => 3.,
        };
        // Office-compatible minimum decoration size for hairlines (0.7 mm).
        let unit = stroke.width.max(0.7 * 72. / 25.4);
        let width = unit * factor(&self.width);
        let length = unit * factor(&self.length);
        let mut commands = Vec::new();
        let map = |x: f64, y: f64| -> [f64; 2] {
            point(tip + direction * x + Vec2::new(-direction.y, direction.x) * y)
        };
        let (points, cut) = match self.kind.as_str() {
            "" | "none" => return Ok(None),
            "triangle" => (
                vec![(0., 0.), (-length, -width / 2.), (-length, width / 2.)],
                length,
            ),
            "stealth" => (
                vec![
                    (0., 0.),
                    (-length, -width / 2.),
                    (-length * 0.6, 0.),
                    (-length, width / 2.),
                ],
                length * 0.6,
            ),
            "diamond" => (
                vec![
                    (length / 2., 0.),
                    (0., -width / 2.),
                    (-length / 2., 0.),
                    (0., width / 2.),
                ],
                length / 2.,
            ),
            "arrow" => (
                vec![(-length, -width / 2.), (0., 0.), (-length, width / 2.)],
                0.,
            ),
            "oval" => {
                let x = length / 2.;
                let y = width / 2.;
                let k = 0.5522847498307936;
                commands.push(PathCommand::Move(map(x, 0.)));
                for p in [
                    [(x, k * y), (k * x, y), (0., y)],
                    [(-k * x, y), (-x, k * y), (-x, 0.)],
                    [(-x, -k * y), (-k * x, -y), (0., -y)],
                    [(k * x, -y), (x, -k * y), (x, 0.)],
                ] {
                    commands.push(PathCommand::Cubic(p.map(|(x, y)| map(x, y))));
                }
                (vec![], length / 2.)
            }
            other => bail!("unsupported line end: {other}"),
        };
        for (index, (x, y)) in points.into_iter().enumerate() {
            commands.push(if index == 0 {
                PathCommand::Move(map(x, y))
            } else {
                PathCommand::Line(map(x, y))
            });
        }
        let open = self.kind == "arrow";
        if !open {
            commands.push(PathCommand::Close);
        }
        let mut outline = stroke.clone();
        outline.dash.clear();
        // The shaft may have zero height/width. Give each decoration its own
        // frame so a subsequent native PPTX export cannot collapse its geometry.
        let frame = path(&commands).bounding_box();
        for command in &mut commands {
            let shift = |p: &mut [f64; 2]| {
                p[0] -= frame.x0;
                p[1] -= frame.y0;
            };
            match command {
                PathCommand::Move(p) | PathCommand::Line(p) => shift(p),
                PathCommand::Cubic(points) => points.iter_mut().for_each(shift),
                PathCommand::Close => {}
            }
        }
        Ok(Some((
            VectorShape {
                bounds: Rect {
                    x: bounds.x + frame.x0,
                    y: bounds.y + frame.y0,
                    width: frame.width().max(0.01),
                    height: frame.height().max(0.01),
                },
                commands,
                fill: (!open).then(|| stroke.paint.clone()),
                stroke: open.then_some(outline),
            },
            cut,
        )))
    }
}
