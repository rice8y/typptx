//! Cached chart data becomes editable vector marks and text. Workbooks are not
//! executed; uncached values and chart types we cannot interpret stay diagnosed.
use super::{Context, geometry, package::*, text};
use crate::ir::*;
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;
use std::collections::BTreeMap;

struct Series<'a> {
    node: Node<'a, 'a>,
    name: String,
    categories: Vec<String>,
    values: Vec<Option<f64>>,
    fill: Brush,
    stroke: Option<Stroke>,
}

pub(super) fn read(
    ctx: &mut Context<'_>,
    reference: Node<'_, '_>,
    bounds: Rect,
) -> Result<Vec<Element>> {
    let id = rel_id(reference, "id").context("chart has no relationship ID")?;
    let rel = ctx.rels.get(id).context("chart relationship is missing")?;
    ensure!(
        !rel.external && rel.kind.ends_with("/chart"),
        "invalid chart relationship"
    );
    let xml = ctx.package.xml(&rel.target)?;
    let doc = parse(&xml)?;
    let root = doc.root_element();
    for fill in root
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "gradFill")
    {
        ctx.check_gradient(fill);
    }
    let chart = child(root, "chart").context("chart part has no chart")?;
    let plot = child(chart, "plotArea").context("chart has no plot area")?;
    let plots: Vec<_> = plot
        .children()
        .filter(|n| n.is_element() && n.tag_name().name().ends_with("Chart"))
        .collect();
    ensure!(!plots.is_empty(), "chart has no plots");
    for p in &plots {
        ensure!(
            matches!(
                p.tag_name().name(),
                "barChart" | "lineChart" | "pieChart" | "doughnutChart" | "radarChart"
            ),
            "unsupported chart type: {}",
            p.tag_name().name()
        );
    }
    for n in plot.descendants().filter(|n| n.is_element()) {
        if matches!(
            n.tag_name().name(),
            "logBase" | "trendline" | "errBars" | "multiLvlStrRef"
        ) {
            ctx.issue(
                "unsupported_pptx_chart",
                format!("Chart feature {} is not imported.", n.tag_name().name()),
            );
        }
    }
    let mut groups = Vec::new();
    let mut series_index = 0;
    for p in &plots {
        let mut series = Vec::new();
        for n in children(*p, "ser") {
            let data = child(n, "val").context("chart series has no values")?;
            let cached = cache(data)?;
            ensure!(
                !cached.is_empty(),
                "chart series has no cached numeric values"
            );
            let values = cached
                .iter()
                .map(|v| v.as_deref().map(str::parse::<f64>).transpose())
                .collect::<std::result::Result<Vec<_>, _>>()?;
            ensure!(
                values.iter().flatten().all(|v| v.is_finite()),
                "non-finite chart values"
            );
            let mut categories = child(n, "cat")
                .map(cache)
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.unwrap_or_default())
                .collect::<Vec<_>>();
            if let Some(format) = child(n, "cat")
                .and_then(|n| descendant(n, "formatCode"))
                .and_then(|n| n.text())
            {
                for category in &mut categories {
                    if let Ok(serial) = category.parse::<f64>() {
                        *category = format_category(serial, format, flag(root, "date1904", false));
                    }
                }
            }
            categories.resize_with(values.len(), String::new);
            let name = child(n, "tx")
                .map(cache)
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .next()
                .unwrap_or_else(|| format!("Series {}", series_index + 1));
            let fill = fill(ctx, n)
                .or_else(|| {
                    child(n, "spPr")
                        .and_then(|p| child(p, "ln"))
                        .and_then(|p| ctx.theme.stroke(p, None))
                        .map(|s| s.paint)
                })
                .unwrap_or_else(|| palette(ctx, series_index));
            let stroke = child(n, "spPr")
                .and_then(|n| child(n, "ln"))
                .map(|n| ctx.theme.stroke(n, None))
                .unwrap_or_else(|| Some(line_style(fill.clone(), 2.25)));
            series.push(Series {
                node: n,
                name,
                categories,
                values,
                fill,
                stroke,
            });
            series_index += 1;
        }
        groups.push((*p, series));
    }
    let mut out = Vec::new();
    if let Some(p) = child(root, "spPr") {
        rectangle(
            &mut out,
            bounds,
            ctx.theme.brush(p, None),
            child(p, "ln").and_then(|n| ctx.theme.stroke(n, None)),
        );
    }
    if series_index == 0 {
        return Ok(out);
    }
    let mut base = text::base_style(ctx);
    base.size = 10.;
    base.color = [89, 89, 89, 255];
    base = text_style(ctx, root, &base)?;
    let first_series = groups.iter().flat_map(|(_, s)| s).next().unwrap();
    let pie = matches!(plots[0].tag_name().name(), "pieChart" | "doughnutChart");
    let title = child(chart, "title");
    let title_text = title
        .map(|n| {
            if let Some(tx) = child(n, "tx") {
                let rich: String = tx
                    .descendants()
                    .filter(|n| n.is_element() && n.tag_name().name() == "t")
                    .filter_map(|n| n.text())
                    .collect();
                if !rich.is_empty() {
                    return rich;
                }
                if let Ok(v) = cache(tx) {
                    return v.into_iter().flatten().collect::<Vec<_>>().join(" ");
                }
            }
            if series_index == 1 {
                first_series.name.clone()
            } else {
                "Chart Title".into()
            }
        })
        .unwrap_or_default();
    let legend = child(chart, "legend");
    let legend_pos = legend.map(|n| val(n, "legendPos", "r")).unwrap_or("");
    let mut area = Rect {
        x: bounds.x + if pie { 10. } else { 35. },
        y: bounds.y + if title_text.is_empty() { 12. } else { 35. },
        width: bounds.width - if pie { 20. } else { 50. },
        height: bounds.height - if title_text.is_empty() { 35. } else { 58. },
    };
    let legend_size = if matches!(legend_pos, "l" | "r" | "tr") {
        bounds.width * 0.22
    } else {
        22.
    };
    if legend.is_some_and(|n| !flag(n, "overlay", false)) {
        match legend_pos {
            "l" => {
                area.x += legend_size;
                area.width -= legend_size;
            }
            "r" | "tr" => area.width -= legend_size,
            "t" => {
                area.y += legend_size;
                area.height -= legend_size;
            }
            _ => area.height -= legend_size,
        }
    }
    if let Some(manual) = child(plot, "layout").and_then(|n| child(n, "manualLayout")) {
        area = Rect {
            x: bounds.x + value(manual, "x", (area.x - bounds.x) / bounds.width) * bounds.width,
            y: bounds.y + value(manual, "y", (area.y - bounds.y) / bounds.height) * bounds.height,
            width: value(manual, "w", area.width / bounds.width) * bounds.width,
            height: value(manual, "h", area.height / bounds.height) * bounds.height,
        };
    }
    ensure!(
        area.width > 0. && area.height > 0.,
        "chart frame too small for its labels"
    );
    if let Some(title) = title {
        let mut style = text_style(ctx, title, &base)?;
        if child(title, "txPr").is_none() {
            style.size = base.size * 1.4;
        }
        label(
            &mut out,
            &ctx.source,
            Rect {
                x: bounds.x + 4.,
                y: bounds.y + 4.,
                width: bounds.width - 8.,
                height: 26.,
            },
            &title_text,
            &style,
            "ctr",
        );
    }
    if let Some(p) = child(plot, "spPr") {
        rectangle(
            &mut out,
            area,
            ctx.theme.brush(p, None),
            child(p, "ln").and_then(|n| ctx.theme.stroke(n, None)),
        );
    }
    let mut axes = BTreeMap::new();
    for axis in plot
        .children()
        .filter(|n| n.is_element() && n.tag_name().name().ends_with("Ax"))
    {
        axes.insert(val(axis, "axId", ""), axis);
    }
    let mut drawn_axes = std::collections::BTreeSet::new();
    for (kind, series) in &groups {
        if series.is_empty() {
            continue;
        }
        if matches!(kind.tag_name().name(), "pieChart" | "doughnutChart") {
            draw_pie(ctx, &mut out, *kind, &series[0], area, &base)?;
            continue;
        }
        let own_axes: Vec<_> = children(*kind, "axId")
            .filter_map(|n| axes.get(n.attribute("val").unwrap_or("")))
            .copied()
            .collect();
        let value_axis = own_axes
            .iter()
            .find(|n| n.tag_name().name() == "valAx")
            .copied();
        let cat_axis = own_axes
            .iter()
            .find(|n| n.tag_name().name() != "valAx")
            .copied();
        let grouping = val(*kind, "grouping", "standard");
        let stacked = matches!(grouping, "stacked" | "percentStacked");
        let percent = grouping == "percentStacked";
        // Plot groups that reference the same value axis must share one range.
        // Secondary axes remain independent; stacked totals are computed within
        // each plot group before their ranges are combined.
        let shares_axis = |plot: Node<'_, '_>, axis: Node<'_, '_>| {
            children(plot, "axId").any(|id| {
                id.attribute("val") == child(axis, "axId").and_then(|n| n.attribute("val"))
            })
        };
        let n = groups
            .iter()
            .filter(|(plot, _)| {
                *plot == *kind || cat_axis.is_some_and(|axis| shares_axis(*plot, axis))
            })
            .flat_map(|(_, series)| series)
            .map(|s| s.values.len())
            .max()
            .unwrap_or(0);
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for (plot, data) in &groups {
            if *plot == *kind || value_axis.is_some_and(|axis| shares_axis(*plot, axis)) {
                let (a, b) = data_range(*plot, data);
                low = low.min(a);
                high = high.max(b);
            }
        }
        if high == low {
            high = low + 1.;
        }
        let scaling = value_axis.and_then(|n| child(n, "scaling"));
        let minimum = scaling
            .and_then(|n| child(n, "min"))
            .map(|n| number(n, "val", low));
        let maximum = scaling
            .and_then(|n| child(n, "max"))
            .map(|n| number(n, "val", high));
        low = minimum.unwrap_or(low);
        high = maximum.unwrap_or(high);
        let step = value_axis
            .map(|n| {
                value(
                    n,
                    "majorUnit",
                    nice_step((high - low).max(f64::EPSILON) / 5.),
                )
            })
            .unwrap_or_else(|| nice_step((high - low).max(f64::EPSILON) / 5.));
        ensure!(step > 0. && step.is_finite(), "invalid chart axis step");
        low = minimum.unwrap_or((low / step).floor() * step);
        high = maximum.unwrap_or((high / step).ceil() * step);
        if high == low {
            high = low + step;
        }
        ensure!(
            high > low && (high - low) / step <= 1000.,
            "invalid or excessive chart axis range"
        );
        let reversed = scaling.is_some_and(|n| val(n, "orientation", "minMax") == "maxMin");
        let cat_reversed = cat_axis
            .and_then(|n| child(n, "scaling"))
            .is_some_and(|n| val(n, "orientation", "minMax") == "maxMin");
        let horizontal =
            kind.tag_name().name() == "barChart" && val(*kind, "barDir", "col") == "bar";
        let radar = kind.tag_name().name() == "radarChart";
        let categories = &series[0].categories;
        let coord = |v: f64| {
            let f = ((v - low) / (high - low)).clamp(0., 1.);
            let f = if reversed { 1. - f } else { f };
            if horizontal {
                area.x + f * area.width
            } else {
                area.bottom() - f * area.height
            }
        };
        if radar {
            draw_radar(ctx, &mut out, *kind, series, area, high.max(1.), &base)?;
            continue;
        }
        if let Some(axis) = value_axis
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            let style = text_style(ctx, axis, &base)?;
            let grid = child(axis, "majorGridlines");
            let grid_stroke = grid
                .and_then(|n| child(n, "spPr"))
                .and_then(|n| child(n, "ln"))
                .and_then(|n| ctx.theme.stroke(n, None))
                .unwrap_or_else(|| {
                    line_style(
                        Brush::Solid {
                            color: [217, 217, 217, 255],
                        },
                        0.75,
                    )
                });
            let mut v = low;
            while v <= high + step * 1e-6 {
                let c = coord(v);
                if grid.is_some() {
                    polyline(
                        &mut out,
                        if horizontal {
                            vec![[c, area.y], [c, area.bottom()]]
                        } else {
                            vec![[area.x, c], [area.right(), c]]
                        },
                        None,
                        Some(grid_stroke.clone()),
                        false,
                    );
                }
                if val(axis, "tickLblPos", "nextTo") != "none" {
                    let b = if horizontal {
                        Rect {
                            x: c - 20.,
                            y: area.bottom() + 4.,
                            width: 40.,
                            height: 18.,
                        }
                    } else if val(axis, "axPos", "l") == "r" {
                        Rect {
                            x: area.right() + 3.,
                            y: c - style.size / 2.,
                            width: 30.,
                            height: 18.,
                        }
                    } else {
                        Rect {
                            x: area.x - 33.,
                            y: c - style.size / 2.,
                            width: 29.,
                            height: 18.,
                        }
                    };
                    label(
                        &mut out,
                        &ctx.source,
                        b,
                        &numeric(v, percent),
                        &style,
                        if horizontal {
                            "ctr"
                        } else if val(axis, "axPos", "l") == "r" {
                            "l"
                        } else {
                            "r"
                        },
                    );
                }
                v += step;
            }
        }
        let cat_position = |i: usize| {
            let i = if cat_reversed { n - 1 - i } else { i };
            if horizontal {
                area.y + (i as f64 + 0.5) / n as f64 * area.height
            } else {
                area.x + (i as f64 + 0.5) / n as f64 * area.width
            }
        };
        if let Some(axis) = cat_axis
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            let style = text_style(ctx, axis, &base)?;
            if val(axis, "tickLblPos", "nextTo") != "none" {
                for i in 0..n {
                    let c = cat_position(i);
                    let text = categories.get(i).map(String::as_str).unwrap_or("");
                    let b = if horizontal {
                        Rect {
                            x: bounds.x,
                            y: c - style.size / 2.,
                            width: area.x - bounds.x - 4.,
                            height: 22.,
                        }
                    } else {
                        Rect {
                            x: c - area.width / n as f64 / 2.,
                            y: area.bottom() + 4.,
                            width: area.width / n as f64,
                            height: 24.,
                        }
                    };
                    label(
                        &mut out,
                        &ctx.source,
                        b,
                        text,
                        &style,
                        if horizontal { "r" } else { "ctr" },
                    );
                }
            }
            if let Some(line) = child(axis, "spPr")
                .and_then(|n| child(n, "ln"))
                .and_then(|n| ctx.theme.stroke(n, None))
            {
                let zero = coord(0.);
                polyline(
                    &mut out,
                    if horizontal {
                        vec![[zero, area.y], [zero, area.bottom()]]
                    } else {
                        vec![[area.x, zero], [area.right(), zero]]
                    },
                    None,
                    Some(line),
                    false,
                );
            }
        }
        let gap = value(*kind, "gapWidth", 150.) / 100.;
        let mut positives = vec![0.; n];
        let mut negatives = vec![0.; n];
        for (si, s) in series.iter().enumerate() {
            let mut points = Vec::new();
            for (i, v) in s.values.iter().enumerate() {
                let Some(mut v) = *v else {
                    if points.len() > 1 {
                        polyline(
                            &mut out,
                            std::mem::take(&mut points),
                            None,
                            s.stroke.clone(),
                            false,
                        );
                    } else {
                        points.clear();
                    }
                    continue;
                };
                if percent {
                    let total: f64 = series
                        .iter()
                        .filter_map(|s| s.values.get(i).copied().flatten())
                        .map(f64::abs)
                        .sum();
                    v = if total == 0. { 0. } else { v / total };
                }
                let base_value = if stacked {
                    let sum = if v >= 0. {
                        &mut positives[i]
                    } else {
                        &mut negatives[i]
                    };
                    let old = *sum;
                    *sum += v;
                    old
                } else {
                    0.
                };
                let top = base_value + v;
                let cp = cat_position(i);
                let at = if horizontal {
                    [coord(top), cp]
                } else {
                    [cp, coord(top)]
                };
                if kind.tag_name().name() == "barChart" {
                    let band = if horizontal {
                        area.height / n as f64
                    } else {
                        area.width / n as f64
                    };
                    let count = if stacked { 1 } else { series.len() };
                    let width = band / (count as f64 + gap.max(0.));
                    let offset = if stacked {
                        0.
                    } else {
                        (si as f64 - (series.len() - 1) as f64 / 2.) * width
                    };
                    let c = cp + offset;
                    let a = coord(base_value);
                    let b = coord(top);
                    let rect = if horizontal {
                        Rect {
                            x: a.min(b),
                            y: c - width / 2.,
                            width: (b - a).abs(),
                            height: width,
                        }
                    } else {
                        Rect {
                            x: c - width / 2.,
                            y: a.min(b),
                            width,
                            height: (b - a).abs(),
                        }
                    };
                    rectangle(
                        &mut out,
                        rect,
                        Some(point_fill(ctx, s, i, flag(*kind, "varyColors", false))),
                        child(s.node, "spPr")
                            .and_then(|p| child(p, "ln"))
                            .and_then(|p| ctx.theme.stroke(p, None)),
                    );
                } else {
                    points.push(at);
                    marker(ctx, &mut out, s, i, at)?;
                }
                data_label(ctx, &mut out, *kind, s, i, at, v, 1., &base)?;
            }
            if kind.tag_name().name() == "lineChart" && points.len() > 1 {
                polyline(&mut out, points, None, s.stroke.clone(), false);
            }
        }
    }
    if let Some(legend) = legend {
        let style = text_style(ctx, legend, &base)?;
        let entries: Vec<_> = if pie {
            (0..first_series.values.len())
                .map(|i| {
                    (
                        first_series.categories.get(i).cloned().unwrap_or_default(),
                        point_fill(ctx, first_series, i, true),
                    )
                })
                .collect()
        } else {
            groups
                .iter()
                .flat_map(|(_, s)| s)
                .map(|s| (s.name.clone(), s.fill.clone()))
                .collect()
        };
        let vertical = matches!(legend_pos, "r" | "l" | "tr");
        let widths: Vec<_> = entries
            .iter()
            .map(|(name, _)| (name.chars().count() as f64 * style.size * 0.5 + 16.).max(28.))
            .collect();
        let total: f64 = widths.iter().sum();
        let mut x = if vertical {
            if legend_pos == "l" {
                bounds.x + 3.
            } else {
                bounds.right() - legend_size + 3.
            }
        } else {
            bounds.x + (bounds.width - total) / 2.
        };
        let mut y = if vertical {
            bounds.y + (bounds.height - entries.len() as f64 * (style.size + 7.)) / 2.
        } else if legend_pos == "t" {
            area.y - legend_size + 2.
        } else {
            bounds.bottom() - style.size - 8.
        };
        for ((name, fill), width) in entries.iter().zip(widths) {
            rectangle(
                &mut out,
                Rect {
                    x,
                    y: y + style.size * 0.3,
                    width: 5.,
                    height: 5.,
                },
                Some(fill.clone()),
                None,
            );
            label(
                &mut out,
                &ctx.source,
                Rect {
                    x: x + 8.,
                    y,
                    width: if vertical {
                        legend_size - 12.
                    } else {
                        width - 8.
                    },
                    height: style.size + 8.,
                },
                name,
                &style,
                "l",
            );
            if vertical {
                y += style.size + 7.;
            } else {
                x += width;
            }
        }
    }
    ctx.issue("pptx_chart_layout", "Chart cached data was imported as editable vector marks and text; automatic label placement and Office chart styling may differ.");
    Ok(out)
}

fn cache(node: Node<'_, '_>) -> Result<Vec<Option<String>>> {
    let data = ["numCache", "strCache", "numLit", "strLit"]
        .iter()
        .find_map(|name| descendant(node, name));
    let Some(data) = data else {
        return Ok(child(node, "v")
            .and_then(|n| n.text())
            .map(|s| vec![Some(s.into())])
            .unwrap_or_default());
    };
    let mut out = Vec::new();
    for p in children(data, "pt") {
        let index = number(p, "idx", 0.);
        ensure!(
            (0.0..100_000.0).contains(&index) && index.fract() == 0.,
            "invalid/excessive chart point index"
        );
        let index = index as usize;
        out.resize(out.len().max(index + 1), None);
        out[index] = child(p, "v").and_then(|n| n.text()).map(str::to_owned);
    }
    let count = child(data, "ptCount")
        .map(|n| number(n, "val", 0.))
        .unwrap_or(out.len() as f64);
    ensure!(
        (0.0..=100_000.0).contains(&count),
        "excessive chart point count"
    );
    out.resize(out.len().max(count as usize), None);
    Ok(out)
}
fn val<'a>(n: Node<'a, 'a>, name: &str, default: &'a str) -> &'a str {
    child(n, name)
        .and_then(|n| n.attribute("val"))
        .unwrap_or(default)
}
fn value(n: Node<'_, '_>, name: &str, default: f64) -> f64 {
    child(n, name)
        .map(|n| number(n, "val", default))
        .unwrap_or(default)
}
fn flag(n: Node<'_, '_>, name: &str, default: bool) -> bool {
    child(n, name)
        .map(|n| boolean(n, "val", default))
        .unwrap_or(default)
}
fn fill(ctx: &Context<'_>, n: Node<'_, '_>) -> Option<Brush> {
    child(n, "spPr").and_then(|n| ctx.theme.brush(n, None))
}
fn palette(ctx: &Context<'_>, index: usize) -> Brush {
    Brush::Solid {
        color: *ctx
            .theme
            .colors
            .get(&format!("accent{}", index % 6 + 1))
            .unwrap_or(&[68, 114, 196, 255]),
    }
}
fn point_fill(ctx: &Context<'_>, s: &Series<'_>, i: usize, vary: bool) -> Brush {
    children(s.node, "dPt")
        .find(|n| value(*n, "idx", -1.) == i as f64)
        .and_then(|n| fill(ctx, n))
        .unwrap_or_else(|| {
            if vary {
                palette(ctx, i)
            } else {
                s.fill.clone()
            }
        })
}
fn line_style(paint: Brush, width: f64) -> Stroke {
    Stroke {
        paint,
        width,
        cap: "round".into(),
        join: "round".into(),
        dash: Vec::new(),
        miter_limit: 4.,
    }
}
fn rectangle(out: &mut Vec<Element>, bounds: Rect, fill: Option<Brush>, stroke: Option<Stroke>) {
    if fill.is_some() || stroke.is_some() {
        out.push(Element::Shape(VectorShape {
            bounds,
            commands: geometry::rect_commands(bounds.width, bounds.height),
            fill,
            stroke,
        }));
    }
}
fn polyline(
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
fn text_style(ctx: &mut Context<'_>, n: Node<'_, '_>, base: &TextStyle) -> Result<TextStyle> {
    if let Some(tx) = child(n, "txPr") {
        Ok(text::paragraphs(ctx, tx, &[], Some(base.clone()))?
            .into_iter()
            .flat_map(|p| p.runs)
            .next()
            .map(|r| r.style)
            .unwrap_or(base.clone()))
    } else {
        Ok(base.clone())
    }
}
fn label(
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
        math: None,
        math_inline: false,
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
fn data_range(kind: Node<'_, '_>, series: &[Series<'_>]) -> (f64, f64) {
    let grouping = val(kind, "grouping", "standard");
    let stacked = matches!(grouping, "stacked" | "percentStacked");
    let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for i in 0..n {
        let (mut positive, mut negative) = (0.0_f64, 0.0_f64);
        for v in series
            .iter()
            .filter_map(|s| s.values.get(i).copied().flatten())
        {
            if stacked {
                positive += v.max(0.);
                negative += v.min(0.);
            } else {
                high = high.max(v);
                low = low.min(v);
            }
        }
        if stacked {
            high = high.max(positive);
            low = low.min(negative);
        }
    }
    if grouping == "percentStacked" {
        (if low < 0. { -1. } else { 0. }, 1.)
    } else {
        (low, high)
    }
}

fn nice_step(raw: f64) -> f64 {
    let magnitude = 10_f64.powf(raw.log10().floor());
    let ratio = raw / magnitude;
    [1., 2., 5., 10.]
        .into_iter()
        .find(|n| *n >= ratio)
        .unwrap_or(10.)
        * magnitude
}
fn numeric(v: f64, percent: bool) -> String {
    if percent {
        return format!("{:.0}%", v * 100.);
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}
fn marker(
    ctx: &Context<'_>,
    out: &mut Vec<Element>,
    s: &Series<'_>,
    _index: usize,
    at: [f64; 2],
) -> Result<()> {
    let Some(m) = child(s.node, "marker") else {
        return Ok(());
    };
    let symbol = val(m, "symbol", "none");
    if symbol == "none" {
        return Ok(());
    }
    let size = value(m, "size", 5.).clamp(2., 72.);
    let shape = match symbol {
        "circle" => "ellipse",
        "diamond" => "diamond",
        "triangle" => "triangle",
        _ => "rect",
    };
    let xml = format!("<prstGeom prst=\"{shape}\"/>");
    let doc = parse(&xml)?;
    let fill = fill(ctx, m).unwrap_or_else(|| s.fill.clone());
    let stroke = child(m, "spPr")
        .and_then(|n| child(n, "ln"))
        .and_then(|n| ctx.theme.stroke(n, None));
    out.extend(geometry::shapes(
        Some(doc.root_element()),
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
fn data_label(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    s: &Series<'_>,
    i: usize,
    at: [f64; 2],
    v: f64,
    total: f64,
    base: &TextStyle,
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
            .map(|n| boolean(n, "val", false))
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
    if enabled("showPercent") && total > 0. {
        parts.push(format!("{:.0}%", v / total * 100.));
    }
    let style = text_style(ctx, labels, base)?;
    let style = text_style(ctx, local.unwrap_or(labels), &style)?;
    label(
        out,
        &ctx.source,
        Rect {
            x: at[0] - 28.,
            y: at[1] - style.size / 2.,
            width: 56.,
            height: style.size * 2.,
        },
        &parts.join(" "),
        &style,
        "ctr",
    );
    Ok(())
}
fn draw_pie(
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
    let radius = area.width.min(area.height) / 2. * 0.9;
    let center = [area.x + area.width / 2., area.y + area.height / 2.];
    let mut angle = (value(kind, "firstSliceAng", 0.) - 90.).to_radians();
    let hole = if kind.tag_name().name() == "doughnutChart" {
        value(kind, "holeSize", 50.).clamp(10., 90.) / 100.
    } else {
        0.
    };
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
        if hole == 0. {
            points.push(center);
        }
        for j in 0..=steps {
            let a = angle + sweep * j as f64 / steps as f64;
            points.push([center[0] + radius * a.cos(), center[1] + radius * a.sin()]);
        }
        if hole > 0. {
            for j in (0..=steps).rev() {
                let a = angle + sweep * j as f64 / steps as f64;
                points.push([
                    center[0] + radius * hole * a.cos(),
                    center[1] + radius * hole * a.sin(),
                ]);
            }
        }
        let point = children(s.node, "dPt").find(|n| value(*n, "idx", -1.) == i as f64);
        let stroke = point
            .and_then(|n| child(n, "spPr"))
            .and_then(|n| child(n, "ln"))
            .and_then(|n| ctx.theme.stroke(n, None))
            .or_else(|| Some(line_style(Brush::Solid { color: [255; 4] }, 1.)));
        polyline(out, points, Some(point_fill(ctx, s, i, true)), stroke, true);
        let labels = child(s.node, "dLbls").or_else(|| child(kind, "dLbls"));
        let factor = if labels
            .is_some_and(|n| matches!(val(n, "dLblPos", "bestFit"), "outEnd" | "bestFit"))
        {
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
                center[0] + radius * factor * mid.cos(),
                center[1] + radius * factor * mid.sin(),
            ],
            *v,
            total,
            base,
        )?;
        angle += sweep;
    }
    Ok(())
}
fn draw_radar(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    kind: Node<'_, '_>,
    series: &[Series<'_>],
    area: Rect,
    max: f64,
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
    let grid = line_style(
        Brush::Solid {
            color: [217, 217, 217, 255],
        },
        0.75,
    );
    for ring in 1..=5 {
        polyline(
            out,
            (0..n)
                .map(|i| point(i, radius * ring as f64 / 5.))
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
            .map(|(i, v)| point(i, v.unwrap_or(0.).max(0.) / max * radius))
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
            marker(ctx, out, s, i, at)?;
        }
    }
    Ok(())
}

fn format_category(value: f64, format: &str, date1904: bool) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let format = format.to_ascii_lowercase();
    if matches!(
        format.as_str(),
        "m/d/yyyy" | "mm/dd/yyyy" | "yyyy-mm-dd" | "yyyy/m/d" | "d/m/yyyy" | "dd/mm/yyyy"
    ) && (0.0..=2_958_465.0).contains(&value)
    {
        let mut day = value.floor() as i32;
        let mut year = if date1904 { 1904 } else { 1900 };
        let (month, date) = if !date1904 && day == 60 {
            (2, 29)
        } else {
            if !date1904 {
                day -= i32::from(day > 60) + 1;
            }
            if day < 0 {
                year = 1899;
                day = 364;
            }
            let leap = |y: i32| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
            while day >= if leap(year) { 366 } else { 365 } {
                day -= if leap(year) { 366 } else { 365 };
                year += 1;
            }
            let months = [
                31,
                if leap(year) { 29 } else { 28 },
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ];
            let mut month = 0;
            while day >= months[month] {
                day -= months[month];
                month += 1;
            }
            (month + 1, day + 1)
        };
        return match format.as_str() {
            "mm/dd/yyyy" => format!("{month:02}/{date:02}/{year}"),
            "yyyy-mm-dd" => format!("{year}-{month:02}-{date:02}"),
            "yyyy/m/d" => format!("{year}/{month}/{date}"),
            "d/m/yyyy" => format!("{date}/{month}/{year}"),
            "dd/mm/yyyy" => format!("{date:02}/{month:02}/{year}"),
            _ => format!("{month}/{date}/{year}"),
        };
    }
    numeric(value, format.contains('%'))
}

#[cfg(test)]
mod tests {
    use super::format_category;
    #[test]
    fn cached_excel_dates_use_the_workbook_epoch_and_1900_leap_quirk() {
        assert_eq!(format_category(37261., "m/d/yyyy", false), "1/5/2002");
        assert_eq!(format_category(60., "yyyy-mm-dd", false), "1900-02-29");
        assert_eq!(format_category(61., "m/d/yyyy", false), "3/1/1900");
        assert_eq!(format_category(0., "yyyy-mm-dd", true), "1904-01-01");
        assert_eq!(format_category(0., "yyyy-mm-dd", false), "1899-12-31");
        assert_eq!(format_category(0.25, "0%", false), "25%");
    }
}
