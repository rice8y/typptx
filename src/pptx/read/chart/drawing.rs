//! Editable vector marks, clipped paths, and chart labels.
use super::{
    Brush, Context, Element, Node, Paragraph, PathCommand, Rect, Result, Run, Series, Stroke,
    TextBlock, TextStyle, VectorShape, boolean, bubble, child, children, content, fill, flag,
    geometry, numeric, shape_stroke, spline, text_style, value,
};

pub(super) fn rectangle(
    out: &mut Vec<Element>,
    bounds: Rect,
    fill: Option<Brush>,
    stroke: Option<Stroke>,
) {
    if fill.is_some() || stroke.is_some() {
        out.push(Element::Shape(VectorShape {
            bounds,
            commands: geometry::rect_commands(bounds.width, bounds.height),
            fill,
            stroke,
        }));
    }
}
pub(super) fn polyline(
    out: &mut Vec<Element>,
    points: Vec<[f64; 2]>,
    fill: Option<Brush>,
    stroke: Option<Stroke>,
    closed: bool,
) {
    if points.len() < 2 {
        return;
    }
    let x = points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let y = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let right = points
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let bottom = points
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let mut commands: Vec<_> = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == 0 {
                PathCommand::Move([p[0] - x, p[1] - y])
            } else {
                PathCommand::Line([p[0] - x, p[1] - y])
            }
        })
        .collect();
    if closed {
        commands.push(PathCommand::Close);
    }
    out.push(Element::Shape(VectorShape {
        bounds: Rect {
            x,
            y,
            width: right - x,
            height: bottom - y,
        },
        commands,
        fill,
        stroke,
    }));
}

pub(super) fn draw_series_path(
    out: &mut Vec<Element>,
    points: &mut Vec<[f64; 2]>,
    bottom: &mut Vec<[f64; 2]>,
    series: &Series<'_>,
    area_chart: bool,
    connected: bool,
    area: Rect,
) {
    let mut top = std::mem::take(points);
    if area_chart {
        top.extend(std::mem::take(bottom).into_iter().rev());
        polyline(
            out,
            clip_polygon(top, area),
            Some(series.fill.clone()),
            series.stroke.clone(),
            true,
        );
    } else if connected && series.smooth {
        spline::draw(out, &top, series.stroke.clone(), area);
    } else if connected {
        let mut run = Vec::new();
        for pair in top.windows(2) {
            if let Some([a, b]) = clip_segment(pair[0], pair[1], area) {
                if run.last().is_some_and(|last: &[f64; 2]| {
                    (last[0] - a[0]).abs() > 1e-8 || (last[1] - a[1]).abs() > 1e-8
                }) {
                    polyline(
                        out,
                        std::mem::take(&mut run),
                        None,
                        series.stroke.clone(),
                        false,
                    );
                }
                if run.is_empty() {
                    run.push(a);
                }
                run.push(b);
            } else {
                polyline(
                    out,
                    std::mem::take(&mut run),
                    None,
                    series.stroke.clone(),
                    false,
                );
            }
        }
        polyline(out, run, None, series.stroke.clone(), false);
    }
}

pub(super) fn clip_segment(a: [f64; 2], b: [f64; 2], r: Rect) -> Option<[[f64; 2]; 2]> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut enter, mut exit) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-d[0], a[0] - r.x),
        (d[0], r.right() - a[0]),
        (-d[1], a[1] - r.y),
        (d[1], r.bottom() - a[1]),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else if p < 0. {
            enter = enter.max(q / p);
        } else {
            exit = exit.min(q / p);
        }
        if enter > exit {
            return None;
        }
    }
    Some([
        [a[0] + enter * d[0], a[1] + enter * d[1]],
        [a[0] + exit * d[0], a[1] + exit * d[1]],
    ])
}

pub(super) fn clip_polygon(mut points: Vec<[f64; 2]>, r: Rect) -> Vec<[f64; 2]> {
    for (axis, edge, lower) in [
        (0, r.x, true),
        (0, r.right(), false),
        (1, r.y, true),
        (1, r.bottom(), false),
    ] {
        let input = std::mem::take(&mut points);
        let Some(mut a) = input.last().copied() else {
            break;
        };
        let inside = |p: [f64; 2]| {
            if lower {
                p[axis] >= edge
            } else {
                p[axis] <= edge
            }
        };
        for b in input {
            if inside(a) != inside(b) {
                let t = (edge - a[axis]) / (b[axis] - a[axis]);
                points.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
            }
            if inside(b) {
                points.push(b);
            }
            a = b;
        }
    }
    points
}
pub(super) fn label(
    out: &mut Vec<Element>,
    source: &str,
    bounds: Rect,
    value: &str,
    style: &TextStyle,
    alignment: &str,
) {
    if value.is_empty() {
        return;
    }
    let run = Run {
        text: value.into(),
        style: style.clone(),
        hyperlink: None,
        first_slide_number: None,
        math: None,
        math_inline: false,
        math_justification: None,
        advances: Vec::new(),
        source_line: 0,
        source_width: None,
    };
    let p = Paragraph {
        rtl: false,
        margin_right: 0.,
        runs: vec![run],
        lines: Vec::new(),
        level: 0,
        bullet: None,
        margin_left: 0.,
        indent: 0.,
        alignment: alignment.into(),
        line_spacing: style.size * 1.2,
        space_before: 0.,
        space_after: 0.,
        tab_stops: Vec::new(),
        break_latin: false,
    };
    out.push(Element::Text(TextBlock {
        placeholder: None,
        text_rotation: 0.,
        inset: [0.; 4],
        vertical_alignment: Some("t".into()),
        mirror_x: false,
        vertical: None,
        clip: None,
        font_scale: None,
        columns: 1,
        column_spacing: 0.,
        fit_to_frame: false,
        source_id: source.into(),
        role: "text".into(),
        bounds,
        paragraphs: vec![p],
        wrap: true,
    }));
}
pub(super) fn marker(
    ctx: &Context<'_>,
    out: &mut Vec<Element>,
    s: &Series<'_>,
    index: usize,
    at: [f64; 2],
    default: bool,
) -> Result<()> {
    if s.pictures.draw(out, Some(index), at, None) {
        return Ok(());
    }
    let local = children(s.node, "dPt")
        .find(|p| value(*p, "idx", -1.) == index as f64)
        .and_then(|p| child(p, "marker"));
    let inherited = child(s.node, "marker");
    let m = local.or(inherited);
    let symbol = local
        .and_then(|m| child(m, "symbol"))
        .or_else(|| inherited.and_then(|m| child(m, "symbol")))
        .and_then(|n| n.attribute("val"))
        .unwrap_or(if default || m.is_some() {
            "circle"
        } else {
            "none"
        });
    if symbol == "none" {
        return Ok(());
    }
    let size = m.map_or(5., |m| value(m, "size", 5.)).clamp(2., 72.);
    let shape = match symbol {
        "circle" => "ellipse",
        "diamond" => "diamond",
        "triangle" => "triangle",
        _ => "rect",
    };
    let fill = m
        .and_then(|m| fill(ctx, m))
        .unwrap_or_else(|| s.fill.clone());
    let stroke = m.and_then(|n| shape_stroke(ctx, n));
    out.extend(geometry::preset(
        shape,
        Rect {
            x: at[0] - size / 2.,
            y: at[1] - size / 2.,
            width: size,
            height: size,
        },
        Some(fill),
        stroke,
    )?);
    Ok(())
}
#[allow(clippy::too_many_arguments)]
pub(super) fn data_label(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    s: &Series<'_>,
    i: usize,
    at: [f64; 2],
    v: f64,
    total: f64,
    base: &TextStyle,
    bubble_radius: Option<f64>,
) -> Result<()> {
    let Some(labels) = child(s.node, "dLbls").or_else(|| child(kind, "dLbls")) else {
        return Ok(());
    };
    let local = children(labels, "dLbl").find(|n| value(*n, "idx", -1.) == i as f64);
    if local.is_some_and(|n| flag(n, "delete", false)) {
        return Ok(());
    }
    let enabled = |key| {
        local
            .and_then(|n| child(n, key))
            .map(|n| boolean(n, "val", true))
            .unwrap_or_else(|| flag(labels, key, false))
    };
    let mut parts = Vec::new();
    if enabled("showSerName") {
        parts.push(s.name.clone());
    }
    if enabled("showCatName") {
        parts.push(s.categories.get(i).cloned().unwrap_or_default());
    }
    if enabled("showVal") {
        parts.push(numeric(v, false));
    }
    if enabled("showBubbleSize")
        && let Some(size) = s
            .bubble_sizes
            .as_ref()
            .and_then(|sizes| sizes.get(i))
            .copied()
            .flatten()
    {
        parts.push(numeric(size, false));
    }
    if enabled("showPercent") && total > 0. {
        parts.push(format!("{:.0}%", v / total * 100.));
    }
    let explicit = local.map(content::text).transpose()?.flatten();
    let range = local
        .and_then(|n| content::extension(n, "showDataLabelsRange"))
        .or_else(|| content::extension(labels, "showDataLabelsRange"));
    if explicit.is_none() && range.is_some_and(|n| boolean(n, "val", true)) {
        if let Some(cached) = &s.range_labels {
            if let Some(Some(value)) = cached.get(i) {
                parts.push(value.clone());
            }
        } else {
            ctx.issue(
                "unsupported_pptx_chart",
                "Data labels refer to a range without cached text.",
            );
        }
    }
    let value = explicit.unwrap_or_else(|| parts.join(" "));
    let style = text_style(ctx, labels, base)?;
    let style = text_style(ctx, local.unwrap_or(labels), &style)?;
    let (bounds, align) = if let Some(radius) = bubble_radius {
        bubble::label_frame(labels, local, at, radius, style.size)
    } else {
        (
            Rect {
                x: at[0] - 28.,
                y: at[1] - style.size / 2.,
                width: 56.,
                height: style.size * 2.,
            },
            "ctr",
        )
    };
    label(out, &ctx.source, bounds, &value, &style, align);
    Ok(())
}
