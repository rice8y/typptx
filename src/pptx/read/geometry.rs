use super::package::*;
use crate::ir::*;
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;
use std::collections::BTreeMap;

pub(super) fn bounds(transform: Node<'_, '_>) -> Result<Rect> {
    let off = child(transform, "off").context("shape transform has no offset")?;
    let ext = child(transform, "ext").context("shape transform has no size")?;
    let coordinate = |n: Node<'_, '_>, key: &str| -> Result<f64> {
        let value = n
            .attribute(key)
            .with_context(|| format!("missing transform {key}"))?
            .parse::<f64>()?
            / 12700.;
        ensure!(
            value.is_finite() && value.abs() <= 10_000_000.,
            "invalid shape coordinate"
        );
        Ok(value)
    };
    let out = Rect {
        x: coordinate(off, "x")?,
        y: coordinate(off, "y")?,
        width: coordinate(ext, "cx")?,
        height: coordinate(ext, "cy")?,
    };
    ensure!(
        out.width >= 0. && out.height >= 0.,
        "negative shape dimensions"
    );
    Ok(out)
}

pub(super) fn rect_commands(w: f64, h: f64) -> Vec<PathCommand> {
    polygon(&[[0., 0.], [w, 0.], [w, h], [0., h]])
}

pub(super) fn shapes(
    geometry: Option<Node<'_, '_>>,
    bounds: Rect,
    fill: Option<Brush>,
    stroke: Option<Stroke>,
) -> Result<Vec<Element>> {
    let Some(geometry) = geometry else {
        return Ok(vec![Element::Shape(VectorShape {
            bounds,
            commands: rect_commands(bounds.width, bounds.height),
            fill,
            stroke,
        })]);
    };
    if geometry.tag_name().name() == "prstGeom" {
        static DEFINITIONS: std::sync::OnceLock<roxmltree::Document<'static>> =
            std::sync::OnceLock::new();
        let definitions = DEFINITIONS.get_or_init(|| {
            parse(include_str!("../../../assets/ooxml/preset-shapes.xml"))
                .expect("valid bundled DrawingML presets")
        });
        if let Some(definition) = child(
            definitions.root_element(),
            geometry.attribute("prst").unwrap_or(""),
        ) {
            let xml = definition.document().input_text();
            let overrides: Vec<_> = child(geometry, "avLst")
                .into_iter()
                .flat_map(|n| children(n, "gd"))
                .collect();
            let mut custom = String::from(
                "<custGeom xmlns:ns0=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><avLst>",
            );
            for gd in child(definition, "avLst")
                .into_iter()
                .flat_map(|n| children(n, "gd"))
            {
                if !overrides
                    .iter()
                    .any(|n| n.attribute("name") == gd.attribute("name"))
                {
                    custom.push_str(&xml[gd.range()]);
                }
            }
            for gd in overrides {
                custom.push_str(&format!(
                    "<gd name=\"{}\" fmla=\"{}\"/>",
                    gd.attribute("name").unwrap_or(""),
                    gd.attribute("fmla")
                        .unwrap_or("")
                        .replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('"', "&quot;")
                ));
            }
            custom.push_str("</avLst>");
            for name in ["gdLst", "pathLst"] {
                if let Some(n) = child(definition, name) {
                    custom.push_str(&xml[n.range()]);
                }
            }
            custom.push_str("</custGeom>");
            let document = parse(&custom)?;
            return shapes(Some(document.root_element()), bounds, fill, stroke);
        }
    }
    let mut shapes = Vec::new();
    if geometry.tag_name().name() == "custGeom" {
        let paths = child(geometry, "pathLst").context("custom geometry has no paths")?;
        for path in children(paths, "path") {
            let w = number(path, "w", bounds.width * 12700.).max(1.);
            let h = number(path, "h", bounds.height * 12700.).max(1.);
            let mut vars = guides(geometry, w, h)?;
            vars.insert("w".into(), w);
            vars.insert("h".into(), h);
            let mut commands = Vec::new();
            let mut cursor = [0., 0.];
            for segment in path.children().filter(|n| n.is_element()) {
                let point = |p: Node<'_, '_>| -> Result<[f64; 2]> {
                    Ok([
                        resolve(p.attribute("x").context("path point has no x")?, &vars)?
                            * bounds.width
                            / w,
                        resolve(p.attribute("y").context("path point has no y")?, &vars)?
                            * bounds.height
                            / h,
                    ])
                };
                match segment.tag_name().name() {
                    "moveTo" | "lnTo" => {
                        let p = point(child(segment, "pt").context("path segment has no point")?)?;
                        commands.push(if segment.tag_name().name() == "moveTo" {
                            PathCommand::Move(p)
                        } else {
                            PathCommand::Line(p)
                        });
                        cursor = p;
                    }
                    "cubicBezTo" => {
                        let points: Vec<_> =
                            children(segment, "pt").map(point).collect::<Result<_>>()?;
                        ensure!(points.len() == 3, "cubic path requires three points");
                        commands.push(PathCommand::Cubic([points[0], points[1], points[2]]));
                        cursor = points[2];
                    }
                    "quadBezTo" => {
                        let points: Vec<_> =
                            children(segment, "pt").map(point).collect::<Result<_>>()?;
                        ensure!(points.len() == 2, "quadratic path requires two points");
                        commands.push(PathCommand::Cubic([
                            [
                                cursor[0] + (points[0][0] - cursor[0]) * 2. / 3.,
                                cursor[1] + (points[0][1] - cursor[1]) * 2. / 3.,
                            ],
                            [
                                points[1][0] + (points[0][0] - points[1][0]) * 2. / 3.,
                                points[1][1] + (points[0][1] - points[1][1]) * 2. / 3.,
                            ],
                            points[1],
                        ]));
                        cursor = points[1];
                    }
                    "arcTo" => {
                        let value = |key: &str| {
                            resolve(
                                segment
                                    .attribute(key)
                                    .with_context(|| format!("arc has no {key}"))?,
                                &vars,
                            )
                        };
                        let rx = value("wR")? * bounds.width / w;
                        let ry = value("hR")? * bounds.height / h;
                        let start = value("stAng")? / 60_000.;
                        let sweep = value("swAng")? / 60_000.;
                        ensure!(
                            rx >= 0. && ry >= 0. && sweep.abs() <= 360.001,
                            "invalid elliptical arc"
                        );
                        // Resolve ray angles in the path coordinate system,
                        // before it is stretched to the shape's dimensions.
                        let (start, sweep) =
                            ellipse_sweep(value("wR")?, value("hR")?, start, sweep);
                        cursor = parametric_arc(&mut commands, cursor, rx, ry, start, sweep);
                    }
                    "close" => commands.push(PathCommand::Close),
                    other => bail!("unsupported custom path command: {other}"),
                }
            }
            // Intermediate guide products can exceed EMU coordinate ranges
            // (e.g. circular-arrow intersection formulas square determinants).
            // Apply the coordinate bound only after the path is resolved.
            for command in &commands {
                let points: &[[f64; 2]] = match command {
                    PathCommand::Move(p) | PathCommand::Line(p) => std::slice::from_ref(p),
                    PathCommand::Cubic(p) => p,
                    PathCommand::Close => &[],
                };
                ensure!(
                    points
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && v.abs() <= 1e15),
                    "invalid resolved path coordinate"
                );
            }
            let fill = path_fill(fill.clone(), path.attribute("fill").unwrap_or("norm"))?;
            let stroke = if boolean(path, "stroke", true) {
                stroke.clone()
            } else {
                None
            };
            shapes.push(Element::Shape(VectorShape {
                bounds,
                commands,
                fill,
                stroke,
            }));
        }
    } else {
        let name = geometry.attribute("prst").unwrap_or("rect");
        bail!("unsupported preset geometry: {name}");
    }
    Ok(shapes)
}

fn polygon(points: &[[f64; 2]]) -> Vec<PathCommand> {
    let mut out = Vec::new();
    for (i, p) in points.iter().enumerate() {
        out.push(if i == 0 {
            PathCommand::Move(*p)
        } else {
            PathCommand::Line(*p)
        });
    }
    out.push(PathCommand::Close);
    out
}

fn path_fill(fill: Option<Brush>, mode: &str) -> Result<Option<Brush>> {
    if mode == "none" {
        return Ok(None);
    }
    let (factor, lighten) = match mode {
        "norm" => return Ok(fill),
        "lighten" => (0.6, true),
        "lightenLess" => (0.8, true),
        "darken" => (0.6, false),
        "darkenLess" => (0.8, false),
        _ => bail!("unsupported path fill mode: {mode}"),
    };
    let transform = |c: &mut [u8; 4]| {
        for v in &mut c[..3] {
            *v = (f64::from(*v) * factor + if lighten { 255. * (1. - factor) } else { 0. }).round()
                as u8;
        }
    };
    let mut fill = fill;
    match &mut fill {
        Some(Brush::Solid { color }) => transform(color),
        Some(
            Brush::Linear { stops, .. } | Brush::Radial { stops, .. } | Brush::Conic { stops, .. },
        ) => {
            for (_, color) in stops {
                transform(color);
            }
        }
        None => {}
    }
    Ok(fill)
}

fn ellipse_sweep(rx: f64, ry: f64, start: f64, sweep: f64) -> (f64, f64) {
    // DrawingML specifies geometric (ray) angles, not the ellipse parameter.
    // They coincide at the axes and on circles but differ elsewhere.
    let end = ellipse_angle(rx, ry, (start + sweep).to_radians());
    let start = ellipse_angle(rx, ry, start.to_radians());
    let tau = std::f64::consts::TAU;
    let delta = if sweep.abs() >= 359.99999 {
        tau * sweep.signum()
    } else if sweep >= 0. {
        (end - start).rem_euclid(tau)
    } else {
        -(start - end).rem_euclid(tau)
    };
    (start, delta)
}

fn parametric_arc(
    commands: &mut Vec<PathCommand>,
    current: [f64; 2],
    rx: f64,
    ry: f64,
    start: f64,
    delta: f64,
) -> [f64; 2] {
    let steps = (delta.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.) as usize;
    let step = delta / steps as f64;
    let center = [current[0] - rx * start.cos(), current[1] - ry * start.sin()];
    let mut end = current;
    for i in 0..steps {
        let a = start + step * i as f64;
        let b = a + step;
        let k = 4. / 3. * ((b - a) / 4.).tan();
        end = [center[0] + rx * b.cos(), center[1] + ry * b.sin()];
        commands.push(PathCommand::Cubic([
            [
                center[0] + rx * (a.cos() - k * a.sin()),
                center[1] + ry * (a.sin() + k * a.cos()),
            ],
            [
                center[0] + rx * (b.cos() + k * b.sin()),
                center[1] + ry * (b.sin() - k * b.cos()),
            ],
            end,
        ]));
    }
    end
}

fn ellipse_angle(rx: f64, ry: f64, angle: f64) -> f64 {
    if rx == 0. || ry == 0. {
        angle
    } else {
        (rx * angle.sin()).atan2(ry * angle.cos())
    }
}

fn guides(node: Node<'_, '_>, w: f64, h: f64) -> Result<BTreeMap<String, f64>> {
    let ss = w.min(h);
    let mut vars: BTreeMap<_, _> = [
        ("w", w),
        ("h", h),
        ("l", 0.),
        ("t", 0.),
        ("r", w),
        ("b", h),
        ("hc", w / 2.),
        ("vc", h / 2.),
        ("ss", ss),
        ("ls", w.max(h)),
        ("cd2", 10_800_000.),
        ("cd4", 5_400_000.),
        ("cd8", 2_700_000.),
        ("3cd4", 16_200_000.),
        ("3cd8", 8_100_000.),
        ("5cd8", 13_500_000.),
        ("7cd8", 18_900_000.),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    for d in [2, 3, 4, 5, 6, 8, 10, 12, 16, 32] {
        vars.insert(format!("wd{d}"), w / d as f64);
        vars.insert(format!("hd{d}"), h / d as f64);
        vars.insert(format!("ssd{d}"), ss / d as f64);
    }
    for list in ["avLst", "gdLst"] {
        if let Some(list) = child(node, list) {
            let mut pending: Vec<_> = children(list, "gd").collect();
            ensure!(pending.len() <= 1024, "too many geometry guides");
            while !pending.is_empty() {
                let before = pending.len();
                pending.retain(|n| {
                    if let (Some(name), Some(formula)) = (n.attribute("name"), n.attribute("fmla"))
                        && let Ok(value) = formula_value(formula, &vars)
                    {
                        vars.insert(name.into(), value);
                        false
                    } else {
                        true
                    }
                });
                ensure!(
                    pending.len() < before,
                    "unresolved or unsupported geometry guide: {} = {}",
                    pending
                        .first()
                        .and_then(|n| n.attribute("name"))
                        .unwrap_or(""),
                    pending
                        .first()
                        .and_then(|n| n.attribute("fmla"))
                        .unwrap_or("")
                );
            }
        }
    }
    Ok(vars)
}
fn resolve(value: &str, vars: &BTreeMap<String, f64>) -> Result<f64> {
    let value = vars
        .get(value)
        .copied()
        .or_else(|| value.parse().ok())
        .context("unknown geometry coordinate")?;
    ensure!(value.is_finite(), "invalid geometry coordinate");
    Ok(value)
}
fn formula_value(formula: &str, vars: &BTreeMap<String, f64>) -> Result<f64> {
    let mut parts = formula.split_whitespace();
    let op = parts.next().context("empty geometry formula")?;
    let args: Vec<_> = parts.map(|s| resolve(s, vars)).collect::<Result<_>>()?;
    let x = *args.first().context("geometry formula needs an operand")?;
    let y = args.get(1).copied().unwrap_or(0.);
    let z = args.get(2).copied().unwrap_or(0.);
    let v = match op {
        "val" => x,
        "*/" => x * y / z,
        "+-" => x + y - z,
        "+/" => (x + y) / z,
        "?:" => {
            if x > 0. {
                y
            } else {
                z
            }
        }
        "abs" => x.abs(),
        "min" => x.min(y),
        "max" => x.max(y),
        "pin" => y.max(x).min(z),
        "sqrt" => x.sqrt(),
        "mod" => (x * x + y * y + z * z).sqrt(),
        "at2" => y.atan2(x).to_degrees() * 60_000.,
        "sin" => x * (y / 60_000.).to_radians().sin(),
        "cos" => x * (y / 60_000.).to_radians().cos(),
        "tan" => x * (y / 60_000.).to_radians().tan(),
        "cat2" => x * z.atan2(y).cos(),
        "sat2" => x * z.atan2(y).sin(),
        _ => bail!("unsupported geometry formula: {op}"),
    };
    ensure!(v.is_finite(), "non-finite geometry formula");
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawingml_preset_resolves_at_different_aspect_ratios() {
        let definitions = parse(include_str!("../../../assets/ooxml/preset-shapes.xml")).unwrap();
        let names: Vec<_> = definitions
            .root_element()
            .children()
            .filter(|n| n.is_element())
            .map(|n| n.tag_name().name())
            .collect();
        assert_eq!(names.len(), 187);
        for name in names {
            let xml = format!("<prstGeom prst=\"{name}\"/>");
            let doc = parse(&xml).unwrap();
            for (width, height) in [(200., 100.), (100., 200.), (100., 100.)] {
                let result = shapes(
                    Some(doc.root_element()),
                    Rect {
                        width,
                        height,
                        ..Rect::default()
                    },
                    Some(Brush::Solid {
                        color: [100, 150, 200, 127],
                    }),
                    None,
                );
                let elements =
                    result.unwrap_or_else(|error| panic!("{name} {width}x{height}: {error:#}"));
                assert!(!elements.is_empty(), "{name}");
                for element in elements {
                    let Element::Shape(shape) = element else {
                        panic!("{name}")
                    };
                    for command in shape.commands {
                        let points = match command {
                            PathCommand::Move(p) | PathCommand::Line(p) => vec![p],
                            PathCommand::Cubic(p) => p.to_vec(),
                            PathCommand::Close => vec![],
                        };
                        assert!(points.iter().flatten().all(|v| v.is_finite()), "{name}");
                    }
                }
            }
        }
    }
}
