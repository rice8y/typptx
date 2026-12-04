//! Cached chart data becomes editable vector marks and text. Workbooks are not
//! executed; uncached values and chart types we cannot interpret stay diagnosed.
use super::{Context, geometry, package::*, text};
use crate::ir::*;
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;
use std::collections::BTreeMap;

mod axis;
mod bubble;
mod category;
mod content;
mod date_axis;
mod error_bars;
mod extended;
mod native;
mod of_pie;
mod picture_marker;
mod spline;
mod stock;
mod three_d;
mod trendline;
mod workbook;
pub(super) use workbook::update as update_workbook;

pub(super) fn complete_workbook(ctx: &mut Context<'_>, xml: &str) -> Result<String> {
    workbook::complete(ctx, xml, &ctx.rels.clone())
}

pub(super) fn preview(
    ctx: &mut Context<'_>,
    root: Node<'_, '_>,
    bounds: Rect,
) -> Result<Vec<Element>> {
    ctx.theme.apply_map(child(root, "clrMapOvr"));
    let mut elements = if root.tag_name().namespace() == Some(extended::NS) {
        extended::read(ctx, root, bounds)?
    } else {
        read_chart(ctx, root, bounds)?
    };
    if let Some(reference) = child(root, "userShapes") {
        elements.extend(super::chart_drawing::read(
            ctx,
            reference,
            &ctx.rels.clone(),
            bounds,
            1,
        )?);
    }
    Ok(elements)
}

struct Series<'a> {
    node: Node<'a, 'a>,
    name: String,
    categories: Vec<String>,
    hierarchy: Option<category::Hierarchy>,
    pictures: picture_marker::Markers,
    dates: Option<date_axis::Data>,
    values: Vec<Option<f64>>,
    x_values: Vec<Option<f64>>,
    bubble_sizes: Option<Vec<Option<f64>>>,
    range_labels: Option<Vec<Option<String>>>,
    errors: Vec<error_bars::ErrorBars>,
    trendlines: Vec<trendline::Trendline<'a>>,
    fill: Brush,
    stroke: Option<Stroke>,
    smooth: bool,
}

pub(super) fn read(
    ctx: &mut Context<'_>,
    reference: Node<'_, '_>,
    bounds: Rect,
    depth: usize,
) -> Result<Vec<Element>> {
    ensure!(depth < 64, "PPTX chart nesting exceeds 64 levels");
    let id = rel_id(reference, "id").context("chart has no relationship ID")?;
    let rel = ctx.rels.get(id).context("chart relationship is missing")?;
    ensure!(
        !rel.external
            && (rel.is_type("chart")
                || rel.kind == "http://schemas.microsoft.com/office/2014/relationships/chartEx"),
        "invalid chart relationship"
    );
    let chart_part = rel.target.clone();
    let relationship_type = rel.kind.clone();
    let original_xml = ctx.package.xml_text(&chart_part)?;
    let xml = ctx.package.xml(&chart_part)?;
    let chart_rels = ctx.package.relationships(&chart_part)?;
    let xml = workbook::complete(ctx, &xml, &chart_rels)?;
    let doc = parse(&xml)?;
    let previous = ctx.theme.clone();
    // Image references inside a chart belong to the chart part, even if a
    // slide relationship happens to use the same ID.
    let previous_rels = std::mem::replace(&mut ctx.rels, chart_rels.clone());
    let previous_part = std::mem::replace(&mut ctx.part, chart_part.clone());
    let diagnostics_start = ctx.diagnostics.len();
    let result = (|| {
        ctx.theme.apply_override(ctx.package, &chart_rels)?;
        let root = doc.root_element();
        ctx.theme.apply_map(child(root, "clrMapOvr"));
        let mut elements = if root.tag_name().namespace() == Some(extended::NS) {
            extended::read(ctx, root, bounds)?
        } else {
            read_chart(ctx, root, bounds)?
        };
        if let Some(reference) = child(root, "userShapes") {
            match super::chart_drawing::read(ctx, reference, &chart_rels, bounds, depth) {
                Ok(drawing) => elements.extend(drawing),
                Err(error) => ctx.issue("unsupported_pptx_chart_drawing", format!("{error:#}")),
            }
        }
        // A caller using --skip-unsupported must still be able to export the
        // supported preview. Keeping a broken native dependency would make
        // preview regeneration fail again (or emit an invalid Office object).
        if ctx.diagnostics[diagnostics_start..]
            .iter()
            .any(|d| d.code.starts_with("unsupported_"))
        {
            return Ok(elements);
        }
        let preserved = workbook::complete(ctx, &original_xml, &chart_rels)?;
        Ok(vec![native::capture(
            ctx,
            &chart_part,
            &relationship_type,
            &preserved,
            bounds,
            elements,
        )?])
    })();
    ctx.theme = previous;
    ctx.rels = previous_rels;
    ctx.part = previous_part;
    result
}

fn read_chart(ctx: &mut Context<'_>, root: Node<'_, '_>, bounds: Rect) -> Result<Vec<Element>> {
    for fill in root
        .descendants()
        .filter(|n| content::visible(*n) && n.tag_name().name() == "gradFill")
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
                "barChart"
                    | "lineChart"
                    | "pieChart"
                    | "doughnutChart"
                    | "radarChart"
                    | "areaChart"
                    | "scatterChart"
                    | "bubbleChart"
                    | "stockChart"
                    | "ofPieChart"
                    | "bar3DChart"
                    | "line3DChart"
                    | "area3DChart"
                    | "pie3DChart"
                    | "surfaceChart"
                    | "surface3DChart"
            ),
            "unsupported chart type: {}",
            p.tag_name().name()
        );
    }
    let mut groups = Vec::new();
    let mut series_index = 0;
    for p in &plots {
        let mut series = Vec::new();
        let bubbles = p.tag_name().name() == "bubbleChart";
        if bubbles {
            bubble::Options::read(*p)?;
        }
        let cat_axis = children(plot, "dateAx").find(|axis| {
            children(*p, "axId").any(|id| {
                id.attribute("val") == child(*axis, "axId").and_then(|n| n.attribute("val"))
            })
        });
        for n in children(*p, "ser") {
            let scatter = xy_plot(*p);
            let data = child(n, if scatter { "yVal" } else { "val" })
                .context("chart series has no values")?;
            let cached = cache(data)?;
            ensure!(
                !cached.is_empty(),
                "chart series has no cached numeric values"
            );
            let mut values = cached
                .iter()
                .map(|v| v.as_deref().map(str::parse::<f64>).transpose())
                .collect::<std::result::Result<Vec<_>, _>>()?;
            ensure!(
                values.iter().flatten().all(|v| v.is_finite()),
                "non-finite chart values"
            );
            if bubbles
                || p.tag_name().name() == "stockChart"
                || content::blanks(chart, *p) == "zero"
            {
                values.iter_mut().for_each(|v| {
                    v.get_or_insert(0.);
                });
            }
            let category_source = child(n, if scatter { "xVal" } else { "cat" });
            let hierarchy = category::Hierarchy::read(category_source, values.len())?;
            let x_values = if scatter {
                let mut xs = if let Some(source) = child(n, "xVal") {
                    cache(source)?
                        .into_iter()
                        .map(|v| v.map(|s| s.parse::<f64>()).transpose())
                        .collect::<std::result::Result<Vec<_>, _>>()?
                } else if bubbles {
                    (1..=values.len()).map(|i| Some(i as f64)).collect()
                } else {
                    anyhow::bail!("scatter series has no x values");
                };
                ensure!(
                    !xs.is_empty() && xs.iter().flatten().all(|v| v.is_finite()),
                    "XY series requires finite cached x values"
                );
                if bubbles {
                    xs.resize(values.len(), None);
                    xs.iter_mut().for_each(|v| {
                        v.get_or_insert(0.);
                    });
                }
                xs
            } else {
                Vec::new()
            };
            let mut categories = category_source
                .map(cache)
                .transpose()?
                .unwrap_or_else(|| (1..=values.len()).map(|i| Some(i.to_string())).collect())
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
            if let Some(hierarchy) = &hierarchy {
                categories = (0..values.len())
                    .map(|i| hierarchy.flattened(i).to_owned())
                    .collect();
            }
            let name = child(n, "tx")
                .map(cache)
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .flatten()
                .next()
                .unwrap_or_else(|| {
                    format!("Series {:.0}", value(n, "idx", series_index as f64) + 1.)
                });
            let fill = fill(ctx, n)
                .or_else(|| shape_stroke(ctx, n).map(|s| s.paint))
                .unwrap_or_else(|| palette(ctx, series_index));
            let stroke = child(n, "spPr")
                .and_then(|n| child(n, "ln"))
                .map(|n| ctx.theme.stroke(n, None))
                .unwrap_or_else(|| Some(line_style(fill.clone(), 2.25)));
            let errors = error_bars::ErrorBars::read(ctx, n, *p, &values, &x_values);
            let bubble_sizes = bubbles.then(|| bubble::sizes(n)).transpose()?;
            let range_labels = content::extension(n, "datalabelsRange")
                .and_then(|n| {
                    n.children()
                        .find(|n| n.has_tag_name((content::C15, "dlblRangeCache")))
                })
                .map(cache)
                .transpose()?;
            let mut s = Series {
                node: n,
                name,
                categories,
                dates: if hierarchy.is_none() {
                    date_axis::Data::read(cat_axis, n, flag(root, "date1904", false))?
                } else {
                    None
                },
                hierarchy,
                pictures: picture_marker::Markers::read(ctx, n),
                values,
                x_values,
                bubble_sizes,
                range_labels,
                errors,
                trendlines: Vec::new(),
                fill,
                stroke,
                smooth: (scatter
                    && !bubbles
                    && val(*p, "scatterStyle", "marker").starts_with("smooth"))
                    || flag(
                        n,
                        "smooth",
                        flag(*p, "smooth", p.tag_name().name() == "stockChart"),
                    ),
            };
            s.trendlines = trendline::Trendline::read(ctx, &s, *p);
            series.push(s);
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
    base.kerning = false;
    base.color = [89, 89, 89, 255];
    base = text_style(ctx, root, &base)?;
    let first_series = groups.iter().flat_map(|(_, s)| s).next().unwrap();
    let pie = matches!(
        plots[0].tag_name().name(),
        "pieChart" | "doughnutChart" | "ofPieChart" | "pie3DChart"
    );
    let title = child(chart, "title");
    let title_text = title
        .map(|n| {
            if let Ok(Some(value)) = content::text(n) {
                return value;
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
    let axis_titles = content::axis_titles(plot)?;
    for side in ["l", "r", "t", "b"] {
        let mut title_space = 0.0_f64;
        for (axis, _) in &axis_titles {
            if val(*axis, "axPos", "l") == side {
                let style = text_style(ctx, child(*axis, "title").unwrap(), &base)?;
                title_space = title_space.max(style.size * 1.8);
            }
        }
        if title_space > 0. {
            match side {
                "l" => {
                    area.x += title_space;
                    area.width -= title_space;
                }
                "r" => area.width -= title_space,
                "t" => {
                    area.y += title_space;
                    area.height -= title_space;
                }
                _ => area.height -= title_space,
            }
        }
    }
    // Reserve room for all visible category tiers before applying an explicit
    // plot rectangle. Keep title offsets consistent with the added label space.
    let mut label_space: [f64; 4] = [35., 35., 26., 26.];
    let mut extra_space: [f64; 4] = [0.; 4];
    for axis in plot
        .children()
        .filter(|n| matches!(n.tag_name().name(), "catAx" | "dateAx"))
    {
        if flag(axis, "delete", false) || val(axis, "tickLblPos", "nextTo") == "none" {
            continue;
        }
        let selected = groups.iter().find_map(|(kind, series)| {
            if matches!(
                kind.tag_name().name(),
                "pieChart" | "doughnutChart" | "radarChart"
            ) {
                return None;
            }
            children(*kind, "axId")
                .any(|id| {
                    id.attribute("val") == child(axis, "axId").and_then(|n| n.attribute("val"))
                })
                .then(|| {
                    series
                        .iter()
                        .find_map(|s| s.hierarchy.as_ref())
                        .map(|h| (*kind, h))
                })
                .flatten()
        });
        if let Some((kind, hierarchy)) = selected {
            let horizontal =
                kind.tag_name().name() == "barChart" && val(kind, "barDir", "col") == "bar";
            let style = text_style(ctx, axis, &base)?;
            let side = category::side(axis, horizontal);
            let index = match side {
                "l" => 0,
                "r" => 1,
                "t" => 2,
                _ => 3,
            };
            let space = hierarchy.extent(axis, style.size, horizontal);
            label_space[index] = label_space[index].max(space);
            extra_space[index] =
                extra_space[index].max((space - [35., 15., 12., 23.][index]).max(0.));
        }
    }
    area.x += extra_space[0];
    area.y += extra_space[2];
    area.width -= extra_space[0] + extra_space[1];
    area.height -= extra_space[2] + extra_space[3];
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
    content::draw_axis_titles(ctx, &mut out, &axis_titles, area, &base, label_space)?;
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
        if matches!(
            kind.tag_name().name(),
            "bar3DChart"
                | "line3DChart"
                | "area3DChart"
                | "pie3DChart"
                | "surfaceChart"
                | "surface3DChart"
        ) {
            three_d::draw(ctx, &mut out, chart, plot, *kind, series, area, &base)?;
            continue;
        }
        if kind.tag_name().name() == "ofPieChart" {
            of_pie::draw(ctx, &mut out, *kind, &series[0], area, &base)?;
            continue;
        }
        if matches!(kind.tag_name().name(), "pieChart" | "doughnutChart") {
            let count = if kind.tag_name().name() == "doughnutChart" {
                series.len()
            } else {
                1
            };
            for (index, s) in series.iter().take(count).enumerate() {
                draw_pie(ctx, &mut out, *kind, s, area, &base, [index, count])?;
            }
            continue;
        }
        let own_axes: Vec<_> = children(*kind, "axId")
            .filter_map(|n| axes.get(n.attribute("val").unwrap_or("")))
            .copied()
            .collect();
        let scatter = xy_plot(*kind);
        let bubbles = if kind.tag_name().name() == "bubbleChart" {
            Some(bubble::Options::read(*kind)?)
        } else {
            None
        };
        let bubble_scale = bubbles.as_ref().map(|b| b.scale(series, bounds));
        let area_chart = kind.tag_name().name() == "areaChart";
        let stock_chart = kind.tag_name().name() == "stockChart";
        let x_axis = if scatter {
            own_axes.first().copied()
        } else {
            None
        };
        let value_axis = if scatter {
            own_axes.get(1).copied()
        } else {
            own_axes
                .iter()
                .find(|n| n.tag_name().name() == "valAx")
                .copied()
        };
        if scatter {
            ensure!(
                x_axis.is_some() && value_axis.is_some(),
                "XY chart requires x and y axes"
            );
        }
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
        if value_axis
            .and_then(|a| child(a, "scaling"))
            .and_then(|s| child(s, "logBase"))
            .is_some()
        {
            let mut values = Vec::new();
            for (plot, series) in &groups {
                if *plot != *kind && !value_axis.is_some_and(|a| shares_axis(*plot, a)) {
                    continue;
                }
                values.extend(logarithmic_values(*plot, series)?);
            }
            low = values.iter().copied().fold(f64::INFINITY, f64::min);
            high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        }
        let scale = axis::Scale::new(value_axis, low, high)?;
        let x_scale = if scatter {
            let logarithmic = x_axis
                .and_then(|a| child(a, "scaling"))
                .and_then(|s| child(s, "logBase"))
                .is_some();
            let mut values = Vec::new();
            for (plot, series) in &groups {
                if *plot == *kind || x_axis.is_some_and(|a| shares_axis(*plot, a)) {
                    for series in series {
                        values.extend(axis_data(series, true, true, logarithmic)?);
                    }
                }
            }
            ensure!(!values.is_empty(), "scatter chart has no x data");
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            Some(axis::Scale::new(x_axis, min, max)?)
        } else {
            None
        };
        let cat_reversed = cat_axis
            .and_then(|n| child(n, "scaling"))
            .is_some_and(|n| val(n, "orientation", "minMax") == "maxMin");
        let horizontal =
            kind.tag_name().name() == "barChart" && val(*kind, "barDir", "col") == "bar";
        let radar = kind.tag_name().name() == "radarChart";
        let categories = &series[0].categories;
        let coord = |v: f64| {
            let f = scale.fraction(v).clamp(0., 1.);
            if horizontal {
                area.x + f * area.width
            } else {
                area.bottom() - f * area.height
            }
        };
        if radar {
            draw_radar(ctx, &mut out, *kind, series, area, &scale, &base)?;
            continue;
        }
        if let Some(axis) = value_axis
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            let style = text_style(ctx, axis, &base)?;
            let grid = grid_stroke(ctx, axis);
            for &v in &scale.ticks {
                let c = coord(v);
                if let Some(stroke) = &grid {
                    polyline(
                        &mut out,
                        if horizontal {
                            vec![[c, area.y], [c, area.bottom()]]
                        } else {
                            vec![[area.x, c], [area.right(), c]]
                        },
                        None,
                        Some(stroke.clone()),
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
            }
        }
        if let (Some(axis), Some(xs)) = (x_axis, &x_scale)
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            draw_x_axis(ctx, &mut out, axis, xs, area, &base)?;
        }
        let mid_category = n > 1
            && ((area_chart
                && value_axis.is_none_or(|a| val(a, "crossBetween", "midCat") != "between"))
                || (stock_chart
                    && value_axis.is_some_and(|a| val(a, "crossBetween", "between") == "midCat")));
        let shared_categories: Vec<_> = groups
            .iter()
            .filter(|(plot, _)| {
                *plot == *kind || cat_axis.is_some_and(|axis| shares_axis(*plot, axis))
            })
            .flat_map(|(_, series)| series)
            .collect();
        let dates = date_axis::Categories::read(cat_axis, &shared_categories, mid_category)?;
        let (mut cat_low, mut cat_high): (f64, f64) = if mid_category {
            (1., n as f64)
        } else {
            (0.5, n as f64 + 0.5)
        };
        for s in &shared_categories {
            for trend in &s.trendlines {
                let [low, high] = trend.domain();
                cat_low = cat_low.min(low);
                cat_high = cat_high.max(high);
            }
        }
        let cat_coordinate = |value: f64| {
            let f = dates.as_ref().map_or_else(
                || {
                    let f = (value - cat_low) / (cat_high - cat_low);
                    if cat_reversed { 1. - f } else { f }
                },
                |dates| dates.fraction(value, cat_reversed),
            );
            if horizontal {
                area.y + f * area.height
            } else {
                area.x + f * area.width
            }
        };
        let cat_position = |s: &Series<'_>, i: usize| {
            let value = s.dates.as_ref().map_or(Some((i + 1) as f64), |dates| {
                dates.positions.get(i).copied()
            });
            value.map_or(f64::NAN, cat_coordinate)
        };
        if let Some(axis) = cat_axis
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            let style = text_style(ctx, axis, &base)?;
            if val(axis, "tickLblPos", "nextTo") != "none"
                && let Some(hierarchy) = shared_categories.iter().find_map(|s| s.hierarchy.as_ref())
            {
                hierarchy.draw(
                    ctx,
                    &mut out,
                    axis,
                    area,
                    n,
                    cat_coordinate,
                    horizontal,
                    &style,
                )?;
            } else if val(axis, "tickLblPos", "nextTo") != "none" {
                let labels = dates.as_ref().map_or_else(
                    || {
                        (0..n)
                            .map(|i| {
                                (
                                    cat_position(&series[0], i),
                                    categories.get(i).cloned().unwrap_or_default(),
                                )
                            })
                            .collect::<Vec<_>>()
                    },
                    |dates| {
                        dates
                            .labels(cat_reversed)
                            .map(|(f, label)| {
                                (
                                    if horizontal {
                                        area.y + f * area.height
                                    } else {
                                        area.x + f * area.width
                                    },
                                    label,
                                )
                            })
                            .collect()
                    },
                );
                for (c, text) in labels {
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
                        &text,
                        &style,
                        if horizontal { "r" } else { "ctr" },
                    );
                }
            }
            if let Some(line) = shape_stroke(ctx, axis) {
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
        let gap = chart_percent(*kind, "gapWidth", 150.) / 100.;
        let mut positives = vec![0.; n];
        let mut negatives = vec![0.; n];
        let mut annotations = Vec::new();
        for (si, s) in series.iter().enumerate() {
            let mut points = Vec::new();
            let mut bottom = Vec::new();
            let style = val(*kind, "scatterStyle", "marker");
            let connected = bubbles.is_none()
                && (!stock_chart || s.stroke.is_some())
                && (!scatter || matches!(style, "line" | "lineMarker" | "smooth" | "smoothMarker"));
            for (i, v) in s.values.iter().enumerate() {
                if bubbles.as_ref().is_some_and(|b| !b.visible(s, i)) {
                    continue;
                }
                let v = *v;
                let pair = v.and_then(|v| {
                    if scatter {
                        s.x_values.get(i).copied().flatten().map(|x| (x, v))
                    } else {
                        Some((0., v))
                    }
                });
                let Some((x, mut v)) = pair else {
                    if content::blanks(chart, *kind) == "span" {
                        continue;
                    }
                    draw_series_path(
                        &mut out,
                        &mut points,
                        &mut bottom,
                        s,
                        area_chart,
                        connected,
                        area,
                    );
                    continue;
                };
                let error_factor = if percent {
                    let total: f64 = series
                        .iter()
                        .filter_map(|s| s.values.get(i).copied().flatten())
                        .map(f64::abs)
                        .sum();
                    if total > 0. { 1. / total } else { 0. }
                } else {
                    1.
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
                let cp = x_scale.as_ref().map_or_else(
                    || cat_position(s, i),
                    |xs| area.x + xs.fraction(x) * area.width,
                );
                let category_visible = dates.is_none()
                    || (if horizontal {
                        area.y..=area.bottom()
                    } else {
                        area.x..=area.right()
                    })
                    .contains(&cp);
                if !cp.is_finite() || (!category_visible && kind.tag_name().name() == "barChart") {
                    continue;
                }
                let mut at = if horizontal {
                    [coord(top), cp]
                } else {
                    [cp, coord(top)]
                };
                let mut bubble_radius = None;
                if kind.tag_name().name() == "barChart" {
                    let band = if horizontal {
                        area.height / (cat_high - cat_low)
                    } else {
                        area.width / (cat_high - cat_low)
                    };
                    let band = dates.as_ref().map_or(band, |dates| {
                        (if horizontal { area.height } else { area.width }) / dates.bands
                    });
                    let count = if stacked { 1 } else { series.len() };
                    let width = band / (count as f64 + gap.max(0.));
                    let offset = if stacked {
                        0.
                    } else {
                        (si as f64 - (series.len() - 1) as f64 / 2.) * width
                    };
                    let c = cp + offset;
                    if horizontal {
                        at[1] = c;
                    } else {
                        at[0] = c;
                    }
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
                        shape_stroke(ctx, s.node),
                    );
                } else if let (Some(bubbles), Some(bubble_scale)) = (&bubbles, bubble_scale) {
                    at[1] = area.bottom() - scale.fraction(top) * area.height;
                    bubble_radius = Some(
                        bubbles.draw(ctx, &mut out, *kind, s, i, at, bubble_scale, area)? / 2.,
                    );
                } else {
                    let at = if !horizontal {
                        [cp, area.bottom() - scale.fraction(top) * area.height]
                    } else {
                        at
                    };
                    points.push(at);
                    if area_chart {
                        bottom.push([cp, coord(base_value)]);
                    }
                    if !area_chart
                        && category_visible
                        && scale.contains(top)
                        && x_scale.as_ref().is_none_or(|xs| xs.contains(x))
                    {
                        let default_marker =
                            scatter && matches!(style, "marker" | "lineMarker" | "smoothMarker");
                        if stock_chart {
                            stock::marker(ctx, &mut annotations, s, si, i, at)?;
                        } else {
                            marker(ctx, &mut annotations, s, i, at, default_marker)?;
                        }
                    }
                }
                for errors in &s.errors {
                    let (error_scale, center) = if scatter && errors.x {
                        (x_scale.as_ref().unwrap(), x)
                    } else {
                        (&scale, top)
                    };
                    errors.draw(
                        &mut annotations,
                        i,
                        center,
                        at,
                        error_scale,
                        area,
                        error_factor,
                    );
                }
                if (category_visible
                    && scale.contains(top)
                    && x_scale.as_ref().is_none_or(|xs| xs.contains(x)))
                    || bubble_radius.is_some_and(|r| bubble::intersects(at, r, area))
                {
                    data_label(
                        ctx,
                        &mut annotations,
                        *kind,
                        s,
                        i,
                        at,
                        v,
                        1.,
                        &base,
                        bubble_radius,
                    )?;
                }
            }
            if kind.tag_name().name() != "barChart" {
                draw_series_path(
                    &mut out,
                    &mut points,
                    &mut bottom,
                    s,
                    area_chart,
                    connected,
                    area,
                );
            }
        }
        if stock_chart {
            stock::draw(
                ctx,
                &mut out,
                *kind,
                series,
                &scale,
                area,
                n,
                dates.as_ref().map_or(
                    if mid_category {
                        (n - 1) as f64
                    } else {
                        n as f64
                    },
                    |dates| dates.bands,
                ),
                |i| cat_position(&series[0], i),
            );
        }
        for trend in series.iter().flat_map(|s| &s.trendlines) {
            trend.draw(
                ctx,
                &mut out,
                area,
                bounds,
                |[x, y]| {
                    let cp = x_scale.as_ref().map_or_else(
                        || cat_coordinate(x),
                        |xs| area.x + xs.trend_fraction(x) * area.width,
                    );
                    let f = scale.trend_fraction(y);
                    if horizontal {
                        [area.x + f * area.width, cp]
                    } else {
                        [cp, area.bottom() - f * area.height]
                    }
                },
                &base,
            )?;
        }
        out.extend(annotations);
    }
    if let Some(legend) = legend {
        let style = text_style(ctx, legend, &base)?;
        let mut entries: Vec<_> = if matches!(
            plots[0].tag_name().name(),
            "surfaceChart" | "surface3DChart"
        ) {
            three_d::legend(ctx, plot, plots[0], &groups[0].1)?
                .into_iter()
                .map(|(name, paint)| (name, Some(paint), None, None))
                .collect()
        } else if pie {
            (0..first_series.values.len())
                .map(|i| {
                    (
                        first_series.categories.get(i).cloned().unwrap_or_default(),
                        Some(point_fill(ctx, first_series, i, true)),
                        None,
                        None,
                    )
                })
                .collect()
        } else {
            groups
                .iter()
                .flat_map(|(_, s)| s)
                .map(|s| (s.name.clone(), Some(s.fill.clone()), None, Some(s)))
                .collect()
        };
        if !pie {
            entries.extend(
                groups
                    .iter()
                    .flat_map(|(_, s)| s)
                    .flat_map(|s| &s.trendlines)
                    .map(|t| (t.name.clone(), None, t.stroke.clone(), None)),
            );
        }
        let entries: Vec<_> = entries
            .into_iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                (!children(legend, "legendEntry")
                    .any(|n| value(n, "idx", -1.) == i as f64 && flag(n, "delete", false)))
                .then_some(entry)
            })
            .collect();
        let vertical = matches!(legend_pos, "r" | "l" | "tr");
        let widths: Vec<_> = entries
            .iter()
            .map(|(name, _, _, _)| (name.chars().count() as f64 * style.size * 0.5 + 16.).max(28.))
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
        for ((name, fill, stroke, series), width) in entries.iter().zip(widths) {
            if !series.is_some_and(|s| {
                s.pictures.draw(
                    &mut out,
                    None,
                    [x + 2.5, y + style.size * 0.3 + 2.5],
                    Some(5.),
                )
            }) {
                rectangle(
                    &mut out,
                    Rect {
                        x,
                        y: y + style.size * 0.3,
                        width: 5.,
                        height: 5.,
                    },
                    fill.clone(),
                    None,
                );
            }
            if stroke.is_some() {
                polyline(
                    &mut out,
                    vec![[x, y + style.size * 0.6], [x + 6., y + style.size * 0.6]],
                    None,
                    stroke.clone(),
                    false,
                );
            }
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
    ctx.issue("pptx_chart_layout", "Native chart data and settings are retained; the Typst preview's automatic label placement and styling may differ from Office.");
    Ok(out)
}

fn cache(node: Node<'_, '_>) -> Result<Vec<Option<String>>> {
    let data = if node.has_tag_name((content::C15, "dlblRangeCache")) {
        Some(node)
    } else {
        ["numCache", "strCache", "numLit", "strLit"]
            .iter()
            .find_map(|name| descendant(node, name))
            .or_else(|| {
                child(node, "multiLvlStrRef")
                    .and_then(|n| child(n, "multiLvlStrCache"))
                    .and_then(|n| child(n, "lvl"))
            })
    };
    let Some(data) = data else {
        return Ok(child(node, "v")
            .and_then(|n| n.text())
            .map(|s| vec![Some(content::xstring(s))])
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
        out[index] = child(p, "v").and_then(|n| n.text()).map(|s| {
            if matches!(data.tag_name().name(), "numCache" | "numLit") {
                s.into()
            } else {
                content::xstring(s)
            }
        });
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
fn chart_percent(n: Node<'_, '_>, name: &str, default: f64) -> f64 {
    child(n, name)
        .and_then(|n| n.attribute("val"))
        .and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}
fn flag(n: Node<'_, '_>, name: &str, default: bool) -> bool {
    child(n, name)
        .map(|n| boolean(n, "val", true))
        .unwrap_or(default)
}
fn xy_plot(n: Node<'_, '_>) -> bool {
    matches!(n.tag_name().name(), "scatterChart" | "bubbleChart")
}
fn fill(ctx: &Context<'_>, n: Node<'_, '_>) -> Option<Brush> {
    child(n, "spPr").and_then(|n| ctx.theme.brush(n, None))
}
fn shape_stroke(ctx: &Context<'_>, n: Node<'_, '_>) -> Option<Stroke> {
    child(n, "spPr")
        .and_then(|n| child(n, "ln"))
        .and_then(|n| ctx.theme.stroke(n, None))
}
fn grid_stroke(ctx: &Context<'_>, axis: Node<'_, '_>) -> Option<Stroke> {
    child(axis, "majorGridlines").map(|n| shape_stroke(ctx, n).unwrap_or_else(default_grid_stroke))
}
fn default_grid_stroke() -> Stroke {
    line_style(
        Brush::Solid {
            color: [217, 217, 217, 255],
        },
        0.75,
    )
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

fn draw_x_axis(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    node: Node<'_, '_>,
    scale: &axis::Scale,
    area: Rect,
    base: &TextStyle,
) -> Result<()> {
    let style = text_style(ctx, node, base)?;
    let grid = grid_stroke(ctx, node);
    for &v in &scale.ticks {
        let x = area.x + scale.fraction(v) * area.width;
        if let Some(stroke) = &grid {
            polyline(
                out,
                vec![[x, area.y], [x, area.bottom()]],
                None,
                Some(stroke.clone()),
                false,
            );
        }
        if val(node, "tickLblPos", "nextTo") != "none" {
            label(
                out,
                &ctx.source,
                Rect {
                    x: x - 25.,
                    y: if val(node, "axPos", "b") == "t" {
                        area.y - 22.
                    } else {
                        area.bottom() + 4.
                    },
                    width: 50.,
                    height: 18.,
                },
                &numeric(v, false),
                &style,
                "ctr",
            );
        }
    }
    if let Some(stroke) = shape_stroke(ctx, node) {
        let y = if val(node, "axPos", "b") == "t" {
            area.y
        } else {
            area.bottom()
        };
        polyline(
            out,
            vec![[area.x, y], [area.right(), y]],
            None,
            Some(stroke),
            false,
        );
    }
    Ok(())
}

fn draw_series_path(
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

fn clip_segment(a: [f64; 2], b: [f64; 2], r: Rect) -> Option<[[f64; 2]; 2]> {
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

fn clip_polygon(mut points: Vec<[f64; 2]>, r: Rect) -> Vec<[f64; 2]> {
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
fn text_style(ctx: &mut Context<'_>, n: Node<'_, '_>, base: &TextStyle) -> Result<TextStyle> {
    if let Some(tx) = child(n, "tx")
        .and_then(|tx| child(tx, "rich"))
        .or_else(|| child(n, "txPr"))
    {
        // Keep inherited run properties available until the label's final
        // size is known, including explicit kerning thresholds from the chart.
        let mut defaults: Vec<_> = n
            .ancestors()
            .skip(1)
            .filter_map(|n| child(n, "txPr"))
            .filter_map(|tx| child(tx, "p"))
            .filter_map(|p| child(p, "pPr"))
            .collect();
        defaults.reverse();
        Ok(text::paragraphs(ctx, tx, &defaults, Some(base.clone()))?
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
fn axis_data(
    s: &Series<'_>,
    x_values: bool,
    direction_x: bool,
    logarithmic: bool,
) -> Result<Vec<f64>> {
    let data = if x_values { &s.x_values } else { &s.values };
    let mut values = Vec::new();
    for (i, value) in data.iter().enumerate() {
        let Some(value) = *value else {
            continue;
        };
        if x_values && s.values.get(i).copied().flatten().is_none() {
            continue;
        }
        ensure!(
            !logarithmic || value > 0.,
            "non-positive values on a logarithmic chart axis are unsupported"
        );
        values.push(value);
        for errors in &s.errors {
            if errors.x == direction_x {
                values.extend(
                    errors
                        .range(i, value)
                        .into_iter()
                        .filter(|v| !logarithmic || *v > 0.),
                );
            }
        }
    }
    values.extend(
        s.trendlines
            .iter()
            .flat_map(|t| &t.points)
            .flatten()
            .map(|p| p[usize::from(!x_values)])
            .filter(|v| !logarithmic || *v > 0.),
    );
    Ok(values)
}

fn logarithmic_values(kind: Node<'_, '_>, series: &[Series<'_>]) -> Result<Vec<f64>> {
    let grouping = val(kind, "grouping", "standard");
    let horizontal = matches!(kind.tag_name().name(), "barChart" | "bar3DChart")
        && val(kind, "barDir", "col") == "bar";
    let mut values = Vec::new();
    if matches!(grouping, "stacked" | "percentStacked") {
        let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
        for i in 0..n {
            let divisor = if grouping == "percentStacked" {
                series
                    .iter()
                    .filter_map(|s| s.values.get(i).copied().flatten())
                    .sum::<f64>()
            } else {
                1.
            };
            let mut sum = 0.;
            for s in series {
                if let Some(v) = s.values.get(i).copied().flatten() {
                    ensure!(
                        v > 0. && divisor > 0. && divisor.is_finite(),
                        "logarithmic chart axes require positive data"
                    );
                    sum += v / divisor;
                    ensure!(sum.is_finite(), "logarithmic stack exceeds numeric range");
                    values.push(sum);
                    for errors in &s.errors {
                        if errors.x == horizontal {
                            values.extend(
                                errors
                                    .range_scaled(i, sum, 1. / divisor)
                                    .into_iter()
                                    .filter(|v| *v > 0.),
                            );
                        }
                    }
                }
            }
        }
    } else {
        for s in series {
            values.extend(axis_data(s, false, horizontal, true)?);
        }
    }
    Ok(values)
}

fn data_range(kind: Node<'_, '_>, series: &[Series<'_>]) -> (f64, f64) {
    let grouping = val(kind, "grouping", "standard");
    let stacked = matches!(grouping, "stacked" | "percentStacked");
    let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for point in series
        .iter()
        .flat_map(|s| &s.trendlines)
        .flat_map(|t| &t.points)
        .flatten()
    {
        low = low.min(point[1]);
        high = high.max(point[1]);
    }
    for i in 0..n {
        let (mut positive, mut negative) = (0.0_f64, 0.0_f64);
        for s in series {
            let Some(v) = s.values.get(i).copied().flatten() else {
                continue;
            };
            let top = if stacked {
                if v >= 0. {
                    positive += v;
                    positive
                } else {
                    negative += v;
                    negative
                }
            } else {
                v
            };
            high = high.max(top);
            low = low.min(top);
            let horizontal =
                kind.tag_name().name() == "barChart" && val(kind, "barDir", "col") == "bar";
            for errors in &s.errors {
                if errors.x == horizontal {
                    let [a, b] = errors.range(i, top);
                    low = low.min(a);
                    high = high.max(b);
                }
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
#[allow(clippy::too_many_arguments)]
fn draw_pie(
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
fn draw_radar(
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

fn format_category(value: f64, format: &str, date1904: bool) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let format = format.to_ascii_lowercase();
    if matches!(
        format.as_str(),
        "m/d/yyyy"
            | "mm/dd/yyyy"
            | "yyyy-mm-dd"
            | "yyyy/m/d"
            | "d/m/yyyy"
            | "dd/mm/yyyy"
            | "m/d/yy"
            | "mm/dd/yy"
            | "mm-dd-yy"
            | "d-mmm"
            | "d-mmm-yy"
            | "mmm-yy"
            | "mmm"
            | "mmmm"
            | "yyyy"
            | "m/d"
            | "mm/dd"
            | "mm-dd"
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
        let month_name = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ][month - 1];
        return match format.as_str() {
            "m/d/yy" => format!("{month}/{date}/{:02}", year % 100),
            "mm/dd/yy" => format!("{month:02}/{date:02}/{:02}", year % 100),
            "mm-dd-yy" => format!("{month:02}-{date:02}-{:02}", year % 100),
            "m/d" => format!("{month}/{date}"),
            "mm/dd" => format!("{month:02}/{date:02}"),
            "mm-dd" => format!("{month:02}-{date:02}"),
            "d-mmm" => format!("{date}-{}", &month_name[..3]),
            "d-mmm-yy" => format!("{date}-{}-{:02}", &month_name[..3], year % 100),
            "mmm-yy" => format!("{}-{:02}", &month_name[..3], year % 100),
            "mmm" => month_name[..3].into(),
            "mmmm" => month_name.into(),
            "yyyy" => year.to_string(),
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
