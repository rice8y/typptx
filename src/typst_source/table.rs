use super::{Writer, brush, number, stroke};
use super::{editable::Slots, text::editable_paragraph};
use crate::ir::{Table, TableCell};
use anyhow::Result;

impl Writer {
    pub(super) fn table(&mut self, table: &Table) -> Result<String> {
        self.table_layout(table, false, None)
    }

    pub(super) fn editable_table(
        &mut self,
        table: &Table,
        reflow: bool,
        slots: &mut Slots,
    ) -> Result<String> {
        self.table_layout(table, reflow, Some(slots))
    }

    fn table_layout(
        &mut self,
        table: &Table,
        reflow: bool,
        slots: Option<&mut Slots>,
    ) -> Result<String> {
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
        let mut values = vec![Vec::new(); table.row_heights.len()];
        let cells = slots.as_ref().map(|s| s.next_name("cells"));
        for cell in &table.cells {
            let mut content = if let Some(cells) = &cells {
                let row = values
                    .get_mut(cell.row)
                    .ok_or_else(|| anyhow::anyhow!("cell outside table rows"))?;
                let arg = format!("{cells}.at({}).at({})", cell.row, row.len());
                let (frame, body) = self.editable_cell(cell, &arg, reflow, table_style)?;
                row.push(format!("[{body}]"));
                frame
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
        if let Some(slots) = slots {
            let rows = values
                .iter()
                .map(|r| {
                    if r.is_empty() {
                        "()".into()
                    } else {
                        format!("({},)", r.join(", "))
                    }
                })
                .collect::<Vec<_>>();
            slots.bind("cells", format!("({},)", rows.join(",\n")));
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
    fn editable_cell(
        &mut self,
        cell: &TableCell,
        arg: &str,
        reflow: bool,
        base: Option<&crate::ir::TextStyle>,
    ) -> Result<(String, String)> {
        if reflow && let Some(base) = base {
            let body = self.in_main(|w| w.flow_sequence(&cell.paragraphs, base))?;
            return Ok((self.prose_style("table", base, &format!("#{arg}")), body));
        }
        if let [p] = cell.paragraphs.as_slice()
            && p.bullet.is_none()
            && p.runs
                .iter()
                .any(|r| !r.text.is_empty() || r.math.is_some())
        {
            let (frame, body) = editable_paragraph(p, 1., false, cell.wrap);
            return Ok((
                format!("#for item in pptx-paragraphs({arg}) [{frame}]"),
                body,
            ));
        }
        let body = self.in_main(|w| w.paragraphs(&cell.paragraphs, 1., cell.wrap))?;
        Ok((format!("#{arg}"), body))
    }
}
