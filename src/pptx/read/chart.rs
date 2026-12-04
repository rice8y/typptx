//! Cached chart data becomes editable vector marks and text. Workbooks are not
//! executed; uncached values and chart types we cannot interpret stay diagnosed.
use super::{
    Context, geometry,
    package::{boolean, child, children, descendant, number, parse, rel_id, supported_element},
    text,
};
use crate::ir::{
    Brush, Chart, ChartData, ChartPart, ChartRelationship, ChartSource, ChartValues, Element,
    ObjectGroup, Paragraph, PathCommand, Rect, Run, Stroke, TextBlock, TextStyle, VectorShape,
};
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;
use std::collections::BTreeMap;

use axis::draw_x_axis;
use data::{cache, chart_percent, flag, format_category, nice_step, numeric, val, value, xy_plot};
use drawing::{
    clip_polygon, clip_segment, data_label, draw_series_path, label, marker, polyline, rectangle,
};
use model::Series;
use polar::{draw_pie, draw_radar};
use ranges::{axis_data, data_range, logarithmic_values};
use style::{
    default_grid_stroke, fill, grid_stroke, line_style, palette, point_fill, shape_stroke,
    text_style,
};
pub(super) use workbook::update as update_workbook;

mod axis;
mod bubble;
mod cartesian;
mod category;
mod content;
mod data;
mod date_axis;
mod drawing;
mod error_bars;
mod extended;
mod layout;
mod legend;
mod model;
mod native;
mod of_pie;
mod picture_marker;
mod plots;
mod polar;
mod ranges;
mod spline;
mod stock;
mod style;
mod three_d;
mod trendline;
mod workbook;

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
    let data = model::Chart::read(ctx, root)?;
    let mut out = Vec::new();
    if let Some(p) = child(root, "spPr") {
        rectangle(
            &mut out,
            bounds,
            ctx.theme.brush(p, None),
            child(p, "ln").and_then(|n| ctx.theme.stroke(n, None)),
        );
    }
    if data.series_count == 0 {
        return Ok(out);
    }

    let layout = layout::draw(ctx, &mut out, root, &data, bounds)?;
    plots::draw(ctx, &mut out, &data, &layout)?;
    legend::draw(ctx, &mut out, &data, &layout)?;
    ctx.issue("pptx_chart_layout", "Native chart data and settings are retained; the Typst preview's automatic label placement and styling may differ from Office.");
    Ok(out)
}
