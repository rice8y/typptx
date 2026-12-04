//! Stock decorations use the first/last series for bodies and all series for
//! high/low lines. Missing cached points are zero, as in native Office charts.
use super::{
    Brush, Context, Element, Node, Rect, Result, Series, Stroke, axis, chart_percent, child,
    children, clip_segment, geometry, line_style, number, polyline, rectangle, value,
};

fn black_line() -> Stroke {
    let mut line = line_style(
        Brush::Solid {
            color: [0, 0, 0, 255],
        },
        1.,
    );
    line.cap = "butt".into();
    line
}

fn stroke(ctx: &Context<'_>, owner: Node<'_, '_>) -> Option<Stroke> {
    child(owner, "spPr")
        .and_then(|p| child(p, "ln"))
        .map_or_else(|| Some(black_line()), |line| ctx.theme.stroke(line, None))
}

fn segment(out: &mut Vec<Element>, a: [f64; 2], b: [f64; 2], line: Option<Stroke>, area: Rect) {
    if let Some(line) = line
        && let Some([a, b]) = clip_segment(a, b, area)
    {
        polyline(out, vec![a, b], None, Some(line), false);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ctx: &Context<'_>,
    out: &mut Vec<Element>,
    plot: Node<'_, '_>,
    series: &[Series<'_>],
    scale: &axis::Scale,
    area: Rect,
    count: usize,
    bands: f64,
    position: impl Fn(usize) -> f64,
) {
    let y = |v| area.bottom() - scale.fraction(v) * area.height;
    let at = |s: &Series<'_>, i| s.values.get(i).copied().flatten().unwrap_or(0.);
    for (name, drop) in [("dropLines", true), ("hiLowLines", false)] {
        if let Some(owner) = child(plot, name) {
            let line = stroke(ctx, owner);
            for i in 0..count {
                if !(area.x..=area.right()).contains(&position(i)) {
                    continue;
                }
                let low = series
                    .iter()
                    .map(|s| at(s, i))
                    .fold(f64::INFINITY, f64::min);
                let high = series
                    .iter()
                    .map(|s| at(s, i))
                    .fold(f64::NEG_INFINITY, f64::max);
                let (a, b) = if drop {
                    (y(low).min(y(high)), area.bottom())
                } else {
                    (y(low), y(high))
                };
                segment(out, [position(i), a], [position(i), b], line.clone(), area);
            }
        }
    }
    let Some(bars) = child(plot, "upDownBars") else {
        return;
    };
    let (Some(first), Some(last)) = (series.first(), series.last()) else {
        return;
    };
    if series.len() < 2 || count == 0 {
        return;
    }
    let gap = chart_percent(bars, "gapWidth", 150.).clamp(0., 500.) / 100.;
    let width = (area.width / bands / (1. + gap)).min(area.width);
    for i in 0..count {
        if !(area.x..=area.right()).contains(&position(i)) {
            continue;
        }
        let (a, b) = (y(at(first, i)), y(at(last, i)));
        if a.min(b) > area.bottom() || a.max(b) < area.y {
            continue;
        }
        // Office selects up/down formatting in display coordinates, so reversing
        // the value axis also swaps the styles. Equal values use down formatting.
        let up = b < a;
        let owner = child(bars, if up { "upBars" } else { "downBars" });
        let properties = owner.and_then(|n| child(n, "spPr"));
        let fill = if properties.is_some_and(|p| child(p, "noFill").is_some()) {
            None
        } else {
            properties
                .and_then(|p| ctx.theme.brush(p, None))
                .or_else(|| {
                    let c = if up { 249 } else { 63 };
                    Some(Brush::Solid {
                        color: [c, c, c, 255],
                    })
                })
        };
        let line = owner.map_or_else(|| Some(black_line()), |owner| stroke(ctx, owner));
        let raw_top = a.min(b);
        let raw_bottom = a.max(b).max(raw_top + 0.24);
        let top = raw_top.clamp(area.y, area.bottom());
        let bottom = raw_bottom.min(area.bottom());
        let x = (position(i) - width / 2.).clamp(area.x, area.right() - width);
        let clipped = raw_top < area.y || raw_bottom > area.bottom();
        // At mid-category endpoints Office moves the whole body into the plot.
        rectangle(
            out,
            Rect {
                x,
                y: top,
                width,
                height: bottom - top,
            },
            fill,
            if clipped { None } else { line.clone() },
        );
        if clipped {
            let corners = [
                [x, raw_top],
                [x + width, raw_top],
                [x + width, raw_bottom],
                [x, raw_bottom],
                [x, raw_top],
            ];
            for edge in corners.windows(2) {
                segment(out, edge[0], edge[1], line.clone(), area);
            }
        }
    }
}

pub(super) fn marker(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    s: &Series<'_>,
    series_index: usize,
    index: usize,
    at: [f64; 2],
) -> Result<()> {
    if s.pictures.draw(out, Some(index), at, None) {
        return Ok(());
    }
    let point = children(s.node, "dPt")
        .find(|p| value(*p, "idx", -1.) == index as f64)
        .and_then(|p| child(p, "marker"));
    let series = child(s.node, "marker");
    let default = [
        "diamond", "square", "triangle", "x", "star", "circle", "plus",
    ][series_index % 7];
    let symbol = point
        .and_then(|m| child(m, "symbol"))
        .or_else(|| series.and_then(|m| child(m, "symbol")))
        .and_then(|n| n.attribute("val"))
        .unwrap_or(default);
    if symbol == "none" {
        return Ok(());
    }
    let symbol = if symbol == "auto" { default } else { symbol };
    let size = point
        .and_then(|m| child(m, "size"))
        .or_else(|| series.and_then(|m| child(m, "size")))
        .map_or(9., |n| number(n, "val", 9.))
        .clamp(2., 72.);
    let properties = point.and_then(|m| child(m, "spPr"));
    let inherited = series.and_then(|m| child(m, "spPr"));
    let fill_owner = properties
        .filter(|p| super::super::inheritance::fill(*p).is_some())
        .or(inherited);
    let fill = if fill_owner.is_some_and(|p| child(p, "noFill").is_some()) {
        None
    } else {
        Some(
            fill_owner
                .and_then(|p| ctx.theme.brush(p, None))
                .unwrap_or_else(|| s.fill.clone()),
        )
    };
    let line = properties
        .and_then(|p| child(p, "ln"))
        .or_else(|| inherited.and_then(|p| child(p, "ln")))
        .map_or_else(
            || Some(line_style(s.fill.clone(), 1.)),
            |n| ctx.theme.stroke(n, None),
        );
    if matches!(symbol, "x" | "plus" | "star") {
        let r = size / 2.;
        let segments = if symbol == "plus" {
            vec![[[-r, 0.], [r, 0.]], [[0., -r], [0., r]]]
        } else {
            let mut v = vec![[[-r, -r], [r, r]], [[-r, r], [r, -r]]];
            if symbol == "star" {
                v.push([[0., -r], [0., r]])
            }
            v
        };
        if let Some(line) = line {
            for pair in segments {
                polyline(
                    out,
                    pair.map(|p| [at[0] + p[0], at[1] + p[1]]).to_vec(),
                    None,
                    Some(line.clone()),
                    false,
                );
            }
        }
        return Ok(());
    }
    let (shape, height) = match symbol {
        "circle" => ("ellipse", size),
        "diamond" => ("diamond", size),
        "triangle" => ("triangle", size),
        "dash" => ("rect", size / 5.),
        "dot" => ("rect", size / 2.),
        _ => ("rect", size),
    };
    out.extend(geometry::preset(
        shape,
        Rect {
            x: at[0] - size / 2.,
            y: at[1] - height / 2.,
            width: size,
            height,
        },
        fill,
        line,
    )?);
    Ok(())
}
