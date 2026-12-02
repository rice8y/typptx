use super::{Context, package::*, text};
use crate::ir::*;
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;

pub(super) fn read(ctx: &mut Context<'_>, node: Node<'_, '_>, bounds: Rect) -> Result<Table> {
    let grid = child(node, "tblGrid").context("table has no column grid")?;
    let columns: Vec<_> = children(grid, "gridCol")
        .map(|n| coordinate(n, "w", 0.))
        .collect();
    let rows: Vec<_> = children(node, "tr").collect();
    ensure!(
        !columns.is_empty() && !rows.is_empty() && columns.len() * rows.len() <= 100_000,
        "invalid or excessive table dimensions"
    );
    let heights: Vec<_> = rows.iter().map(|n| coordinate(*n, "h", 0.)).collect();
    ensure!(
        columns.iter().chain(&heights).all(|v| *v > 0.),
        "table tracks must be positive"
    );
    let width: f64 = columns.iter().sum();
    let height: f64 = heights.iter().sum();
    // Grid tracks carry the actual table dimensions. Some exporters leave
    // stale graphic-frame extents; scaling the tracks to those extents can
    // shrink an entire slide-sized table into a small corner.
    let bounds = Rect {
        width,
        height,
        ..bounds
    };
    let mut table = Table {
        source_id: ctx.source.clone(),
        bounds,
        column_widths: columns,
        row_heights: heights,
        cells: Vec::new(),
        horizontal_borders: vec![vec![None; children(grid, "gridCol").count()]; rows.len() + 1],
        vertical_borders: vec![vec![None; children(grid, "gridCol").count() + 1]; rows.len()],
    };
    let columns = table.column_widths.len();
    let props = child(node, "tblPr");
    let rtl = props.is_some_and(|p| boolean(p, "rtl", false));
    if rtl {
        table.column_widths.reverse();
    }
    if let Some(props) = props {
        ctx.check_property_effects(&[props]);
    }
    let style_id = props
        .and_then(|p| child(p, "tableStyleId"))
        .and_then(|n| n.text());
    let styles_xml = ctx.table_styles.to_owned();
    let styles_doc = if styles_xml.is_empty() {
        None
    } else {
        Some(parse(&styles_xml)?)
    };
    let style = style_id.and_then(|id| {
        styles_doc.as_ref().and_then(|doc| {
            children(doc.root_element(), "tblStyle").find(|n| n.attribute("styleId") == Some(id))
        })
    });
    if style_id.is_some() && style.is_none() {
        ctx.issue("pptx_table_style","The table's built-in style is not embedded. Direct cell formatting is retained; theme-only table formatting may differ.");
    }
    let mut covered = vec![vec![false; columns]; rows.len()];
    for (r, row) in rows.iter().enumerate() {
        let cells: Vec<_> = children(*row, "tc").collect();
        ensure!(
            cells.len() == columns,
            "table row does not match the column grid"
        );
        for (c, cell) in cells.iter().enumerate() {
            let continuation = boolean(*cell, "hMerge", false) || boolean(*cell, "vMerge", false);
            let rs = if continuation {
                1
            } else {
                number(*cell, "rowSpan", 1.) as usize
            };
            let cs = if continuation {
                1
            } else {
                number(*cell, "gridSpan", 1.) as usize
            };
            ensure!(
                rs > 0 && cs > 0 && r + rs <= rows.len() && c + cs <= columns,
                "table merge is outside the grid"
            );
            let mut style_layers = Vec::new();
            if let Some(style) = style {
                if let Some(n) = child(style, "wholeTbl") {
                    style_layers.push(n);
                }
                if let Some(props) = props {
                    for (enabled, index, a, b) in [
                        (
                            boolean(props, "bandRow", false),
                            r.saturating_sub(usize::from(boolean(props, "firstRow", false))),
                            "band1H",
                            "band2H",
                        ),
                        (
                            boolean(props, "bandCol", false),
                            c.saturating_sub(usize::from(boolean(props, "firstCol", false))),
                            "band1V",
                            "band2V",
                        ),
                    ] {
                        if enabled && let Some(n) = child(style, if index % 2 == 0 { a } else { b })
                        {
                            style_layers.push(n);
                        }
                    }
                    for (flag, condition) in [
                        ("firstCol", c == 0),
                        ("lastCol", c + cs == columns),
                        ("firstRow", r == 0),
                        ("lastRow", r + rs == rows.len()),
                    ] {
                        if condition
                            && boolean(props, flag, false)
                            && let Some(n) = child(style, flag)
                        {
                            style_layers.push(n);
                        }
                    }
                    for (corner, condition) in [
                        ("nwCell", r == 0 && c == 0),
                        ("neCell", r == 0 && c + cs == columns),
                        ("swCell", r + rs == rows.len() && c == 0),
                        ("seCell", r + rs == rows.len() && c + cs == columns),
                    ] {
                        if condition && let Some(n) = child(style, corner) {
                            style_layers.push(n);
                        }
                    }
                }
            }
            let mut fill = None;
            let mut effect_layers: Vec<_> = style_layers
                .iter()
                .filter_map(|n| child(*n, "tcStyle"))
                .collect();
            effect_layers.extend(child(*cell, "tcPr"));
            ctx.check_property_effects(&effect_layers);
            let mut base = text::base_style(ctx);
            let mut borders: [Option<Option<Stroke>>; 4] = [None, None, None, None];
            for layer in style_layers {
                if let Some(tx) = child(layer, "tcTxStyle") {
                    if tx.attribute("b").is_some() {
                        base.bold = boolean(tx, "b", false);
                    }
                    if tx.attribute("i").is_some() {
                        base.italic = boolean(tx, "i", false);
                    }
                    if let Some(font) = child(tx, "fontRef") {
                        base.font = if font.attribute("idx") == Some("major") {
                            ctx.theme.major.clone()
                        } else {
                            ctx.theme.minor.clone()
                        };
                    }
                    if let Some(color) = ctx.theme.color(tx, None) {
                        base.color = color;
                    }
                }
                if let Some(style) = child(layer, "tcStyle") {
                    if let Some(f) = child(style, "fill") {
                        ctx.check_gradient(f);
                        fill = ctx.theme.brush(f, None);
                    } else if let Some(f) = child(style, "fillRef") {
                        fill = ctx.style_brush(f);
                    }
                    if let Some(bdr) = child(style, "tcBdr") {
                        for (i, name) in ["top", "right", "bottom", "left"].iter().enumerate() {
                            if let Some(n) = child(bdr, name) {
                                borders[i] = Some(border(ctx, n));
                            }
                        }
                    }
                }
            }
            let properties = child(*cell, "tcPr");
            let mut inset = [3.6, 7.2, 3.6, 7.2];
            let mut vertical_alignment = "t".to_string();
            let mut vertical = None;
            if let Some(p) = properties {
                if p.children()
                    .any(|n| matches!(n.tag_name().name(), "solidFill" | "gradFill" | "noFill"))
                {
                    ctx.check_gradient(p);
                    fill = ctx.theme.brush(p, None);
                }
                if p.children()
                    .any(|n| matches!(n.tag_name().name(), "blipFill" | "pattFill"))
                {
                    ctx.issue("unsupported_pptx_table", "Unsupported table cell fill");
                }
                for (i, key) in ["marT", "marR", "marB", "marL"].iter().enumerate() {
                    if p.attribute(*key).is_some() {
                        inset[i] = coordinate(p, key, 0.);
                    }
                }
                if let Some(anchor) = p.attribute("anchor") {
                    vertical_alignment = anchor.into();
                }
                for (i, key) in ["lnT", "lnR", "lnB", "lnL"].iter().enumerate() {
                    if let Some(n) = child(p, key) {
                        borders[i] = Some(ctx.theme.stroke(n, None));
                    }
                }
                match p.attribute("vert") {
                    Some("vert" | "vert270") => vertical = p.attribute("vert").map(str::to_owned),
                    None | Some("horz") => {}
                    Some(value) => ctx.issue(
                        "unsupported_pptx_table",
                        format!("Unsupported table-cell text orientation: {value}"),
                    ),
                }
            }
            // IR tracks are always physical, from left to right. DrawingML
            // stores RTL cells in the opposite order; cell margins and named
            // left/right borders still refer to their physical sides.
            let column = if rtl { columns - c - cs } else { c };
            for col in column..column + cs {
                if let Some(b) = &borders[0] {
                    table.horizontal_borders[r][col] = b.clone();
                }
                if let Some(b) = &borders[2] {
                    table.horizontal_borders[r + rs][col] = b.clone();
                }
            }
            for row in r..r + rs {
                if let Some(b) = &borders[3] {
                    table.vertical_borders[row][column] = b.clone();
                }
                if let Some(b) = &borders[1] {
                    table.vertical_borders[row][column + cs] = b.clone();
                }
            }
            if continuation {
                ensure!(covered[r][c], "orphan table merge continuation");
                continue;
            }
            for row in covered.iter_mut().skip(r).take(rs) {
                for v in row.iter_mut().skip(c).take(cs) {
                    ensure!(!*v, "overlapping table merges");
                    *v = true;
                }
            }
            let body = child(*cell, "txBody");
            let wrap = body
                .and_then(|b| child(b, "bodyPr"))
                .is_none_or(|p| p.attribute("wrap") != Some("none"));
            let paragraphs = body
                .map(|b| text::paragraphs(ctx, b, &[], Some(base)))
                .transpose()?
                .unwrap_or_default();
            // DrawingML tr@h is a minimum. Even an empty paragraph occupies
            // one font line in Office (Typst's empty text has zero height).
            if rs == 1
                && paragraphs
                    .iter()
                    .all(|p| p.runs.iter().all(|r| r.text.is_empty() && r.math.is_none()))
            {
                let minimum = inset[0]
                    + inset[2]
                    + paragraphs
                        .iter()
                        .map(|p| p.line_spacing + p.space_before + p.space_after)
                        .sum::<f64>();
                table.row_heights[r] = table.row_heights[r].max(minimum);
            }
            table.cells.push(TableCell {
                vertical,
                wrap,
                row: r,
                column,
                row_span: rs,
                column_span: cs,
                paragraphs,
                inset,
                text_inset: inset,
                fill,
                vertical_alignment,
            });
        }
    }
    table.bounds.height = table.row_heights.iter().sum();
    Ok(table)
}
fn border(ctx: &Context<'_>, node: Node<'_, '_>) -> Option<Stroke> {
    if let Some(line) = child(node, "ln") {
        ctx.theme.stroke(line, None)
    } else {
        child(node, "lnRef").and_then(|n| ctx.theme.style_stroke(n))
    }
}
