//! Plot dispatch and shared Cartesian chart rendering.
use super::{
    BTreeMap, Context, Element, Result, cartesian, draw_pie, layout, model, of_pie, three_d, val,
};

pub(super) fn draw(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    data: &model::Chart<'_>,
    layout: &layout::Layout<'_>,
) -> Result<()> {
    let chart = data.node;
    let plot = data.plot;
    let groups = &data.groups;
    let area = layout.area;
    let base = &layout.base;
    let mut axes = BTreeMap::new();
    for axis in plot
        .children()
        .filter(|n| n.is_element() && n.tag_name().name().ends_with("Ax"))
    {
        axes.insert(val(axis, "axId", ""), axis);
    }
    let mut drawn_axes = std::collections::BTreeSet::new();
    for group in groups {
        let kind = &group.node;
        let series = &group.series;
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
            three_d::draw(ctx, out, chart, plot, *kind, series, area, base)?;
            continue;
        }
        if kind.tag_name().name() == "ofPieChart" {
            of_pie::draw(ctx, out, *kind, &series[0], area, base)?;
            continue;
        }
        if matches!(kind.tag_name().name(), "pieChart" | "doughnutChart") {
            let count = if kind.tag_name().name() == "doughnutChart" {
                series.len()
            } else {
                1
            };
            for (index, s) in series.iter().take(count).enumerate() {
                draw_pie(ctx, out, *kind, s, area, base, [index, count])?;
            }
            continue;
        }
        cartesian::Plot::new(data, layout, *kind, series, &axes)?.draw(
            ctx,
            out,
            &mut drawn_axes,
        )?;
    }

    Ok(())
}
