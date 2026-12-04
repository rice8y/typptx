//! Fill absent chart caches from stored cells in the embedded XLSX. Formulas
//! are never executed, external workbooks are never opened, and an existing
//! chart cache remains authoritative even when workbook cells have changed.
use super::super::package::{Package, Relationships};
use super::*;
use crate::pptx::xml::escape_text as escape;
use std::ops::Range;

use read::{address, is_date_format};
pub(in crate::pptx::read) use write::update;

mod read;
mod write;

const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const STRICT_SHEET: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";

fn cell_node<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| {
        c.is_element()
            && c.tag_name().name() == name
            && matches!(c.tag_name().namespace(), Some(SHEET | STRICT_SHEET))
    })
}

pub(super) fn complete(ctx: &mut Context<'_>, xml: &str, rels: &Relationships) -> Result<String> {
    let doc = parse(xml)?;
    let refs: Vec<_> = doc
        .descendants()
        .filter(|n| {
            n.is_element()
                && content::visible(*n)
                && matches!(
                    n.tag_name().name(),
                    "numRef" | "strRef" | "multiLvlStrRef" | "numDim" | "strDim"
                )
                && supported_element(*n)
                && !n.children().any(|c| {
                    c.is_element()
                        && (c.tag_name().name().ends_with("Cache") || c.tag_name().name() == "lvl")
                })
        })
        .collect();
    if refs.is_empty() {
        return Ok(xml.into());
    }
    let Some(id) = child(doc.root_element(), "externalData")
        .or_else(|| child(doc.root_element(), "chartData").and_then(|n| child(n, "externalData")))
        .and_then(|n| rel_id(n, "id"))
    else {
        return Ok(xml.into());
    };
    let result = (|| -> Result<String> {
        let rel = rels
            .get(id)
            .context("embedded chart workbook relationship is missing")?;
        ensure!(
            !rel.external && (rel.is_type("package") || rel.is_type("oleObject")),
            "chart data requires an embedded XLSX workbook"
        );
        let workbook = Workbook::read(ctx.package.data(&rel.target)?)?;
        let mut edits = Vec::new();
        let chart_date1904 = flag(doc.root_element(), "date1904", false);
        for reference in refs {
            let Some(formula) = child(reference, "f").and_then(|n| n.text()) else {
                continue;
            };
            match workbook.range(formula) {
                Ok((mut cells, columns, rows, format)) => {
                    // The chart epoch (including its default) remains authoritative.
                    // Shift only recovered date cells when the workbook uses the other epoch.
                    let date_format = format.to_ascii_lowercase();
                    if workbook.date1904 != chart_date1904 && is_date_format(&date_format) {
                        let shift = if workbook.date1904 { 1462. } else { -1462. };
                        for value in cells.iter_mut().flatten() {
                            if let Ok(n) = value.parse::<f64>() {
                                *value = (n + shift).to_string();
                            }
                        }
                    }
                    let ns = reference.tag_name().namespace().unwrap_or("");
                    let kind = reference.tag_name().name();
                    if matches!(kind, "numDim" | "strDim") {
                        let by_row =
                            child(reference, "f").and_then(|n| n.attribute("dir")) == Some("row");
                        let (levels, count) = if by_row {
                            (rows, columns)
                        } else {
                            (columns, rows)
                        };
                        ensure!(
                            levels <= 32,
                            "ChartEx workbook dimension has too many levels"
                        );
                        let mut text = String::new();
                        for level in 0..levels {
                            text.push_str(&format!("<w:lvl xmlns:w=\"{ns}\" ptCount=\"{count}\">"));
                            for i in 0..count {
                                let c = if by_row {
                                    &cells[level * columns + i]
                                } else {
                                    &cells[i * columns + level]
                                };
                                if let Some(v) = c.as_deref().filter(|s| {
                                    kind != "numDim" || s.parse::<f64>().is_ok_and(f64::is_finite)
                                }) {
                                    text.push_str(&format!(
                                        "<w:pt idx=\"{i}\">{}</w:pt>",
                                        escape(v)
                                    ));
                                }
                            }
                            text.push_str("</w:lvl>");
                        }
                        let end = reference.range().end;
                        let offset = xml[..end]
                            .rfind("</")
                            .context("unclosed ChartEx dimension")?;
                        edits.push((offset..offset, text));
                        continue;
                    }
                    let cache = match kind {
                        "numRef" => "numCache",
                        "strRef" => "strCache",
                        _ => "multiLvlStrCache",
                    };
                    let mut text = format!("<w:{cache} xmlns:w=\"{ns}\">");
                    if kind == "multiLvlStrRef" {
                        // Spreadsheet hierarchy columns are outermost first;
                        // chart levels run from leaf to outermost parent.
                        text.push_str(&format!("<w:ptCount val=\"{rows}\"/>"));
                        for col in (0..columns).rev() {
                            text.push_str("<w:lvl>");
                            for row in 0..rows {
                                point(&mut text, row, cells[row * columns + col].as_deref());
                            }
                            text.push_str("</w:lvl>");
                        }
                    } else {
                        ensure!(
                            columns == 1 || rows == 1,
                            "chart data reference must be a row or column"
                        );
                        if kind == "numRef" {
                            text.push_str(&format!(
                                "<w:formatCode>{}</w:formatCode>",
                                escape(&format)
                            ));
                        }
                        text.push_str(&format!("<w:ptCount val=\"{}\"/>", cells.len()));
                        for (i, cell) in cells.iter().enumerate() {
                            let value = cell.as_deref().filter(|s| {
                                kind != "numRef" || s.parse::<f64>().is_ok_and(f64::is_finite)
                            });
                            point(&mut text, i, value);
                        }
                    }
                    text.push_str(&format!("</w:{cache}>"));
                    let end = reference.range().end;
                    let offset = xml[..end].rfind("</").context("unclosed chart reference")?;
                    edits.push((offset..offset, text));
                }
                Err(error) => ctx.issue(
                    "unsupported_pptx_chart",
                    format!("Chart workbook reference {formula:?}: {error:#}"),
                ),
            }
        }
        apply(xml, edits)
    })();
    match result {
        Ok(xml) => Ok(xml),
        Err(error) => {
            ctx.issue(
                "unsupported_pptx_chart",
                format!("Chart workbook: {error:#}"),
            );
            Ok(xml.into())
        }
    }
}

fn point(text: &mut String, i: usize, value: Option<&str>) {
    if let Some(value) = value {
        text.push_str(&format!(
            "<w:pt idx=\"{i}\"><w:v>{}</w:v></w:pt>",
            escape(value)
        ));
    }
}
fn apply(xml: &str, edits: Vec<(Range<usize>, String)>) -> Result<String> {
    ensure!(
        xml.len() + edits.iter().map(|(_, s)| s.len()).sum::<usize>() <= 16 * 1024 * 1024,
        "expanded chart data exceeds 16 MiB"
    );
    crate::pptx::xml::apply_edits(xml, edits)
}

struct Workbook {
    sheets: BTreeMap<String, BTreeMap<(usize, usize), String>>,
    paths: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
    formats: BTreeMap<String, BTreeMap<(usize, usize), String>>,
    date1904: bool,
}
