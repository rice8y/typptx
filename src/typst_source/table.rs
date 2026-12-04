use super::{Writer, brush, number, stroke};
use crate::ir::Table;
use anyhow::Result;

impl Writer {
    pub(super) fn table(&mut self, table: &Table) -> Result<String> {
        self.table_layout(table, false)
    }

    pub(super) fn flow_table(&mut self, table: &Table) -> Result<String> {
        self.table_layout(table, true)
    }

    fn table_layout(&mut self, table: &Table, reflow: bool) -> Result<String> {
        let tracks = |values: &[f64]| {
            values
                .iter()
                .map(|v| format!("{}pt,", number(*v)))
                .collect::<String>()
        };
        let mut entries = Vec::new();
        // Cells share a table style. Inferring a new base for every cell erases
        // code fonts, smaller labels and relative sizes between columns.
        let table_style = super::reflow::base_style(table.cells.iter().flat_map(|c| &c.paragraphs));
        for cell in &table.cells {
            let mut content = if reflow && let Some(base) = table_style {
                self.flow_paragraphs_with_base(&cell.paragraphs, "table", base)?
            } else {
                self.paragraphs(&cell.paragraphs, 1., cell.wrap)?
            };
            let vertical = match cell.vertical_alignment.as_str() {
                "ctr" => "horizon",
                "b" => "bottom",
                _ => "top",
            };
            let fill = cell.fill.as_ref().map_or("none".into(), brush);
            let [top, right, bottom, left] = cell.text_inset;
            if let Some(orientation) = &cell.vertical {
                let width = table.column_widths[cell.column..cell.column + cell.column_span]
                    .iter()
                    .sum::<f64>()
                    - left
                    - right;
                let height = table.row_heights[cell.row..cell.row + cell.row_span]
                    .iter()
                    .sum::<f64>()
                    - top
                    - bottom;
                let angle = if orientation == "vert270" { -90 } else { 90 };
                // Lay out against the physical height, then rotate a complete
                // frame. Typst keeps the table cell and its text editable.
                content = format!(
                    "#rotate({angle}deg, reflow: true)[#block(width: {}pt, height: {}pt, breakable: false)[#align({vertical})[{content}]]]",
                    number(height.max(0.01)),
                    number(width.max(0.01))
                );
            }
            let inset = if reflow {
                let size = table_style.map_or(20., |s| s.size).max(1.);
                format!(
                    "if pptx-cell-inset == auto {{ (top: pptx-table-size * {}, right: pptx-table-size * {}, bottom: pptx-table-size * {}, left: pptx-table-size * {}) }} else {{ pptx-cell-inset }}",
                    number(top / size),
                    number(right / size),
                    number(bottom / size),
                    number(left / size),
                )
            } else {
                format!(
                    "(top: {}pt, right: {}pt, bottom: {}pt, left: {}pt)",
                    number(top),
                    number(right),
                    number(bottom),
                    number(left)
                )
            };
            entries.push(format!("table.cell(x: {}, y: {}, colspan: {}, rowspan: {}, fill: {fill}, align: left + {vertical}, inset: {inset})[{content}]",
                cell.column,cell.row,cell.column_span,cell.row_span));
        }
        for (r, row) in table.horizontal_borders.iter().enumerate() {
            for (c, line) in row.iter().enumerate() {
                if let Some(line) = line {
                    entries.push(format!(
                        "table.hline(y: {r}, start: {c}, end: {}, stroke: {})",
                        c + 1,
                        stroke(line)
                    ));
                }
            }
        }
        for (r, row) in table.vertical_borders.iter().enumerate() {
            for (c, line) in row.iter().enumerate() {
                if let Some(line) = line {
                    entries.push(format!(
                        "table.vline(x: {c}, start: {r}, end: {}, stroke: {})",
                        r + 1,
                        stroke(line)
                    ));
                }
            }
        }
        let columns = if reflow {
            let total = table.column_widths.iter().sum::<f64>().max(0.01);
            table
                .column_widths
                .iter()
                .map(|w| format!("{}fr,", number(w / total)))
                .collect()
        } else {
            tracks(&table.column_widths)
        };
        let rows = if reflow {
            "auto,".repeat(table.row_heights.len())
        } else {
            tracks(&table.row_heights)
        };
        Ok(format!(
            "#table(columns: ({}), rows: ({}), stroke: none, inset: 0pt,\n  {}\n)",
            columns,
            rows,
            entries.join(",\n  ")
        ))
    }
}
