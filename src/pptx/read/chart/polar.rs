//! Pie, doughnut, and radar chart rendering.
use super::{
    Brush, Context, Element, Node, Rect, Result, Series, TextStyle, axis, chart_percent, child,
    children, data_label, default_grid_stroke, flag, label, line_style, marker, point_fill,
    polyline, shape_stroke, val, value,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_pie(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    s: &Series<'_>,
    area: Rect,
    base: &TextStyle,
    [ring, count]: [usize; 2],
) -> Result<()> {
    let total: f64 = s.values.iter().flatten().map(|v| v.abs()).sum();
    if total == 0. {
        return Ok(());
    }
    let radius = area.width.min(area.height) / 2. * 0.9;
    let center = [area.x + area.width / 2., area.y + area.height / 2.];
    let mut angle = (value(kind, "firstSliceAng", 0.) - 90.).to_radians();
    let hole = if kind.tag_name().name() == "doughnutChart" {
        chart_percent(kind, "holeSize", 50.).clamp(1., 90.) / 100.
    } else {
        0.
    };
    let inner = hole + (1. - hole) * ring as f64 / count as f64;
    let outer = hole + (1. - hole) * (ring + 1) as f64 / count as f64;
    for (i, v) in s.values.iter().enumerate() {
        let Some(v) = v else {
            continue;
        };
        let sweep = v.abs() / total * std::f64::consts::TAU;
        let mid = angle + sweep / 2.;
        let explode = children(s.node, "dPt")
            .find(|n| value(*n, "idx", -1.) == i as f64)
            .map(|n| value(n, "explosion", value(s.node, "explosion", 0.)))
            .unwrap_or_else(|| value(s.node, "explosion", 0.))
            / 100.;
        let center = [
            center[0] + mid.cos() * radius * explode,
            center[1] + mid.sin() * radius * explode,
        ];
        let steps = (sweep.abs() / 0.035).ceil().max(1.) as usize;
        let mut points = Vec::new();
        if inner == 0. {
            points.push(center);
        }
        for j in 0..=steps {
            let a = angle + sweep * j as f64 / steps as f64;
            points.push([
                center[0] + radius * outer * a.cos(),
                center[1] + radius * outer * a.sin(),
            ]);
        }
        if inner > 0. {
            for j in (0..=steps).rev() {
                let a = angle + sweep * j as f64 / steps as f64;
                points.push([
                    center[0] + radius * inner * a.cos(),
                    center[1] + radius * inner * a.sin(),
                ]);
            }
        }
        let point = children(s.node, "dPt").find(|n| value(*n, "idx", -1.) == i as f64);
        let stroke = point
            .and_then(|n| shape_stroke(ctx, n))
            .or_else(|| Some(line_style(Brush::Solid { color: [255; 4] }, 1.)));
        let vary = count == 1 && flag(kind, "varyColors", true);
        polyline(out, points, Some(point_fill(ctx, s, i, vary)), stroke, true);
        let labels = child(s.node, "dLbls").or_else(|| child(kind, "dLbls"));
        let factor = if labels
            .is_some_and(|n| matches!(val(n, "dLblPos", "bestFit"), "outEnd" | "bestFit"))
        {
            outer * 1.12
        } else if inner > 0. {
            (inner + outer) / 2.
        } else {
            outer * 0.65
        };
        data_label(
            ctx,
            out,
            kind,
            s,
            i,
            [
                center[0] + radius * factor * mid.cos(),
                center[1] + radius * factor * mid.sin(),
            ],
            *v,
            total,
            base,
            None,
        )?;
        angle += sweep;
    }
    Ok(())
}
pub(super) fn draw_radar(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    series: &[Series<'_>],
    area: Rect,
    scale: &axis::Scale,
    base: &TextStyle,
) -> Result<()> {
    let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    if n < 3 {
        return Ok(());
    }
    let center = [area.x + area.width / 2., area.y + area.height / 2.];
    let radius = area.width.min(area.height) * 0.4;
    let point = |i: usize, r: f64| {
        let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * i as f64 / n as f64;
        [center[0] + a.cos() * r, center[1] + a.sin() * r]
    };
    let grid = default_grid_stroke();
    for tick in &scale.ticks {
        polyline(
            out,
            (0..n)
                .map(|i| point(i, radius * scale.fraction(*tick).clamp(0., 1.)))
                .collect(),
            None,
            Some(grid.clone()),
            true,
        );
    }
    for i in 0..n {
        polyline(
            out,
            vec![center, point(i, radius)],
            None,
            Some(grid.clone()),
            false,
        );
        let at = point(i, radius + 14.);
        label(
            out,
            &ctx.source,
            Rect {
                x: at[0] - 32.,
                y: at[1] - base.size / 2.,
                width: 64.,
                height: 24.,
            },
            series[0]
                .categories
                .get(i)
                .map(String::as_str)
                .unwrap_or(""),
            base,
            "ctr",
        );
    }
    for s in series {
        let points: Vec<_> = s
            .values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                point(
                    i,
                    scale.fraction(v.unwrap_or(scale.low)).clamp(0., 1.) * radius,
                )
            })
            .collect();
        let filled = val(kind, "radarStyle", "standard") == "filled";
        polyline(
            out,
            points.clone(),
            filled.then(|| s.fill.clone()),
            s.stroke.clone(),
            true,
        );
        for (i, at) in points.into_iter().enumerate() {
            marker(ctx, out, s, i, at, false)?;
        }
    }
    Ok(())
}
