//! Fill absent chart caches from stored cells in the embedded XLSX. Formulas
//! are never executed, external workbooks are never opened, and an existing
//! chart cache remains authoritative even when workbook cells have changed.
use super::super::package::{Package, Relationships};
use super::*;
use std::ops::Range;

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
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn apply(xml: &str, mut edits: Vec<(Range<usize>, String)>) -> Result<String> {
    ensure!(
        xml.len() + edits.iter().map(|(_, s)| s.len()).sum::<usize>() <= 16 * 1024 * 1024,
        "expanded chart data exceeds 16 MiB"
    );
    edits.sort_by_key(|(r, _)| r.start);
    let mut output = xml.to_owned();
    for (range, value) in edits.into_iter().rev() {
        output.replace_range(range, &value);
    }
    Ok(output)
}

struct Workbook {
    sheets: BTreeMap<String, BTreeMap<(usize, usize), String>>,
    paths: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
    formats: BTreeMap<String, BTreeMap<(usize, usize), String>>,
    date1904: bool,
}
impl Workbook {
    fn read(bytes: &[u8]) -> Result<Self> {
        let package = Package::new(bytes)?;
        let root_rels = package.relationships("")?;
        let workbook_path = root_rels
            .values()
            .find(|r| r.is_type("officeDocument") && !r.external)
            .map(|r| r.target.clone())
            .unwrap_or_else(|| "xl/workbook.xml".into());
        let xml = package.xml(&workbook_path)?;
        let doc = parse(&xml)?;
        let rels = package.relationships(&workbook_path)?;
        let mut strings = Vec::new();
        if let Some(rel) = rels
            .values()
            .find(|r| r.is_type("sharedStrings") && !r.external)
        {
            let xml = package.xml(&rel.target)?;
            let doc = parse(&xml)?;
            for item in doc.root_element().children().filter(|n| n.is_element()) {
                strings.push(
                    item.descendants()
                        .filter(|n| n.is_element() && n.tag_name().name() == "t")
                        .filter_map(|n| n.text())
                        .collect::<String>(),
                );
            }
        }
        let date1904 = cell_node(doc.root_element(), "workbookPr")
            .is_some_and(|n| boolean(n, "date1904", false));
        let mut styles = Vec::new();
        if let Some(rel) = rels.values().find(|r| r.is_type("styles") && !r.external) {
            let xml = package.xml(&rel.target)?;
            let d = parse(&xml)?;
            let custom: BTreeMap<_, _> = d
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "numFmt")
                .filter_map(|n| {
                    Some((
                        n.attribute("numFmtId")?.parse::<usize>().ok()?,
                        n.attribute("formatCode")?.to_string(),
                    ))
                })
                .collect();
            if let Some(xfs) = cell_node(d.root_element(), "cellXfs") {
                for xf in xfs.children().filter(|n| n.is_element()) {
                    let id = xf
                        .attribute("numFmtId")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    styles.push(
                        custom
                            .get(&id)
                            .cloned()
                            .unwrap_or_else(|| builtin_format(id).into()),
                    );
                }
            }
        }
        let mut sheets = BTreeMap::new();
        let mut paths = BTreeMap::new();
        let mut formats = BTreeMap::new();
        for sheet in doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "sheet")
        {
            let name = sheet
                .attribute("name")
                .context("workbook sheet has no name")?;
            let rel = rel_id(sheet, "id")
                .and_then(|id| rels.get(id))
                .context("sheet relationship is missing")?;
            ensure!(
                !rel.external && rel.is_type("worksheet"),
                "invalid workbook sheet relationship"
            );
            let xml = package.xml(&rel.target)?;
            let doc = parse(&xml)?;
            let mut cells = BTreeMap::new();
            let mut cell_formats = BTreeMap::new();
            for c in doc
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "c")
            {
                let address = address(c.attribute("r").context("workbook cell has no address")?)?;
                let value = cell_node(c, "v").and_then(|n| n.text());
                let value = match c.attribute("t").unwrap_or("n") {
                    "e" => None,
                    "s" => value
                        .and_then(|s| s.parse::<usize>().ok())
                        .and_then(|i| strings.get(i))
                        .cloned(),
                    "inlineStr" => cell_node(c, "is").map(|s| {
                        s.descendants()
                            .filter(|n| n.is_element() && n.tag_name().name() == "t")
                            .filter_map(|n| n.text())
                            .collect()
                    }),
                    _ => value.map(str::to_owned),
                };
                if let Some(value) = value {
                    cells.insert(address, value);
                    if let Some(format) = c
                        .attribute("s")
                        .and_then(|s| s.parse::<usize>().ok())
                        .and_then(|i| styles.get(i))
                    {
                        cell_formats.insert(address, format.clone());
                    }
                }
                ensure!(
                    cells.len() <= 1_000_000,
                    "chart workbook has too many cells"
                );
            }
            sheets.insert(name.to_lowercase(), cells);
            paths.insert(name.to_lowercase(), rel.target.clone());
            formats.insert(name.to_lowercase(), cell_formats);
        }
        let names = doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "definedName")
            .filter(|n| n.attribute("localSheetId").is_none())
            .filter_map(|n| Some((n.attribute("name")?.to_lowercase(), n.text()?.to_owned())))
            .collect();
        Ok(Self {
            sheets,
            paths,
            names,
            formats,
            date1904,
        })
    }

    fn range(&self, formula: &str) -> Result<(Vec<Option<String>>, usize, usize, String)> {
        let formula = formula.trim().trim_start_matches('=');
        let formula = self
            .names
            .get(&formula.to_lowercase())
            .map_or(formula, String::as_str);
        let (sheet, range) = formula
            .rsplit_once('!')
            .context("only stored worksheet ranges are supported")?;
        ensure!(
            !sheet.contains(['[', ']']) && !range.contains([',', '(', ')']),
            "external or computed chart reference"
        );
        let sheet = sheet
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or(sheet)
            .replace("''", "'")
            .to_lowercase();
        let cells = self
            .sheets
            .get(&sheet)
            .context("referenced workbook sheet is missing")?;
        let (first, last) = range.split_once(':').unwrap_or((range, range));
        let (c0, r0) = address(first)?;
        let (c1, r1) = address(last)?;
        ensure!(
            c1 >= c0 && r1 >= r0 && (c1 - c0 + 1) * (r1 - r0 + 1) <= 100_000,
            "invalid/excessive chart workbook range"
        );
        Ok((
            (r0..=r1)
                .flat_map(|r| (c0..=c1).map(move |c| cells.get(&(c, r)).cloned()))
                .collect(),
            c1 - c0 + 1,
            r1 - r0 + 1,
            self.formats
                .get(&sheet)
                .and_then(|m| m.get(&(c0, r0)))
                .cloned()
                .unwrap_or_else(|| "General".into()),
        ))
    }
}

fn address(value: &str) -> Result<(usize, usize)> {
    let value = value.replace('$', "");
    let split = value
        .find(|c: char| !c.is_ascii_alphabetic())
        .context("invalid cell reference")?;
    let col = value[..split]
        .bytes()
        .try_fold(0_usize, |n, b| {
            n.checked_mul(26)?
                .checked_add((b.to_ascii_uppercase() - b'A' + 1) as usize)
        })
        .context("excessive column index")?;
    let row = value[split..].parse::<usize>()?;
    ensure!(
        (1..=16384).contains(&col) && (1..=1_048_576).contains(&row),
        "cell reference outside worksheet"
    );
    Ok((col - 1, row - 1))
}

#[derive(Clone, PartialEq)]
struct CellEdit {
    value: Option<String>,
    numeric: bool,
}

type Cell = (usize, usize);
type Binding = (String, Vec<Vec<Cell>>);

impl Workbook {
    fn binding(&self, data: &ChartData) -> Result<Binding> {
        let mut formula = data
            .formula
            .as_deref()
            .context("chart data has no cell reference")?
            .trim_start_matches('=')
            .to_string();
        for _ in 0..32 {
            if formula.contains('!') {
                break;
            }
            formula = self
                .names
                .get(&formula.to_lowercase())
                .context("unknown chart workbook name")?
                .clone();
        }
        let (sheet, range) = formula
            .rsplit_once('!')
            .context("invalid chart cell reference")?;
        ensure!(
            !sheet.contains(['[', ']']) && !range.contains([',', '(', ')']),
            "external or computed chart reference cannot be edited"
        );
        let sheet = sheet
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or(sheet)
            .replace("''", "'")
            .to_lowercase();
        ensure!(
            self.paths.contains_key(&sheet),
            "chart workbook sheet is missing"
        );
        let (first, last) = range.split_once(':').unwrap_or((range, range));
        let (c0, r0) = address(first)?;
        let (c1, r1) = address(last)?;
        ensure!(
            c1 >= c0 && r1 >= r0 && (c1 - c0 + 1) * (r1 - r0 + 1) <= 100_000,
            "invalid chart workbook range"
        );
        let levels = if matches!(data.values, ChartValues::Categories(_)) {
            (c0..=c1)
                .rev()
                .map(|c| (r0..=r1).map(|r| (c, r)).collect())
                .collect()
        } else if let Some(level) = data.level {
            if data.by_row {
                ensure!(
                    r0 + level <= r1,
                    "chart dimension exceeds its workbook rows"
                );
                vec![(c0..=c1).map(|c| (c, r0 + level)).collect()]
            } else {
                ensure!(
                    c0 + level <= c1,
                    "chart dimension exceeds its workbook columns"
                );
                vec![(r0..=r1).map(|r| (c0 + level, r)).collect()]
            }
        } else {
            ensure!(
                c0 == c1 || r0 == r1,
                "chart data reference must be a row or column"
            );
            vec![
                (r0..=r1)
                    .flat_map(|r| (c0..=c1).map(move |c| (c, r)))
                    .collect(),
            ]
        };
        Ok((sheet, levels))
    }

    fn date_shift(&self, data: &ChartData, sheet: &str, cell: Cell, chart_date1904: bool) -> f64 {
        let format = data
            .format_code
            .as_deref()
            .or_else(|| self.formats.get(sheet)?.get(&cell).map(String::as_str));
        if self.date1904 == chart_date1904 || !format.is_some_and(is_date_format) {
            0.
        } else if self.date1904 {
            -1462.
        } else {
            1462.
        }
    }
}

fn data_levels(data: &ChartData) -> Vec<Vec<Option<String>>> {
    match &data.values {
        ChartValues::Numbers(v) => vec![v.iter().map(|n| n.map(|n| n.to_string())).collect()],
        ChartValues::Strings(v) => vec![v.clone()],
        ChartValues::Categories(v) => v.clone(),
    }
}

/// Update only explicitly edited cells; preserve all other workbook parts and
/// propagate shared-cell changes to every chart cache that references them.
pub(in crate::pptx::read) fn update(
    bytes: &[u8],
    old: &[ChartData],
    desired: &mut [ChartData],
    chart_date1904: bool,
) -> Result<Vec<u8>> {
    use std::io::{Cursor, Write};
    let workbook = Workbook::read(bytes)?;
    let package = Package::new(bytes)?;
    let mut edits: BTreeMap<String, BTreeMap<Cell, CellEdit>> = BTreeMap::new();
    for (before, after) in old.iter().zip(desired.iter()) {
        if before.values == after.values || before.formula.is_none() {
            continue;
        }
        ensure!(
            before.formula == after.formula
                && before.level == after.level
                && before.by_row == after.by_row,
            "chart data bindings cannot be changed together with cell values"
        );
        let (sheet, cells) = workbook.binding(after)?;
        let previous = data_levels(before);
        let values = data_levels(after);
        ensure!(
            cells.len() == values.len() && previous.len() == values.len(),
            "chart hierarchy level count differs from its workbook range"
        );
        for ((coords, values), previous) in cells.iter().zip(&values).zip(&previous) {
            ensure!(
                coords.len() == values.len() && previous.len() == values.len(),
                "chart point count differs from its workbook range"
            );
            for ((&cell, value), previous) in coords.iter().zip(values).zip(previous) {
                if value == previous {
                    continue;
                }
                let numeric = matches!(after.values, ChartValues::Numbers(_));
                let mut value = value.clone();
                let shift = workbook.date_shift(after, &sheet, cell, chart_date1904);
                if numeric && shift != 0. {
                    value = value
                        .map(|v| v.parse::<f64>().map(|n| (n + shift).to_string()))
                        .transpose()?;
                }
                let edit = CellEdit { value, numeric };
                if let Some(previous) = edits
                    .entry(sheet.clone())
                    .or_default()
                    .insert(cell, edit.clone())
                {
                    ensure!(
                        previous == edit,
                        "conflicting chart edits target the same workbook cell"
                    );
                }
            }
        }
    }
    // A cached series title or a second plot may use the same edited cell.
    for data in desired {
        if data.formula.is_none() {
            continue;
        }
        let Ok((sheet, cells)) = workbook.binding(data) else {
            continue;
        };
        let Some(changes) = edits.get(&sheet) else {
            continue;
        };
        let mut values = data_levels(data);
        for (level, coords) in cells.iter().enumerate() {
            let Some(points) = values.get_mut(level) else {
                continue;
            };
            for (i, &cell) in coords.iter().enumerate() {
                if let Some(edit) = changes.get(&cell) {
                    points.resize(points.len().max(i + 1), None);
                    points[i] = edit.value.clone();
                    let shift = workbook.date_shift(data, &sheet, cell, chart_date1904);
                    if matches!(data.values, ChartValues::Numbers(_)) && shift != 0. {
                        points[i] = points[i]
                            .as_ref()
                            .map(|v| v.parse::<f64>().map(|n| (n - shift).to_string()))
                            .transpose()?;
                    }
                }
            }
        }
        data.values = match data.values {
            ChartValues::Numbers(_) => ChartValues::Numbers(
                values
                    .remove(0)
                    .into_iter()
                    .map(|v| v.and_then(|s| s.parse::<f64>().ok()))
                    .collect(),
            ),
            ChartValues::Strings(_) => ChartValues::Strings(values.remove(0)),
            ChartValues::Categories(_) => ChartValues::Categories(values),
        };
    }
    let mut replacements = BTreeMap::new();
    for (sheet, edits) in edits {
        let path = &workbook.paths[&sheet];
        replacements.insert(
            path.to_lowercase(),
            edit_sheet(&package.xml(path)?, edits)?.into_bytes(),
        );
    }
    let mut input = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let entry = input.by_index(i)?;
        if let Some(data) = replacements.get(&entry.name().to_lowercase()) {
            output.start_file(
                entry.name(),
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )?;
            output.write_all(data)?;
        } else {
            output.raw_copy_file(entry)?;
        }
    }
    Ok(output.finish()?.into_inner())
}

fn cell_name((col, row): Cell) -> String {
    let mut c = col + 1;
    let mut name = Vec::new();
    while c > 0 {
        name.push(b'A' + ((c - 1) % 26) as u8);
        c = (c - 1) / 26;
    }
    name.reverse();
    format!("{}{}", String::from_utf8(name).unwrap(), row + 1)
}

fn cell_xml(
    cell: Cell,
    edit: &CellEdit,
    previous: Option<Node<'_, '_>>,
    ns: &str,
) -> Result<String> {
    ensure!(
        previous.is_none_or(|n| cell_node(n, "f").is_none()),
        "editing a formula cell through chart data would discard the formula; edit its input cells instead"
    );
    let attrs = previous
        .map(|n| {
            n.attributes()
                .filter(|a| a.name() != "r" && a.name() != "t")
                .map(|a| {
                    format!(
                        " {}=\"{}\"",
                        a.name(),
                        crate::pptx::chart::escape(a.value())
                    )
                })
                .collect::<String>()
        })
        .unwrap_or_default();
    let start = format!("<c xmlns=\"{ns}\" r=\"{}\"{attrs}", cell_name(cell));
    Ok(match &edit.value {
        None => format!("{start}/>"),
        Some(v) if edit.numeric => format!("{start}><v>{}</v></c>", escape(v)),
        Some(v) => format!(
            "{start} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
            escape(&crate::pptx::chart::data::encode(v))
        ),
    })
}

fn edit_sheet(xml: &str, edits: BTreeMap<Cell, CellEdit>) -> Result<String> {
    let doc = parse(xml)?;
    let ns = doc.root_element().tag_name().namespace().unwrap_or(SHEET);
    let sheet = cell_node(doc.root_element(), "sheetData").context("worksheet has no cell data")?;
    let mut rows: BTreeMap<usize, BTreeMap<usize, CellEdit>> = BTreeMap::new();
    for ((col, row), edit) in edits {
        rows.entry(row).or_default().insert(col, edit);
    }
    let mut replacements = Vec::new();
    let mut additions = Vec::new();
    for row in sheet
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "row")
    {
        let r = row
            .attribute("r")
            .context("worksheet row has no index")?
            .parse::<usize>()?
            .checked_sub(1)
            .context("invalid worksheet row index")?;
        // Place any newly created rows before the next existing row.
        for key in rows
            .keys()
            .copied()
            .take_while(|key| *key < r)
            .collect::<Vec<_>>()
        {
            additions.push((
                row.range().start,
                new_row(key, rows.remove(&key).unwrap(), ns)?,
            ));
        }
        let Some(mut changes) = rows.remove(&r) else {
            continue;
        };
        let mut cells = BTreeMap::new();
        for cell in row
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "c")
        {
            let (c, actual_row) = address(cell.attribute("r").context("cell has no address")?)?;
            ensure!(actual_row == r, "cell is in the wrong worksheet row");
            cells.insert(
                c,
                if let Some(edit) = changes.remove(&c) {
                    cell_xml((c, r), &edit, Some(cell), ns)?
                } else {
                    xml[cell.range()].to_string()
                },
            );
        }
        for (c, edit) in changes {
            cells.insert(c, cell_xml((c, r), &edit, None, ns)?);
        }
        let start = xml[row.range()].find('>').unwrap() + row.range().start + 1;
        let mut rebuilt = xml[row.range().start..start]
            .trim_end_matches('>')
            .trim_end_matches('/')
            .to_string();
        rebuilt.push('>');
        rebuilt.extend(cells.into_values());
        for child in row
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() != "c")
        {
            rebuilt.push_str(&xml[child.range()]);
        }
        let prefix = row
            .lookup_prefix(ns)
            .map_or(String::new(), |p| format!("{p}:"));
        rebuilt.push_str(&format!("</{prefix}row>"));
        replacements.push((row.range(), rebuilt));
    }
    let mut tail = String::new();
    for (r, changes) in rows {
        tail.push_str(&new_row(r, changes, ns)?);
    }
    if xml[sheet.range()].trim_end().ends_with("/>") {
        let prefix = sheet
            .lookup_prefix(ns)
            .map_or(String::new(), |p| format!("{p}:"));
        replacements.push((
            sheet.range(),
            format!("<{prefix}sheetData>{tail}</{prefix}sheetData>"),
        ));
    } else if !tail.is_empty() {
        let end = xml[..sheet.range().end].rfind("</").unwrap();
        additions.push((end, tail));
    }
    // Combine inserts at one boundary before applying non-overlapping ranges.
    let mut inserts = BTreeMap::<usize, String>::new();
    for (pos, text) in additions {
        inserts.entry(pos).or_default().push_str(&text);
    }
    replacements.extend(inserts.into_iter().map(|(pos, text)| (pos..pos, text)));
    crate::pptx::chart::data::apply(xml, replacements)
}

fn new_row(row: usize, changes: BTreeMap<usize, CellEdit>, ns: &str) -> Result<String> {
    let mut xml = format!("<row xmlns=\"{ns}\" r=\"{}\">", row + 1);
    for (col, edit) in changes {
        xml.push_str(&cell_xml((col, row), &edit, None, ns)?);
    }
    xml.push_str("</row>");
    Ok(xml)
}

fn builtin_format(id: usize) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        9 => "0%",
        10 => "0.00%",
        14 => "mm-dd-yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mmss.0",
        _ => "General",
    }
}

fn is_date_format(format: &str) -> bool {
    let mut quote = false;
    let mut bracket = false;
    let mut escape = false;
    for c in format.chars() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' {
            escape = true;
            continue;
        }
        if c == '"' {
            quote = !quote;
            continue;
        }
        if quote {
            continue;
        }
        if c == '[' {
            bracket = true;
            continue;
        }
        if c == ']' {
            bracket = false;
            continue;
        }
        if !bracket && matches!(c, 'y' | 'd') {
            return true;
        }
    }
    false
}
