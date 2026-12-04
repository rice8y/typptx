use super::{
    BTreeMap, Brush, Context, Data, Element, Node, Rect, Result, TextStyle, attr, axis, boolean,
    child, children, data_label, default_grid_stroke, ensure, geometry, label, line_style, number,
    numeric, palette, polyline, rectangle, shape_stroke, string, text_style,
};

#[derive(Clone)]
struct Bar {
    index: usize,
    category: String,
    low: f64,
    high: f64,
    total: bool,
}
struct BoxPlot {
    index: usize,
    category: String,
    samples: Vec<f64>,
    q1: f64,
    median: f64,
    q3: f64,
    low: f64,
    high: f64,
    mean: f64,
}

fn histogram(s: &Data<'_>, pareto: bool) -> Result<Vec<Bar>> {
    let layout = s.layout();
    let mut bars = Vec::new();
    if layout.and_then(|n| child(n, "aggregation")).is_some() {
        let mut indices = BTreeMap::new();
        for (i, v) in s.values.iter().enumerate() {
            if let Some(v) = v {
                let category = s.category(i);
                if let Some(&pos) = indices.get(&category) {
                    let b: &mut Bar = &mut bars[pos];
                    b.high += v;
                } else {
                    indices.insert(category.clone(), bars.len());
                    bars.push(Bar {
                        index: i,
                        category,
                        low: 0.,
                        high: *v,
                        total: false,
                    });
                }
            }
        }
    } else {
        let values: Vec<_> = s.values.iter().flatten().copied().collect();
        ensure!(!values.is_empty(), "histogram has no numeric observations");
        let min = values.iter().copied().fold(f64::INFINITY, f64::min);
        let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let bin = layout.and_then(|n| child(n, "binning"));
        let under = attr(bin, "underflow");
        let over = attr(bin, "overflow");
        ensure!(
            under.zip(over).is_none_or(|(a, b)| a < b),
            "histogram underflow must be below overflow"
        );
        let start = under.unwrap_or(min);
        let end = over.unwrap_or(max).max(start);
        let count = bin
            .and_then(|n| child(n, "binCount"))
            .and_then(|n| n.text())
            .map(str::parse::<usize>)
            .transpose()?;
        let size = bin
            .and_then(|n| child(n, "binSize"))
            .and_then(|n| n.text())
            .map(str::parse::<f64>)
            .transpose()?;
        ensure!(
            count.is_none_or(|n| n > 0 && n <= 10000),
            "invalid histogram bin count"
        );
        // Office's requested bin count includes the underflow/overflow bins.
        // https://support.microsoft.com/en-us/excel/create-a-histogram
        let extras = usize::from(under.is_some()) + usize::from(over.is_some());
        ensure!(
            count.is_none_or(|n| n > extras),
            "histogram bin count leaves no interval bins"
        );
        let count = count.map(|n| n - extras);
        let width = if let Some(w) = size {
            w
        } else if let Some(n) = count {
            (end - start) / n as f64
        } else {
            let scale = values.iter().map(|v| v.abs()).fold(0., f64::max).max(1.);
            let mean = values.iter().map(|v| v / scale).sum::<f64>() / values.len() as f64;
            let sd = (values
                .iter()
                .map(|v| (v / scale - mean).powi(2))
                .sum::<f64>()
                / values.len().saturating_sub(1).max(1) as f64)
                .sqrt()
                * scale;
            3.5 * sd / (values.len() as f64).cbrt()
        };
        let width = if end == start && size.is_none() {
            1.
        } else {
            width
        };
        ensure!(
            width > 0. && width.is_finite(),
            "invalid histogram bin width"
        );
        let bins = count.unwrap_or_else(|| ((end - start) / width).ceil().max(1.) as usize);
        ensure!(bins <= 10000, "excessive histogram bins");
        let right = bin
            .and_then(|n| n.attribute("intervalClosed"))
            .unwrap_or("r")
            == "r";
        let mut frequencies =
            vec![0.; bins + usize::from(under.is_some()) + usize::from(over.is_some())];
        for v in values {
            let index = if under.is_some_and(|u| if right { v <= u } else { v < u }) {
                0
            } else if over.is_some_and(|o| if right { v > o } else { v >= o }) {
                frequencies.len() - 1
            } else {
                let t = (v - start) / width;
                let i = if right { t.ceil() - 1. } else { t.floor() };
                i.max(0.).min((bins - 1) as f64) as usize + usize::from(under.is_some())
            };
            frequencies[index] += 1.;
        }
        if let Some(u) = under {
            bars.push(Bar {
                index: 0,
                category: format!("{} {}", if right { "≤" } else { "<" }, numeric(u, false)),
                low: 0.,
                high: frequencies[0],
                total: false,
            });
        }
        for i in 0..bins {
            let a = start + i as f64 * width;
            let b = a + width;
            bars.push(Bar {
                index: bars.len(),
                category: format!(
                    "{}{}, {}{}",
                    if !right || (i == 0 && under.is_none()) {
                        "["
                    } else {
                        "("
                    },
                    numeric(a, false),
                    numeric(b, false),
                    if right { "]" } else { ")" }
                ),
                low: 0.,
                high: frequencies[i + usize::from(under.is_some())],
                total: false,
            });
        }
        if let Some(o) = over {
            bars.push(Bar {
                index: bars.len(),
                category: format!("{} {}", if right { ">" } else { "≥" }, numeric(o, false)),
                low: 0.,
                high: *frequencies.last().unwrap(),
                total: false,
            });
        }
    }
    ensure!(
        bars.iter().all(|b| b.high.is_finite()),
        "histogram aggregate overflow"
    );
    if pareto {
        ensure!(
            bars.iter().all(|b| b.high >= 0.),
            "Pareto requires nonnegative frequencies"
        );
        bars.sort_by(|a, b| b.high.total_cmp(&a.high));
    }
    Ok(bars)
}
fn waterfall(s: &Data<'_>) -> Result<Vec<Bar>> {
    let totals: Vec<usize> = s
        .layout()
        .and_then(|n| child(n, "subtotals"))
        .map(|n| {
            children(n, "idx")
                .map(|n| number(n, "val", -1.) as usize)
                .collect()
        })
        .unwrap_or_default();
    let mut running = 0.;
    let mut bars = Vec::new();
    for (i, v) in s.values.iter().enumerate() {
        if let Some(v) = v {
            let total = totals.contains(&i);
            let low = if total { 0. } else { running };
            let high = if total { *v } else { running + v };
            ensure!(high.is_finite(), "waterfall cumulative value overflow");
            running = high;
            bars.push(Bar {
                index: i,
                category: s.category(i),
                low,
                high,
                total,
            });
        }
    }
    Ok(bars)
}
fn median(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.
    } else if v.len().is_multiple_of(2) {
        v[v.len() / 2 - 1] / 2. + v[v.len() / 2] / 2.
    } else {
        v[v.len() / 2]
    }
}
fn boxes(s: &Data<'_>) -> Vec<BoxPlot> {
    let inclusive = s
        .layout()
        .and_then(|n| child(n, "statistics"))
        .and_then(|n| n.attribute("quartileMethod"))
        .unwrap_or("exclusive")
        == "inclusive";
    let mut groups: Vec<(usize, String, Vec<f64>)> = Vec::new();
    let mut indices = BTreeMap::new();
    for (i, v) in s.values.iter().enumerate() {
        if let Some(v) = v {
            let cat = s.category(i);
            if let Some(&pos) = indices.get(&cat) {
                let g: &mut (usize, String, Vec<f64>) = &mut groups[pos];
                g.2.push(*v);
            } else {
                indices.insert(cat.clone(), groups.len());
                groups.push((i, cat, vec![*v]));
            }
        }
    }
    groups
        .into_iter()
        .map(|(index, category, mut samples)| {
            samples.sort_by(f64::total_cmp);
            let n = samples.len();
            let mid = median(&samples);
            let half = n / 2;
            let q1 = if n == 1 {
                mid
            } else {
                median(&samples[..half + usize::from(inclusive && n % 2 == 1)])
            };
            let q3 = if n == 1 {
                mid
            } else {
                median(&samples[n - half - usize::from(inclusive && n % 2 == 1)..])
            };
            let low = *samples
                .iter()
                .find(|v| **v >= q1 - 1.5 * (q3 - q1))
                .unwrap();
            let high = *samples
                .iter()
                .rev()
                .find(|v| **v <= q3 + 1.5 * (q3 - q1))
                .unwrap();
            let mean = samples.iter().map(|v| v / n as f64).sum();
            BoxPlot {
                index,
                category,
                samples,
                q1,
                median: mid,
                q3,
                low,
                high,
                mean,
            }
        })
        .collect()
}

pub(super) fn draw(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    plot: Node<'_, '_>,
    region: Node<'_, '_>,
    series: &[Data<'_>],
    area: Rect,
    base: &TextStyle,
) -> Result<()> {
    let kind = series[0].node.attribute("layoutId").unwrap();
    let pareto = children(region, "series")
        .find(|n| n.attribute("layoutId") == Some("paretoLine") && !boolean(*n, "hidden", false));
    if pareto.is_some() {
        ensure!(
            series.len() == 1 && kind == "clusteredColumn",
            "Pareto requires one histogram owner"
        );
        ensure!(
            attr(pareto, "ownerIdx").is_none_or(|i| i == series[0].index as f64),
            "Pareto owner series is missing"
        );
    }
    if kind == "waterfall" {
        ensure!(series.len() == 1, "waterfall requires one series");
    }
    let mut groups = Vec::new();
    let mut box_groups = Vec::new();
    for s in series {
        if kind == "boxWhisker" {
            box_groups.push(boxes(s));
            groups.push(Vec::new());
        } else {
            groups.push(if kind == "waterfall" {
                waterfall(s)?
            } else {
                histogram(s, pareto.is_some())?
            });
            box_groups.push(Vec::new());
        }
    }
    let mut categories = Vec::new();
    let mut category_indices = BTreeMap::new();
    for (i, g) in groups.iter().enumerate() {
        for c in g
            .iter()
            .map(|b| &b.category)
            .chain(box_groups[i].iter().map(|b| &b.category))
        {
            if !category_indices.contains_key(c) {
                category_indices.insert(c.clone(), categories.len());
                categories.push(c.clone());
            }
        }
    }
    if kind == "waterfall" {
        categories = (0..series[0].values.len())
            .map(|i| series[0].category(i))
            .collect();
    }
    ensure!(!categories.is_empty(), "ChartEx has no plotted values");
    let mut low = 0_f64;
    let mut high = 0_f64;
    for g in &groups {
        for b in g {
            low = low.min(b.low).min(b.high);
            high = high.max(b.low).max(b.high);
        }
    }
    for g in &box_groups {
        for b in g {
            for v in &b.samples {
                low = low.min(*v);
                high = high.max(*v);
            }
        }
    }
    let ids: Vec<_> = children(series[0].node, "axisId")
        .filter_map(|n| n.text())
        .collect();
    let axes: Vec<_> = children(plot, "axis")
        .filter(|n| ids.contains(&n.attribute("id").unwrap_or("")))
        .collect();
    let val_axis = axes
        .iter()
        .copied()
        .find(|n| child(*n, "valScaling").is_some());
    let cat_axis = axes
        .iter()
        .copied()
        .find(|n| child(*n, "catScaling").is_some());
    for s in series.iter().skip(1) {
        let own: Vec<_> = children(s.node, "axisId")
            .filter_map(|n| n.text())
            .collect();
        ensure!(own == ids, "ChartEx series use incompatible axes");
    }
    let scale = axis::Scale::extended(val_axis, low, high)?;
    let y = |v: f64| area.bottom() - scale.fraction(v).clamp(0., 1.) * area.height;
    let step = area.width / categories.len() as f64;
    let gap = attr(cat_axis.and_then(|n| child(n, "catScaling")), "gapWidth")
        .unwrap_or(if kind == "clusteredColumn" { 0. } else { 0.5 });
    ensure!(gap >= 0., "invalid ChartEx gap width");
    let width = step / (1. + gap) / series.len() as f64;
    if let Some(a) = val_axis.filter(|n| !boolean(*n, "hidden", false)) {
        let st = text_style(ctx, a, base)?;
        for v in &scale.ticks {
            if let Some(grid) = child(a, "majorGridlines") {
                polyline(
                    out,
                    vec![[area.x, y(*v)], [area.right(), y(*v)]],
                    None,
                    Some(shape_stroke(ctx, grid).unwrap_or_else(default_grid_stroke)),
                    false,
                );
            }
            if child(a, "tickLabels").is_some() {
                label(
                    out,
                    &ctx.source,
                    Rect {
                        x: area.x - 40.,
                        y: y(*v) - st.size / 2.,
                        width: 35.,
                        height: st.size + 3.,
                    },
                    &numeric(*v, false),
                    &st,
                    "r",
                );
            }
        }
        if let Some(t) = child(a, "title") {
            label(
                out,
                &ctx.source,
                Rect {
                    x: area.x,
                    y: area.y - 20.,
                    width: area.width,
                    height: 20.,
                },
                &string(t),
                &st,
                "l",
            );
        }
    }
    if let Some(a) = cat_axis.filter(|n| !boolean(*n, "hidden", false))
        && child(a, "tickLabels").is_some()
    {
        let st = text_style(ctx, a, base)?;
        for (i, c) in categories.iter().enumerate() {
            label(
                out,
                &ctx.source,
                Rect {
                    x: area.x + i as f64 * step,
                    y: area.bottom() + 4.,
                    width: step,
                    height: 28.,
                },
                c,
                &st,
                "ctr",
            );
        }
    }
    let x = |cat: &str, j: usize| {
        area.x
            + (*category_indices.get(cat).unwrap() as f64 + 0.5) * step
            + (j as f64 - series.len() as f64 / 2.) * width
    };
    for (j, s) in series.iter().enumerate() {
        for (k, b) in groups[j].iter().enumerate() {
            let at = if kind == "waterfall" {
                area.x + (b.index as f64 + 0.5) * step - width / 2.
            } else {
                x(&b.category, j)
            };
            let paint = if kind == "waterfall" {
                palette(
                    ctx,
                    if b.total {
                        2
                    } else if b.high < b.low {
                        1
                    } else {
                        0
                    },
                )
            } else {
                s.fill.clone()
            };
            let rect = Rect {
                x: at,
                y: y(b.low).min(y(b.high)),
                width,
                height: (y(b.high) - y(b.low)).abs(),
            };
            rectangle(
                out,
                rect,
                Some(s.paint(ctx, b.index, paint)),
                shape_stroke(ctx, s.node),
            );
            data_label(
                ctx,
                out,
                s,
                b.index,
                b.high - b.low,
                Rect {
                    x: at - 10.,
                    y: rect.y - base.size - 4.,
                    width: width + 20.,
                    height: base.size + 3.,
                },
                base,
                false,
            )?;
            if kind == "waterfall"
                && s.visible("connectorLines", true)
                && let Some(next) = groups[j].get(k + 1)
            {
                polyline(
                    out,
                    vec![
                        [at + width, y(b.high)],
                        [
                            area.x + (next.index as f64 + 0.5) * step - width / 2.,
                            y(b.high),
                        ],
                    ],
                    None,
                    Some(default_grid_stroke()),
                    false,
                );
            }
        }
        let mut means = Vec::new();
        for b in &box_groups[j] {
            let at = if kind == "waterfall" {
                area.x + (b.index as f64 + 0.5) * step - width / 2.
            } else {
                x(&b.category, j)
            };
            let center = at + width / 2.;
            let stroke = shape_stroke(ctx, s.node).unwrap_or_else(|| {
                line_style(
                    Brush::Solid {
                        color: [70, 70, 70, 255],
                    },
                    1.,
                )
            });
            polyline(
                out,
                vec![[center, y(b.low)], [center, y(b.high)]],
                None,
                Some(stroke.clone()),
                false,
            );
            rectangle(
                out,
                Rect {
                    x: at,
                    y: y(b.q3),
                    width,
                    height: (y(b.q1) - y(b.q3)).abs(),
                },
                Some(s.paint(ctx, b.index, s.fill.clone())),
                Some(stroke.clone()),
            );
            for (v, w) in [(b.low, width / 2.), (b.high, width / 2.), (b.median, width)] {
                polyline(
                    out,
                    vec![[center - w / 2., y(v)], [center + w / 2., y(v)]],
                    None,
                    Some(stroke.clone()),
                    false,
                );
            }
            for v in &b.samples {
                let outside = *v < b.low || *v > b.high;
                if s.visible(if outside { "outliers" } else { "nonoutliers" }, outside) {
                    let r = Rect {
                        x: center - 2.,
                        y: y(*v) - 2.,
                        width: 4.,
                        height: 4.,
                    };
                    out.extend(geometry::preset(
                        "ellipse",
                        r,
                        Some(stroke.paint.clone()),
                        None,
                    )?);
                }
            }
            if s.visible("meanMarker", true) {
                for sign in [-1., 1.] {
                    polyline(
                        out,
                        vec![
                            [center - 3., y(b.mean) - 3. * sign],
                            [center + 3., y(b.mean) + 3. * sign],
                        ],
                        None,
                        Some(stroke.clone()),
                        false,
                    );
                }
            }
            means.push([center, y(b.mean)]);
        }
        if s.visible("meanLine", false) {
            polyline(
                out,
                means,
                None,
                Some(line_style(s.fill.clone(), 1.)),
                false,
            );
        }
    }
    if let Some(p) = pareto {
        let bars = &groups[0];
        let total = bars.iter().map(|b| b.high).sum::<f64>();
        ensure!(
            total > 0. && total.is_finite(),
            "Pareto requires a positive finite total"
        );
        let mut sum = 0.;
        let points = bars
            .iter()
            .map(|b| {
                sum += b.high;
                [
                    x(&b.category, 0) + width / 2.,
                    area.bottom() - area.height * sum / total,
                ]
            })
            .collect();
        polyline(
            out,
            points,
            None,
            Some(shape_stroke(ctx, p).unwrap_or_else(|| line_style(palette(ctx, 1), 2.))),
            false,
        );
        for i in 0..=5 {
            let f = i as f64 / 5.;
            label(
                out,
                &ctx.source,
                Rect {
                    x: area.right() + 3.,
                    y: area.bottom() - f * area.height - base.size / 2.,
                    width: 38.,
                    height: base.size + 3.,
                },
                &numeric(f, true),
                base,
                "l",
            );
        }
    }
    Ok(())
}
