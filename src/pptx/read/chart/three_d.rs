//! Vector preview of native 3D charts. View parameters follow ISO 29500 and
//! MS-OE376 2.1.1501/2.1.1542; camera fitting and lighting remain renderer choices.
use super::{
    Brush, Context, Element, Node, Rect, Result, Series, Stroke, TextStyle, axis, child, children,
    data_label, data_range, ensure, fill, flag, grid_stroke, label, line_style, logarithmic_values,
    numeric, palette, point_fill, polyline, shape_stroke, text_style, val, value,
};
type Point = [f64; 3];
struct Face {
    points: Vec<Point>,
    fill: Option<Brush>,
    stroke: Option<Stroke>,
}
struct Camera {
    rx: f64,
    ry: f64,
    right: bool,
    distance: Option<f64>,
    depth: f64,
    height: f64,
    width: f64,
    center_y: f64,
    limits: [f64; 4],
    area: Rect,
}
impl Camera {
    fn new(chart: Node<'_, '_>, area: Rect, flat: bool, pie: bool) -> Result<Self> {
        let view = child(chart, "view3D");
        let get = |key, default| view.map_or(default, |v| value(v, key, default));
        let rx = get("rotX", if pie { 30. } else { 15. });
        let ry = get("rotY", 20.);
        let perspective = get("perspective", 30.);
        let percent = |key, default| -> Result<f64> {
            let raw = view
                .and_then(|v| child(v, key))
                .and_then(|n| n.attribute("val"));
            raw.map_or(Ok(default), |s| {
                Ok(s.trim_end_matches('%').parse::<f64>()? / 100.)
            })
        };
        let depth = percent("depthPercent", 1.)?;
        // MS-OE376 2.1.1501: an omitted hPercent enables automatic scaling;
        // an explicit hPercent is a ratio to plot width, not viewport height.
        // A pie's height percent scales its application-defined thickness.
        let height = percent("hPercent", if pie { 1. } else { area.height / area.width })?;
        ensure!(
            rx.is_finite()
                && ry.is_finite()
                && (0.0..=240.).contains(&perspective)
                && (0.2..=20.).contains(&depth)
                && height > 0.
                && height.is_finite(),
            "invalid 3D chart view"
        );
        let right = view.is_none_or(|v| flag(v, "rAngAx", true)) && !pie;
        let mut c = Self {
            rx: if flat {
                std::f64::consts::FRAC_PI_2
            } else {
                rx.to_radians()
            },
            ry: if flat { 0. } else { ry.to_radians() },
            right: right && !flat,
            distance: if !right && !flat {
                // MS-OE376 2.1.1542: the stored perspective is twice the
                // field of view; zero means 0.1 degrees. Fit the enclosing
                // sphere to its half-angle, avoiding a near-plane singularity.
                Some(
                    0.5 * (1.
                        + (height * if pie { 0.15 } else { 1. }).powi(2)
                        + (if pie { 1. } else { depth }).powi(2))
                    .sqrt()
                        / (perspective / 4.).max(0.05).to_radians().sin(),
                )
            } else {
                None
            },
            depth: if pie { 1. } else { depth },
            height,
            width: 1.,
            center_y: if pie { 0.325 } else { 0.5 },
            limits: [0.; 4],
            area,
        };
        let mut limits = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for x in [0., 1.] {
            for y in if pie { [0.25, 0.4] } else { [0., 1.] } {
                for z in [0., 1.] {
                    let p = c.raw([x, y, z]);
                    limits[0] = limits[0].min(p[0]);
                    limits[1] = limits[1].min(p[1]);
                    limits[2] = limits[2].max(p[0]);
                    limits[3] = limits[3].max(p[1]);
                }
            }
        }
        ensure!(
            limits.iter().all(|v| v.is_finite())
                && limits[2] - limits[0] > 1e-8
                && limits[3] - limits[1] > 1e-8,
            "degenerate 3D chart projection"
        );
        c.limits = limits;
        Ok(c)
    }
    fn raw(&self, p: Point) -> Point {
        let x = (p[0] - 0.5) * self.width;
        let y = (p[1] - self.center_y) * self.height;
        let z = (p[2] - 0.5) * self.depth;
        if self.right {
            return [
                x + z * self.ry.sin(),
                -y - z * self.rx.sin(),
                z * self.ry.cos() * self.rx.cos() - x * self.ry.sin() - y * self.rx.sin(),
            ];
        }
        let x1 = x * self.ry.cos() + z * self.ry.sin();
        let z1 = -x * self.ry.sin() + z * self.ry.cos();
        let y1 = y * self.rx.cos() + z1 * self.rx.sin();
        let z2 = -y * self.rx.sin() + z1 * self.rx.cos();
        let f = self.distance.map_or(1., |d| d / (d + z2));
        [x1 * f, -y1 * f, z2]
    }
    fn project(&self, p: Point) -> [f64; 2] {
        let q = self.raw(p);
        let width = self.limits[2] - self.limits[0];
        let height = self.limits[3] - self.limits[1];
        let scale = (self.area.width / width).min(self.area.height / height);
        [
            self.area.x + (self.area.width - width * scale) / 2. + (q[0] - self.limits[0]) * scale,
            self.area.y
                + (self.area.height - height * scale) / 2.
                + (q[1] - self.limits[1]) * scale,
        ]
    }
    fn emit(&self, out: &mut Vec<Element>, mut faces: Vec<Face>) {
        faces.sort_by(|a, b| {
            let depth = |f: &Face| {
                f.points.iter().map(|p| self.raw(*p)[2]).sum::<f64>() / f.points.len() as f64
            };
            depth(b).total_cmp(&depth(a))
        });
        for f in faces {
            polyline(
                out,
                f.points.iter().map(|p| self.project(*p)).collect(),
                f.fill,
                f.stroke,
                true,
            );
        }
    }
}
fn shade(brush: &Brush, f: f64) -> Brush {
    match brush {
        Brush::Solid { color } => {
            let mut color = *color;
            for c in &mut color[..3] {
                *c = (*c as f64 * f).clamp(0., 255.).round() as u8;
            }
            Brush::Solid { color }
        }
        b => b.clone(),
    }
}
fn face(
    faces: &mut Vec<Face>,
    points: Vec<Point>,
    paint: &Brush,
    light: f64,
    stroke: Option<Stroke>,
) {
    faces.push(Face {
        points,
        fill: Some(shade(paint, light)),
        stroke,
    });
}
fn prism(
    faces: &mut Vec<Face>,
    base: Vec<Point>,
    top: Vec<Point>,
    paint: &Brush,
    stroke: Option<Stroke>,
) {
    for i in 0..base.len() {
        let j = (i + 1) % base.len();
        face(
            faces,
            vec![base[i], base[j], top[j], top[i]],
            paint,
            0.65 + 0.22
                * (i as f64 / base.len() as f64 * std::f64::consts::TAU)
                    .cos()
                    .abs(),
            if base.len() > 8 { None } else { stroke.clone() },
        );
    }
    face(faces, base, paint, 0.68, stroke.clone());
    face(faces, top, paint, 1.08, stroke);
}
fn bar(
    faces: &mut Vec<Face>,
    bounds: [f64; 6],
    paint: &Brush,
    stroke: Option<Stroke>,
    shape: &str,
    horizontal: bool,
    peak: Option<f64>,
) {
    let [x0, x1, y0, y1, z0, z1] = bounds;
    let center = [(x0 + x1) / 2., (z0 + z1) / 2.];
    let rounded = matches!(shape, "cylinder" | "cone" | "coneToMax");
    let tapered = matches!(shape, "cone" | "coneToMax" | "pyramid" | "pyramidToMax");
    let corners = if rounded {
        (0..32)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / 32.;
                [a.cos(), a.sin()]
            })
            .collect::<Vec<_>>()
    } else {
        vec![[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
    };
    let factor = if tapered {
        peak.map_or(0., |p| (1. - (y1 - y0).abs() / p.max(1e-9)).clamp(0., 1.))
    } else {
        1.
    };
    let map = |p: [f64; 2], y, f| {
        let x = center[0] + p[0] * (x1 - x0) / 2. * f;
        let z = center[1] + p[1] * (z1 - z0) / 2. * f;
        if horizontal { [y, x, z] } else { [x, y, z] }
    };
    prism(
        faces,
        corners.iter().map(|p| map(*p, y0, 1.)).collect(),
        corners.iter().map(|p| map(*p, y1, factor)).collect(),
        paint,
        stroke,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    chart: Node<'_, '_>,
    plot: Node<'_, '_>,
    kind: Node<'_, '_>,
    series: &[Series<'_>],
    area: Rect,
    base: &TextStyle,
) -> Result<()> {
    let name = kind.tag_name().name();
    let pie = name == "pie3DChart";
    let flat = name == "surfaceChart";
    let camera = Camera::new(chart, area, flat, pie)?;
    let mut faces = Vec::new();
    ensure!(
        series.iter().map(|s| s.values.len()).sum::<usize>() <= 15_000,
        "3D chart exceeds the editable geometry limit"
    );
    if pie {
        pie_faces(ctx, &mut faces, &series[0], kind)?;
        camera.emit(out, faces);
        pie_labels(ctx, out, &camera, &series[0], kind, base)?;
        return Ok(());
    }
    let axes: Vec<_> = plot
        .children()
        .filter(|a| {
            a.is_element()
                && children(kind, "axId").any(|id| {
                    id.attribute("val") == child(*a, "axId").and_then(|n| n.attribute("val"))
                })
        })
        .collect();
    let value_axis = axes
        .iter()
        .copied()
        .find(|n| n.tag_name().name() == "valAx");
    let cat_axis = axes
        .iter()
        .copied()
        .find(|n| matches!(n.tag_name().name(), "catAx" | "dateAx"));
    let (mut low, mut high) = data_range(kind, series);
    if value_axis
        .and_then(|n| child(n, "scaling"))
        .and_then(|n| child(n, "logBase"))
        .is_some()
    {
        let values = logarithmic_values(kind, series)?;
        low = values.iter().copied().fold(f64::INFINITY, f64::min);
        if !matches!(
            val(kind, "grouping", "standard"),
            "stacked" | "percentStacked"
        ) {
            high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        }
    }
    let scale = axis::Scale::new(value_axis, low, high)?;
    let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    ensure!(n > 0, "3D chart has no values");
    let horizontal = name == "bar3DChart" && val(kind, "barDir", "col") == "bar";
    let reversed = cat_axis
        .and_then(|n| child(n, "scaling"))
        .is_some_and(|n| val(n, "orientation", "minMax") == "maxMin");
    let x = |v: f64| if reversed { 1. - v } else { v };
    let y = |v: f64| scale.fraction(v).clamp(0., 1.);
    let grouping = val(kind, "grouping", "standard");
    let stacked = matches!(grouping, "stacked" | "percentStacked");
    let percent = grouping == "percentStacked";
    let mut annotations = Vec::new();
    let mut positive = vec![0.; n];
    let mut negative = vec![0.; n];
    let totals: Vec<f64> = (0..n)
        .map(|i| {
            series
                .iter()
                .filter_map(|s| s.values.get(i).copied().flatten())
                .map(f64::abs)
                .sum()
        })
        .collect();
    if name.starts_with("surface") {
        surface(ctx, &mut faces, kind, series, &scale, reversed, flat)?;
    } else {
        let gap = value(kind, "gapWidth", 150.).clamp(0., 500.) / 100.;
        let depth_gap = value(kind, "gapDepth", 150.).clamp(0., 500.) / 100.;
        for (j, s) in series.iter().enumerate() {
            let depth_series = !stacked && grouping != "clustered";
            let slot = if depth_series {
                1. / series.len() as f64
            } else {
                1.
            };
            let z0 = if depth_series { j as f64 * slot } else { 0. }
                + slot * depth_gap / (2. * (1. + depth_gap));
            let z1 = z0 + slot / (1. + depth_gap);
            let mut previous = None;
            for (i, value) in s.values.iter().enumerate() {
                let Some(mut v) = *value else {
                    previous = None;
                    continue;
                };
                if percent {
                    v = if totals[i] > 0. { v / totals[i] } else { 0. };
                }
                let bottom = if stacked {
                    if v >= 0. {
                        let b = positive[i];
                        positive[i] += v;
                        b
                    } else {
                        let b = negative[i];
                        negative[i] += v;
                        b
                    }
                } else {
                    0.
                };
                let top = bottom + v;
                let center = x((i as f64 + 0.5) / n as f64);
                let paint = point_fill(ctx, s, i, flag(kind, "varyColors", false));
                let label_x = if name == "bar3DChart" {
                    center
                        + if grouping == "clustered" {
                            (j as f64 - (series.len() - 1) as f64 / 2.)
                                / n as f64
                                / (1. + gap)
                                / series.len() as f64
                        } else {
                            0.
                        }
                } else {
                    x(if n == 1 {
                        0.5
                    } else {
                        i as f64 / (n - 1) as f64
                    })
                };
                let point = camera.project(if horizontal {
                    [y(top), label_x, z0]
                } else {
                    [label_x, y(top), z0]
                });
                data_label(
                    ctx,
                    &mut annotations,
                    kind,
                    s,
                    i,
                    point,
                    value.unwrap_or(0.),
                    1.,
                    base,
                    None,
                )?;
                if name == "bar3DChart" {
                    let slots = if grouping == "clustered" {
                        series.len() as f64
                    } else {
                        1.
                    };
                    let width = 1. / n as f64 / (1. + gap) / slots;
                    let offset = if grouping == "clustered" {
                        (j as f64 - (slots - 1.) / 2.) * width
                    } else {
                        0.
                    };
                    let shape = val(s.node, "shape", val(kind, "shape", "box"));
                    ensure!(
                        matches!(
                            shape,
                            "box" | "cylinder" | "cone" | "coneToMax" | "pyramid" | "pyramidToMax"
                        ),
                        "unknown 3D bar shape: {shape}"
                    );
                    bar(
                        &mut faces,
                        [
                            center + offset - width / 2.,
                            center + offset + width / 2.,
                            y(bottom),
                            y(top),
                            z0,
                            z1,
                        ],
                        &paint,
                        shape_stroke(ctx, s.node),
                        shape,
                        horizontal,
                        shape.ends_with("ToMax").then_some(
                            (y(if v >= 0. { scale.high } else { scale.low }) - y(bottom)).abs(),
                        ),
                    );
                } else {
                    let at = x(if n == 1 {
                        0.5
                    } else {
                        i as f64 / (n - 1) as f64
                    });
                    if let Some((px, py, pbase)) = previous {
                        if name == "line3DChart" {
                            face(
                                &mut faces,
                                vec![
                                    [px, py, z0],
                                    [at, y(top), z0],
                                    [at, y(top), z1],
                                    [px, py, z1],
                                ],
                                &paint,
                                1.,
                                s.stroke.clone(),
                            );
                        } else {
                            prism(
                                &mut faces,
                                vec![
                                    [px, pbase, z0],
                                    [at, y(bottom), z0],
                                    [at, y(top), z0],
                                    [px, py, z0],
                                ],
                                vec![
                                    [px, pbase, z1],
                                    [at, y(bottom), z1],
                                    [at, y(top), z1],
                                    [px, py, z1],
                                ],
                                &paint,
                                shape_stroke(ctx, s.node),
                            );
                        }
                    }
                    previous = Some((at, y(top), y(bottom)));
                }
            }
        }
    }
    ensure!(faces.len() <= 500_000, "3D chart exceeds face limit");
    // The back plane and gridlines are intentionally separate from marks so
    // they cannot occlude a bar or a coloured surface band.
    if !flat {
        for (v, p) in [
            (
                "floor",
                vec![
                    [0., y(0.), 0.],
                    [1., y(0.), 0.],
                    [1., y(0.), 1.],
                    [0., y(0.), 1.],
                ],
            ),
            (
                "backWall",
                vec![[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
            ),
        ] {
            if let Some(node) = child(chart, v) {
                polyline(
                    out,
                    p.into_iter().map(|p| camera.project(p)).collect(),
                    fill(ctx, node),
                    shape_stroke(ctx, node),
                    true,
                );
            }
        }
    }
    if let Some(axis) = value_axis.filter(|n| !flag(*n, "delete", false)) {
        let style = text_style(ctx, axis, base)?;
        for v in &scale.ticks {
            let yy = y(*v);
            if !flat && let Some(stroke) = grid_stroke(ctx, axis) {
                let pts = if horizontal {
                    vec![[yy, 0., 0.], [yy, 1., 0.], [yy, 1., 1.]]
                } else {
                    vec![[0., yy, 0.], [0., yy, 1.], [1., yy, 1.]]
                };
                polyline(
                    out,
                    pts.into_iter().map(|p| camera.project(p)).collect(),
                    None,
                    Some(stroke),
                    false,
                );
            }
            if !flat && val(axis, "tickLblPos", "nextTo") != "none" {
                let at = camera.project(if horizontal {
                    [yy, 0., 0.]
                } else {
                    [0., yy, 0.]
                });
                label(
                    out,
                    &ctx.source,
                    Rect {
                        x: at[0] - 38.,
                        y: at[1] - style.size / 2.,
                        width: 32.,
                        height: style.size + 3.,
                    },
                    &numeric(*v, percent),
                    &style,
                    "r",
                );
            }
        }
    }
    camera.emit(out, faces);
    out.extend(annotations);
    if let Some(axis) =
        cat_axis.filter(|n| !flag(*n, "delete", false) && val(*n, "tickLblPos", "nextTo") != "none")
    {
        let style = text_style(ctx, axis, base)?;
        for i in 0..n {
            let xx = x(if name == "bar3DChart" {
                (i as f64 + 0.5) / n as f64
            } else if n == 1 {
                0.5
            } else {
                i as f64 / (n - 1) as f64
            });
            let at = camera.project(if horizontal {
                [y(0.), xx, 0.]
            } else {
                [xx, y(0.), 0.]
            });
            label(
                out,
                &ctx.source,
                Rect {
                    x: at[0] - 30.,
                    y: at[1] + 4.,
                    width: 60.,
                    height: style.size * 2.,
                },
                series[0]
                    .categories
                    .get(i)
                    .map(String::as_str)
                    .unwrap_or(""),
                &style,
                "ctr",
            );
        }
    }
    if let Some(axis) = axes
        .iter()
        .copied()
        .find(|n| n.tag_name().name() == "serAx")
        && !flag(axis, "delete", false)
        && val(axis, "tickLblPos", "nextTo") != "none"
    {
        let style = text_style(ctx, axis, base)?;
        for (j, s) in series.iter().enumerate() {
            let z = if series.len() == 1 {
                0.5
            } else {
                j as f64 / (series.len() - 1) as f64
            };
            let at = camera.project([1., y(0.), z]);
            label(
                out,
                &ctx.source,
                Rect {
                    x: at[0] + 5.,
                    y: at[1] - style.size / 2.,
                    width: 60.,
                    height: style.size * 2.,
                },
                &s.name,
                &style,
                "l",
            );
        }
    }
    Ok(())
}
fn pie_faces(
    ctx: &Context<'_>,
    faces: &mut Vec<Face>,
    s: &Series<'_>,
    kind: Node<'_, '_>,
) -> Result<()> {
    let total = s.values.iter().flatten().map(|v| v.abs()).sum::<f64>();
    ensure!(
        total > 0. && total.is_finite(),
        "3D pie requires a positive total"
    );
    let mut angle = -std::f64::consts::FRAC_PI_2;
    for (i, v) in s.values.iter().enumerate() {
        let v = v.unwrap_or(0.).abs();
        if v == 0. {
            continue;
        }
        let sweep = std::f64::consts::TAU * v / total;
        let explosion = children(s.node, "dPt")
            .find(|p| value(*p, "idx", -1.) == i as f64)
            .map_or_else(
                || value(s.node, "explosion", 0.),
                |p| value(p, "explosion", value(s.node, "explosion", 0.)),
            )
            .clamp(0., 400.)
            / 100.;
        let middle = angle + sweep / 2.;
        let center = [
            0.5 + 0.5 * explosion * middle.cos(),
            0.5 + 0.5 * explosion * middle.sin(),
        ];
        let count = (sweep * 32.).ceil().max(1.) as usize;
        let mut points = vec![[center[0], 0.25, center[1]]];
        points.extend((0..=count).map(|k| {
            let a = angle + sweep * k as f64 / count as f64;
            [center[0] + 0.5 * a.cos(), 0.25, center[1] + 0.5 * a.sin()]
        }));
        let top = points.iter().map(|p| [p[0], 0.4, p[2]]).collect();
        let paint = point_fill(ctx, s, i, flag(kind, "varyColors", true));
        prism(faces, points, top, &paint, shape_stroke(ctx, s.node));
        angle += sweep;
    }
    Ok(())
}
fn pie_labels(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    camera: &Camera,
    s: &Series<'_>,
    kind: Node<'_, '_>,
    base: &TextStyle,
) -> Result<()> {
    let total = s.values.iter().flatten().map(|v| v.abs()).sum::<f64>();
    let mut a = -std::f64::consts::FRAC_PI_2;
    for (i, v) in s.values.iter().enumerate() {
        let v = v.unwrap_or(0.).abs();
        let sweep = std::f64::consts::TAU * v / total;
        let at = camera.project([
            0.5 + 0.35 * (a + sweep / 2.).cos(),
            0.4,
            0.5 + 0.35 * (a + sweep / 2.).sin(),
        ]);
        data_label(ctx, out, kind, s, i, at, v, total, base, None)?;
        a += sweep;
    }
    Ok(())
}
fn clip_height(points: Vec<Point>, height: f64, above: bool) -> Vec<Point> {
    if points.is_empty() {
        return points;
    }
    let mut out = Vec::new();
    let mut prev = *points.last().unwrap();
    for p in points {
        let inside = |p: Point| {
            if above {
                p[1] >= height
            } else {
                p[1] <= height
            }
        };
        let a = inside(prev);
        let b = inside(p);
        if a != b {
            let t = (height - prev[1]) / (p[1] - prev[1]);
            out.push([
                prev[0] + t * (p[0] - prev[0]),
                height,
                prev[2] + t * (p[2] - prev[2]),
            ]);
        }
        if b {
            out.push(p);
        }
        prev = p;
    }
    out
}
fn surface(
    ctx: &Context<'_>,
    faces: &mut Vec<Face>,
    kind: Node<'_, '_>,
    series: &[Series<'_>],
    scale: &axis::Scale,
    reversed: bool,
    flat: bool,
) -> Result<()> {
    let rows = series.len();
    let cols = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    ensure!(
        rows >= 2 && cols >= 2 && rows * cols <= 50_000,
        "surface chart requires a bounded grid of at least 2 by 2"
    );
    let point = |r: usize, c: usize| {
        series[r].values.get(c).copied().flatten().map(|v| {
            let x = c as f64 / (cols - 1) as f64;
            [
                if reversed { 1. - x } else { x },
                scale.fraction(v),
                (r as f64) / (rows - 1) as f64,
            ]
        })
    };
    let wire = flag(kind, "wireframe", false);
    let mut bands = vec![scale.low];
    bands.extend(
        scale
            .ticks
            .iter()
            .copied()
            .filter(|v| *v > scale.low && *v < scale.high),
    );
    bands.push(scale.high);
    ensure!(
        rows * cols * bands.len() <= 250_000,
        "surface chart exceeds the editable geometry limit"
    );
    for (r, row) in series.iter().enumerate().take(rows - 1) {
        for c in 0..cols - 1 {
            let [Some(a), Some(b), Some(d), Some(e)] = [
                point(r, c),
                point(r, c + 1),
                point(r + 1, c),
                point(r + 1, c + 1),
            ] else {
                continue;
            };
            if wire {
                faces.push(Face {
                    points: vec![a, b, e, d]
                        .into_iter()
                        .map(|p| if flat { [p[0], 0., p[2]] } else { p })
                        .collect(),
                    fill: None,
                    stroke: Some(line_style(row.fill.clone(), 0.7)),
                });
                continue;
            }
            for tri in [vec![a, b, e], vec![a, e, d]] {
                for (i, band) in bands.windows(2).enumerate() {
                    let a = scale.fraction(band[0]);
                    let b = scale.fraction(band[1]);
                    let polygon =
                        clip_height(clip_height(tri.clone(), a.min(b), true), a.max(b), false);
                    if polygon.len() < 3 {
                        continue;
                    }
                    let style = child(kind, "bandFmts").and_then(|n| {
                        children(n, "bandFmt").find(|b| value(*b, "idx", -1.) == i as f64)
                    });
                    let paint = style
                        .and_then(|n| fill(ctx, n))
                        .unwrap_or_else(|| palette(ctx, i));
                    face(
                        faces,
                        polygon
                            .into_iter()
                            .map(|p| if flat { [p[0], 0., p[2]] } else { p })
                            .collect(),
                        &paint,
                        1.,
                        style.and_then(|n| shape_stroke(ctx, n)),
                    );
                }
            }
        }
    }
    Ok(())
}

pub(super) fn legend(
    ctx: &Context<'_>,
    plot: Node<'_, '_>,
    kind: Node<'_, '_>,
    series: &[Series<'_>],
) -> Result<Vec<(String, Brush)>> {
    let axis = children(plot, "valAx").find(|a| {
        children(kind, "axId")
            .any(|id| id.attribute("val") == child(*a, "axId").and_then(|n| n.attribute("val")))
    });
    let (low, high) = data_range(kind, series);
    let scale = axis::Scale::new(axis, low, high)?;
    let mut values = vec![scale.low];
    values.extend(
        scale
            .ticks
            .iter()
            .copied()
            .filter(|v| *v > scale.low && *v < scale.high),
    );
    values.push(scale.high);
    Ok(values
        .windows(2)
        .enumerate()
        .map(|(i, v)| {
            let style = child(kind, "bandFmts")
                .and_then(|n| children(n, "bandFmt").find(|b| value(*b, "idx", -1.) == i as f64));
            (
                format!("{}–{}", numeric(v[0], false), numeric(v[1], false)),
                style
                    .and_then(|n| fill(ctx, n))
                    .unwrap_or_else(|| palette(ctx, i)),
            )
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pptx::read::package::parse;

    fn camera(view: &str, width: f64, height: f64, pie: bool) -> Camera {
        let xml = format!(
            "<c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:view3D>{view}</c:view3D></c:chart>"
        );
        let doc = parse(&xml).unwrap();
        Camera::new(
            doc.root_element(),
            Rect {
                x: 0.,
                y: 0.,
                width,
                height,
            },
            false,
            pie,
        )
        .unwrap()
    }

    #[test]
    fn explicit_dimensions_use_plot_width_and_omitted_height_uses_auto_scaling() {
        let view = "<c:rotX val=\"0\"/><c:hPercent val=\"200\"/><c:rotY val=\"90\"/><c:depthPercent val=\"50\"/><c:rAngAx val=\"1\"/>";
        let c = camera(view, 800., 200., false);
        let origin = c.raw([0.5, 0.5, 0.5]);
        assert!((c.raw([1., 0.5, 0.5])[0] - origin[0] - 0.5).abs() < 1e-9);
        assert!((c.raw([0.5, 1., 0.5])[1] - origin[1] + 1.).abs() < 1e-9);
        assert!((c.raw([0.5, 0.5, 1.])[0] - origin[0] - 0.25).abs() < 1e-9);
        let other_viewport = camera(view, 200., 800., false);
        assert_eq!(c.raw([1., 1., 1.]), other_viewport.raw([1., 1., 1.]));
        assert_eq!(camera("", 800., 200., false).height, 0.25);
        assert_eq!(
            camera("<c:hPercent val=\"100%\"/>", 800., 200., false).height,
            1.
        );
    }

    #[test]
    fn office_perspective_is_twice_the_field_of_view_and_right_axes_override_it() {
        let c = camera(
            "<c:hPercent val=\"100\"/><c:rAngAx val=\"0\"/><c:perspective val=\"60\"/>",
            400.,
            400.,
            false,
        );
        let radius = 3f64.sqrt() / 2.;
        assert!((radius / c.distance.unwrap() - 15f64.to_radians().sin()).abs() < 1e-12);
        let zero = camera(
            "<c:hPercent val=\"100\"/><c:rAngAx val=\"0\"/><c:perspective val=\"0\"/>",
            400.,
            400.,
            false,
        );
        assert!((radius / zero.distance.unwrap() - 0.05f64.to_radians().sin()).abs() < 1e-12);
        assert!(
            camera(
                "<c:rAngAx val=\"1\"/><c:perspective val=\"200\"/>",
                400.,
                400.,
                false
            )
            .distance
            .is_none()
        );
        for rotation in [0, 45, 90, 180, 270, 360] {
            let c = camera(
                &format!(
                    "<c:rotX val=\"-90\"/><c:rotY val=\"{rotation}\"/><c:rAngAx val=\"0\"/><c:perspective val=\"240\"/>"
                ),
                400.,
                300.,
                false,
            );
            for x in [0., 1.] {
                for y in [0., 1.] {
                    for z in [0., 1.] {
                        let p = c.project([x, y, z]);
                        assert!(p[0].is_finite() && p[1].is_finite());
                        assert!(
                            (-1e-8..=400.00000001).contains(&p[0])
                                && (-1e-8..=300.00000001).contains(&p[1])
                        );
                    }
                }
            }
        }
    }
}
