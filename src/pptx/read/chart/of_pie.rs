//! Pie-of-pie and bar-of-pie retain the original point indices. The aggregate
//! sector exists only in the primary drawing, never in the legend or data.
use super::{
    Brush, Context, Element, Node, Rect, Result, Series, TextStyle, chart_percent, child, children,
    data_label, default_grid_stroke, draw_pie, ensure, flag, label, line_style, numeric,
    point_fill, polyline, rectangle, shape_stroke, val, value,
};
use std::f64::consts::{FRAC_PI_2, TAU};

pub(super) fn draw(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    s: &Series<'_>,
    area: Rect,
    base: &TextStyle,
) -> Result<()> {
    let total: f64 = s.values.iter().flatten().map(|v| v.abs()).sum();
    if total == 0. {
        return Ok(());
    }
    ensure!(total.is_finite(), "pie aggregate exceeds numeric range");
    let mode = val(kind, "splitType", "auto");
    let default_count = s.values.len().div_ceil(3);
    let position = value(kind, "splitPos", default_count as f64);
    ensure!(
        matches!(mode, "auto" | "pos" | "val" | "percent" | "cust"),
        "unknown pie split type"
    );
    ensure!(
        position.is_finite() && (mode != "pos" || (position >= 0. && position.fract() == 0.)),
        "invalid pie split position"
    );
    let custom: std::collections::BTreeSet<usize> = child(kind, "custSplit")
        .into_iter()
        .flat_map(|n| children(n, "secondPiePt"))
        .filter_map(|n| n.attribute("val").and_then(|v| v.parse().ok()))
        .collect();
    let secondary: Vec<_> = s
        .values
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            let v = v.as_ref()?.abs();
            let selected = match mode {
                "auto" => i >= s.values.len().saturating_sub(default_count),
                "pos" => i >= s.values.len().saturating_sub(position as usize),
                "val" => v < position,
                "percent" => v / total * 100. < position,
                _ => custom.contains(&i),
            };
            (selected && v > 0.).then_some(i)
        })
        .collect();
    if secondary.is_empty() {
        return draw_pie(ctx, out, kind, s, area, base, [0, 1]);
    }
    let other: f64 = secondary.iter().map(|&i| s.values[i].unwrap().abs()).sum();
    let ratio = chart_percent(kind, "secondPieSize", 75.) / 100.;
    ensure!((0.05..=2.).contains(&ratio), "invalid secondary pie size");
    let gap = chart_percent(kind, "gapWidth", 150.).clamp(0., 500.) / 100.;
    let radius =
        (area.width / (2. + 2. * ratio + gap)).min(area.height / (2. * ratio.max(1.))) * 0.92;
    let width = radius * (2. + 2. * ratio + gap);
    let left = area.x + (area.width - width) / 2.;
    let centers = [
        [left + radius, area.y + area.height / 2.],
        [
            left + radius * (2. + gap + ratio),
            area.y + area.height / 2.,
        ],
    ];
    let sweep = TAU * other / total;
    let mut angle = sweep / 2.;
    for (i, value) in s.values.iter().enumerate() {
        if secondary.contains(&i) {
            continue;
        }
        let v = value.unwrap_or(0.).abs();
        if v == 0. {
            continue;
        }
        let span = TAU * v / total;
        sector(
            ctx,
            out,
            s,
            i,
            centers[0],
            radius,
            angle,
            span,
            flag(kind, "varyColors", true),
        );
        point_label(
            ctx,
            out,
            kind,
            s,
            i,
            centers[0],
            radius,
            angle + span / 2.,
            v,
            total,
            base,
        )?;
        angle += span;
    }
    sector(
        ctx,
        out,
        s,
        s.values.len(),
        centers[0],
        radius,
        -sweep / 2.,
        sweep,
        flag(kind, "varyColors", true),
    );
    if let Some(labels) = child(s.node, "dLbls").or_else(|| child(kind, "dLbls")) {
        let mut parts = Vec::new();
        if flag(labels, "showCatName", false) {
            parts.push("Other".to_owned());
        }
        if flag(labels, "showVal", false) {
            parts.push(numeric(other, false));
        }
        if flag(labels, "showPercent", false) {
            parts.push(format!("{:.0}%", other / total * 100.));
        }
        if !parts.is_empty() {
            label(
                out,
                &ctx.source,
                Rect {
                    x: centers[0][0] + radius * 0.6 - 28.,
                    y: centers[0][1] - base.size / 2.,
                    width: 56.,
                    height: base.size * 1.5,
                },
                &parts.join(" "),
                base,
                "ctr",
            );
        }
    }
    let bar = val(kind, "ofPieType", "pie") == "bar";
    let small = radius * ratio;
    if bar {
        let mut bottom = centers[1][1] + small;
        for &i in &secondary {
            let v = s.values[i].unwrap().abs();
            let height = 2. * small * v / other;
            let rect = Rect {
                x: centers[1][0] - small / 2.,
                y: bottom - height,
                width: small,
                height,
            };
            rectangle(
                out,
                rect,
                Some(point_fill(ctx, s, i, flag(kind, "varyColors", true))),
                Some(line_style(Brush::Solid { color: [255; 4] }, 1.)),
            );
            data_label(
                ctx,
                out,
                kind,
                s,
                i,
                [centers[1][0], bottom - height / 2.],
                v,
                total,
                base,
                None,
            )?;
            bottom -= height;
        }
    } else {
        let mut angle = -FRAC_PI_2;
        for &i in &secondary {
            let v = s.values[i].unwrap().abs();
            let span = TAU * v / other;
            sector(
                ctx,
                out,
                s,
                i,
                centers[1],
                small,
                angle,
                span,
                flag(kind, "varyColors", true),
            );
            point_label(
                ctx,
                out,
                kind,
                s,
                i,
                centers[1],
                small,
                angle + span / 2.,
                v,
                total,
                base,
            )?;
            angle += span;
        }
    }
    if let Some(lines) = child(kind, "serLines") {
        let stroke = child(lines, "spPr")
            .and_then(|p| child(p, "ln"))
            .map(|n| ctx.theme.stroke(n, None))
            .unwrap_or_else(|| Some(default_grid_stroke()));
        for sign in [-1., 1.] {
            polyline(
                out,
                vec![
                    [
                        centers[0][0] + radius * (sweep / 2.).cos(),
                        centers[0][1] + sign * radius * (sweep / 2.).sin(),
                    ],
                    [
                        centers[1][0] - if bar { small / 2. } else { 0. },
                        centers[1][1] + sign * small,
                    ],
                ],
                None,
                stroke.clone(),
                false,
            );
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn sector(
    ctx: &Context<'_>,
    out: &mut Vec<Element>,
    s: &Series<'_>,
    i: usize,
    center: [f64; 2],
    radius: f64,
    start: f64,
    sweep: f64,
    vary: bool,
) {
    let explosion = children(s.node, "dPt")
        .find(|n| value(*n, "idx", -1.) == i as f64)
        .map_or_else(
            || value(s.node, "explosion", 0.),
            |n| value(n, "explosion", value(s.node, "explosion", 0.)),
        )
        / 100.;
    let mid = start + sweep / 2.;
    let center = [
        center[0] + radius * explosion * mid.cos(),
        center[1] + radius * explosion * mid.sin(),
    ];
    let steps = (sweep.abs() / 0.025).ceil().max(1.) as usize;
    let mut points = vec![center];
    points.extend((0..=steps).map(|j| {
        let a = start + sweep * j as f64 / steps as f64;
        [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
    }));
    let point = children(s.node, "dPt").find(|n| value(*n, "idx", -1.) == i as f64);
    let stroke = point
        .and_then(|n| shape_stroke(ctx, n))
        .or_else(|| Some(line_style(Brush::Solid { color: [255; 4] }, 1.)));
    polyline(out, points, Some(point_fill(ctx, s, i, vary)), stroke, true);
}
#[allow(clippy::too_many_arguments)]
fn point_label(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    s: &Series<'_>,
    i: usize,
    center: [f64; 2],
    radius: f64,
    angle: f64,
    v: f64,
    total: f64,
    base: &TextStyle,
) -> Result<()> {
    let labels = child(s.node, "dLbls").or_else(|| child(kind, "dLbls"));
    let factor =
        if labels.is_some_and(|n| matches!(val(n, "dLblPos", "bestFit"), "outEnd" | "bestFit")) {
            1.12
        } else {
            0.65
        };
    data_label(
        ctx,
        out,
        kind,
        s,
        i,
        [
            center[0] + radius * factor * angle.cos(),
            center[1] + radius * factor * angle.sin(),
        ],
        v,
        total,
        base,
        None,
    )
}
