//! Office 2016 charts have their own data model, independent of legacy c:ser.
//! All marks are emitted as editable paths and text, without cached previews.
use super::*;

mod cartesian;
mod hierarchy;
pub(super) const NS: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

struct Data<'a> {
    node: Node<'a, 'a>,
    index: usize,
    name: String,
    values: Vec<Option<f64>>,
    // ChartEx string levels are ordered from outermost to innermost.
    categories: Vec<Vec<String>>,
    fill: Brush,
}
impl Data<'_> {
    fn category(&self, i: usize) -> String {
        self.categories
            .iter()
            .filter_map(|v| v.get(i))
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" / ")
    }
    fn paint(&self, ctx: &Context<'_>, i: usize, default: Brush) -> Brush {
        children(self.node, "dataPt")
            .find(|n| number(*n, "idx", -1.) == i as f64)
            .and_then(|n| fill(ctx, n))
            .unwrap_or(default)
    }
    fn layout(&self) -> Option<Node<'_, '_>> {
        child(self.node, "layoutPr")
    }
    fn visible(&self, key: &str, default: bool) -> bool {
        self.layout()
            .and_then(|n| child(n, "visibility"))
            .map_or(default, |n| boolean(n, key, default))
    }
}
fn boolean(n: Node<'_, '_>, name: &str, default: bool) -> bool {
    n.attribute(name)
        .map_or(default, |v| matches!(v, "1" | "true" | "on"))
}
fn attr(n: Option<Node<'_, '_>>, key: &str) -> Option<f64> {
    n.and_then(|n| n.attribute(key))
        .and_then(|s| s.parse().ok())
        .filter(|v: &f64| v.is_finite())
}
fn string(n: Node<'_, '_>) -> String {
    if let Some(tx) = child(n, "tx") {
        if let Some(v) = child(tx, "txData").and_then(|n| child(n, "v")) {
            return content::xstring(v.text().unwrap_or(""));
        }
        return tx
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "t")
            .filter_map(|n| n.text())
            .map(content::xstring)
            .collect();
    }
    String::new()
}
fn points(level: Node<'_, '_>) -> Result<Vec<Option<String>>> {
    let count = number(level, "ptCount", 0.);
    ensure!(
        (0.0..=100_000.).contains(&count) && count.fract() == 0.,
        "invalid ChartEx point count"
    );
    let mut result = vec![None; count as usize];
    for p in children(level, "pt") {
        let i = number(p, "idx", -1.);
        ensure!(
            i >= 0. && i < count && i.fract() == 0.,
            "invalid ChartEx point index"
        );
        ensure!(
            result[i as usize].is_none(),
            "duplicate ChartEx point index"
        );
        result[i as usize] = Some(content::xstring(p.text().unwrap_or("")));
    }
    Ok(result)
}

pub(super) fn read(
    ctx: &mut Context<'_>,
    root: Node<'_, '_>,
    bounds: Rect,
) -> Result<Vec<Element>> {
    let data = child(root, "chartData").context("ChartEx has no chart data")?;
    let chart = child(root, "chart").context("ChartEx has no chart")?;
    let plot = child(chart, "plotArea").context("ChartEx has no plot")?;
    let region = child(plot, "plotAreaRegion").context("ChartEx has no plot region")?;
    let mut series = Vec::new();
    for (index, n) in children(region, "series").enumerate() {
        if boolean(n, "hidden", false) || n.attribute("layoutId") == Some("paretoLine") {
            continue;
        }
        let id = child(n, "dataId")
            .and_then(|n| n.attribute("val"))
            .context("ChartEx series has no data ID")?;
        let d = children(data, "data")
            .find(|d| d.attribute("id") == Some(id))
            .context("ChartEx data ID is missing")?;
        let dim = children(d, "numDim")
            .find(|n| n.attribute("type") == Some("val"))
            .context("ChartEx has no value dimension")?;
        let level = child(dim, "lvl").context("ChartEx values have no stored data")?;
        ensure!(
            children(dim, "lvl").count() == 1,
            "multiple numeric ChartEx levels require a distinct series for each level"
        );
        let values = points(level)?
            .into_iter()
            .map(|v| {
                v.filter(|s| !s.is_empty())
                    .map(|s| s.parse::<f64>())
                    .transpose()
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;
        ensure!(
            !values.is_empty() && values.iter().flatten().all(|v| v.is_finite()),
            "invalid ChartEx values"
        );
        let categories = children(d, "strDim")
            .chain(children(d, "numDim"))
            .find(|n| n.attribute("type") == Some("cat"))
            .map(|dim| {
                children(dim, "lvl")
                    .map(|l| {
                        points(l).map(|v| v.into_iter().map(Option::unwrap_or_default).collect())
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        ensure!(
            categories.len() <= 32,
            "ChartEx hierarchy exceeds 32 levels"
        );
        series.push(Data {
            node: n,
            index,
            name: string(n),
            values,
            categories,
            fill: fill(ctx, n).unwrap_or_else(|| palette(ctx, index)),
        });
    }
    ensure!(!series.is_empty(), "ChartEx has no visible series");
    let layout = series[0].node.attribute("layoutId").unwrap_or("");
    ensure!(
        series
            .iter()
            .all(|s| s.node.attribute("layoutId") == Some(layout)),
        "incompatible ChartEx series layouts"
    );
    ensure!(
        matches!(
            layout,
            "clusteredColumn" | "boxWhisker" | "waterfall" | "funnel" | "treemap" | "sunburst"
        ),
        "unsupported ChartEx layout: {layout}"
    );
    let mut out = Vec::new();
    rectangle(&mut out, bounds, fill(ctx, root), shape_stroke(ctx, root));
    let mut base = text::base_style(ctx);
    base.size = 10.;
    base.kerning = false;
    base.color = [89, 89, 89, 255];
    base = text_style(ctx, root, &base)?;
    let title = child(chart, "title");
    let legend = child(chart, "legend");
    let cart = matches!(layout, "clusteredColumn" | "boxWhisker" | "waterfall");
    let mut area = Rect {
        x: bounds.x + if cart { 42. } else { 10. },
        y: bounds.y + 10. + if title.is_some() { 28. } else { 0. },
        width: bounds.width - if cart { 58. } else { 20. },
        height: bounds.height
            - 20.
            - if title.is_some() { 28. } else { 0. }
            - if cart { 30. } else { 0. },
    };
    let pos = legend.and_then(|n| n.attribute("pos")).unwrap_or("r");
    if legend.is_some_and(|n| !boolean(n, "overlay", false)) {
        if matches!(pos, "r" | "l") {
            area.width -= 100.;
            if pos == "l" {
                area.x += 100.;
            }
        } else {
            area.height -= 28.;
            if pos == "t" {
                area.y += 28.;
            }
        }
    }
    ensure!(
        area.width > 0. && area.height > 0.,
        "ChartEx plot is too small"
    );
    rectangle(&mut out, area, fill(ctx, plot), shape_stroke(ctx, plot));
    if let Some(t) = title {
        let mut st = text_style(ctx, t, &base)?;
        st.size = st.size.max(14.);
        label(
            &mut out,
            &ctx.source,
            Rect {
                x: bounds.x + 5.,
                y: bounds.y + 4.,
                width: bounds.width - 10.,
                height: 26.,
            },
            &string(t),
            &st,
            "ctr",
        );
    }
    match layout {
        "clusteredColumn" | "boxWhisker" | "waterfall" => {
            cartesian::draw(ctx, &mut out, plot, region, &series, area, &base)?
        }
        "funnel" => funnel(ctx, &mut out, &series, area, &base)?,
        _ => hierarchy::draw(ctx, &mut out, &series, area, &base, layout == "sunburst")?,
    }
    if let Some(l) = legend {
        let st = text_style(ctx, l, &base)?;
        let entries: Vec<(String, Brush)> = if layout == "waterfall" {
            vec![
                ("Increase".into(), palette(ctx, 0)),
                ("Decrease".into(), palette(ctx, 1)),
                ("Total".into(), palette(ctx, 2)),
            ]
        } else if matches!(layout, "treemap" | "sunburst" | "funnel") {
            let s = &series[0];
            let mut seen = std::collections::BTreeSet::new();
            (0..s.values.len())
                .filter_map(|i| {
                    let name = s
                        .categories
                        .first()
                        .and_then(|l| l.get(i))
                        .cloned()
                        .unwrap_or_else(|| (i + 1).to_string());
                    let color = if layout == "funnel" {
                        s.fill.clone()
                    } else {
                        palette(ctx, seen.len())
                    };
                    seen.insert(name.clone())
                        .then(|| (name, s.paint(ctx, i, color)))
                })
                .collect()
        } else {
            series
                .iter()
                .map(|s| (s.name.clone(), s.fill.clone()))
                .collect()
        };
        let vertical = matches!(pos, "l" | "r");
        let count = entries.len().max(1);
        for (i, (name, paint)) in entries.into_iter().enumerate() {
            let x = if pos == "l" {
                bounds.x + 6.
            } else if pos == "r" {
                area.right() + 12.
            } else {
                bounds.x + i as f64 * bounds.width / count as f64 + 8.
            };
            let y = if vertical {
                area.y + i as f64 * 18.
            } else if pos == "t" {
                area.y - 24.
            } else {
                bounds.bottom() - 23.
            };
            rectangle(
                &mut out,
                Rect {
                    x,
                    y: y + 3.,
                    width: 9.,
                    height: 9.,
                },
                Some(paint),
                None,
            );
            label(
                &mut out,
                &ctx.source,
                Rect {
                    x: x + 13.,
                    y,
                    width: if vertical {
                        82.
                    } else {
                        bounds.width / count as f64 - 18.
                    },
                    height: 18.,
                },
                &name,
                &st,
                "l",
            );
        }
    }
    ctx.issue("pptx_chart_layout","Native ChartEx data and settings are retained; automatic layout and styling in the Typst preview are approximated");
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn data_label(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    s: &Data<'_>,
    i: usize,
    value: f64,
    bounds: Rect,
    base: &TextStyle,
    default: bool,
) -> Result<()> {
    let labels = child(s.node, "dataLabels");
    if labels
        .is_some_and(|n| children(n, "dataLabelHidden").any(|p| number(p, "idx", -1.) == i as f64))
    {
        return Ok(());
    }
    let point =
        labels.and_then(|n| children(n, "dataLabel").find(|p| number(*p, "idx", -1.) == i as f64));
    let on = |key: &str, default: bool| {
        point
            .and_then(|p| child(p, "visibility"))
            .and_then(|p| p.attribute(key))
            .or_else(|| {
                labels
                    .and_then(|p| child(p, "visibility"))
                    .and_then(|p| p.attribute(key))
            })
            .map_or(default, |v| matches!(v, "1" | "true"))
    };
    let mut text = Vec::new();
    if on("seriesName", false) {
        text.push(s.name.clone());
    }
    if on("categoryName", default) {
        text.push(s.category(i));
    }
    if on("value", labels.is_some() && !default) {
        text.push(numeric(value, false));
    }
    let mut style = base.clone();
    for n in [labels, point].into_iter().flatten() {
        style = text_style(ctx, n, &style)?;
    }
    let separator = point
        .or(labels)
        .and_then(|n| child(n, "separator"))
        .and_then(|n| n.text())
        .unwrap_or("\n");
    label(
        out,
        &ctx.source,
        bounds,
        &text.join(separator),
        &style,
        "ctr",
    );
    Ok(())
}
fn funnel(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    series: &[Data<'_>],
    area: Rect,
    base: &TextStyle,
) -> Result<()> {
    ensure!(series.len() == 1, "funnel requires one series");
    let s = &series[0];
    let max = s.values.iter().flatten().copied().fold(0., f64::max);
    ensure!(
        max > 0. && s.values.iter().flatten().all(|v| *v >= 0.),
        "funnel requires nonnegative values"
    );
    let step = area.height / s.values.len() as f64;
    for (i, v) in s.values.iter().enumerate() {
        if let Some(v) = v {
            let w = area.width * v / max;
            let r = Rect {
                x: area.x + (area.width - w) / 2.,
                y: area.y + i as f64 * step + step * 0.05,
                width: w,
                height: step * 0.9,
            };
            rectangle(
                out,
                r,
                Some(s.paint(ctx, i, s.fill.clone())),
                shape_stroke(ctx, s.node),
            );
            data_label(ctx, out, s, i, *v, r, base, true)?;
        }
    }
    Ok(())
}
