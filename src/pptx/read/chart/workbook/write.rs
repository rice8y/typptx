//! Apply chart data edits to bound workbook cells.
use super::*;

#[derive(Clone, PartialEq)]
struct CellEdit {
    value: Option<String>,
    numeric: bool,
}

type Cell = (usize, usize);
struct Binding {
    sheet: String,
    levels: Vec<Vec<Cell>>,
}

type WorkbookEdits = BTreeMap<String, BTreeMap<Cell, CellEdit>>;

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
        let (first_column, first_row) = address(first)?;
        let (last_column, last_row) = address(last)?;
        ensure!(
            last_column >= first_column
                && last_row >= first_row
                && (last_column - first_column + 1) * (last_row - first_row + 1) <= 100_000,
            "invalid chart workbook range"
        );
        let levels = if matches!(data.values, ChartValues::Categories(_)) {
            (first_column..=last_column)
                .rev()
                .map(|c| (first_row..=last_row).map(|r| (c, r)).collect())
                .collect()
        } else if let Some(level) = data.level {
            if data.by_row {
                ensure!(
                    first_row + level <= last_row,
                    "chart dimension exceeds its workbook rows"
                );
                vec![
                    (first_column..=last_column)
                        .map(|c| (c, first_row + level))
                        .collect(),
                ]
            } else {
                ensure!(
                    first_column + level <= last_column,
                    "chart dimension exceeds its workbook columns"
                );
                vec![
                    (first_row..=last_row)
                        .map(|r| (first_column + level, r))
                        .collect(),
                ]
            }
        } else {
            ensure!(
                first_column == last_column || first_row == last_row,
                "chart data reference must be a row or column"
            );
            vec![
                (first_row..=last_row)
                    .flat_map(|r| (first_column..=last_column).map(move |c| (c, r)))
                    .collect(),
            ]
        };
        Ok(Binding { sheet, levels })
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
        ChartValues::Numbers(values) => vec![
            values
                .iter()
                .map(|value| value.map(|number| number.to_string()))
                .collect(),
        ],
        ChartValues::Strings(values) => vec![values.clone()],
        ChartValues::Categories(levels) => levels.clone(),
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
    let edits = workbook.collect_edits(old, desired, chart_date1904)?;
    workbook.refresh_shared_caches(desired, &edits, chart_date1904)?;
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
                        crate::pptx::xml::escape_attribute(a.value())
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
            escape(&crate::pptx::xml::encode_xstring(v))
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
    crate::pptx::xml::apply_edits(xml, replacements)
}

fn new_row(row: usize, changes: BTreeMap<usize, CellEdit>, ns: &str) -> Result<String> {
    let mut xml = format!("<row xmlns=\"{ns}\" r=\"{}\">", row + 1);
    for (col, edit) in changes {
        xml.push_str(&cell_xml((col, row), &edit, None, ns)?);
    }
    xml.push_str("</row>");
    Ok(xml)
}

impl Workbook {
    fn collect_edits(
        &self,
        previous: &[ChartData],
        desired: &[ChartData],
        chart_date1904: bool,
    ) -> Result<WorkbookEdits> {
        let mut edits = WorkbookEdits::new();
        for (before, after) in previous.iter().zip(desired) {
            if before.values == after.values || before.formula.is_none() {
                continue;
            }
            let unchanged_binding = before.formula == after.formula
                && before.level == after.level
                && before.by_row == after.by_row;
            ensure!(
                unchanged_binding,
                "chart data bindings cannot be changed together with cell values"
            );
            let binding = self.binding(after)?;
            let previous_levels = data_levels(before);
            let desired_levels = data_levels(after);
            ensure!(
                binding.levels.len() == desired_levels.len()
                    && previous_levels.len() == desired_levels.len(),
                "chart hierarchy level count differs from its workbook range"
            );
            for (level_index, cells) in binding.levels.iter().enumerate() {
                let previous_points = &previous_levels[level_index];
                let desired_points = &desired_levels[level_index];
                ensure!(
                    cells.len() == desired_points.len()
                        && previous_points.len() == desired_points.len(),
                    "chart point count differs from its workbook range"
                );
                for (point_index, &cell) in cells.iter().enumerate() {
                    if desired_points[point_index] == previous_points[point_index] {
                        continue;
                    }
                    let numeric = matches!(after.values, ChartValues::Numbers(_));
                    let mut value = desired_points[point_index].clone();
                    if numeric {
                        value = shift_date(
                            value,
                            self.date_shift(after, &binding.sheet, cell, chart_date1904),
                        )?;
                    }
                    let edit = CellEdit { value, numeric };
                    let sheet_edits = edits.entry(binding.sheet.clone()).or_default();
                    match sheet_edits.entry(cell) {
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            entry.insert(edit);
                        }
                        std::collections::btree_map::Entry::Occupied(entry) => {
                            ensure!(
                                entry.get() == &edit,
                                "conflicting chart edits target the same workbook cell"
                            );
                        }
                    }
                }
            }
        }
        Ok(edits)
    }

    /// A series title or another plot may reference a cell that was edited
    /// elsewhere. Keep every cache in the chart consistent with that cell.
    fn refresh_shared_caches(
        &self,
        desired: &mut [ChartData],
        edits: &WorkbookEdits,
        chart_date1904: bool,
    ) -> Result<()> {
        for data in desired {
            if data.formula.is_none() {
                continue;
            }
            let Ok(binding) = self.binding(data) else {
                continue;
            };
            let Some(changes) = edits.get(&binding.sheet) else {
                continue;
            };
            let mut levels = data_levels(data);
            for (level_index, cells) in binding.levels.iter().enumerate() {
                let Some(points) = levels.get_mut(level_index) else {
                    continue;
                };
                for (point_index, &cell) in cells.iter().enumerate() {
                    let Some(edit) = changes.get(&cell) else {
                        continue;
                    };
                    let mut value = edit.value.clone();
                    if matches!(data.values, ChartValues::Numbers(_)) {
                        value = shift_date(
                            value,
                            -self.date_shift(data, &binding.sheet, cell, chart_date1904),
                        )?;
                    }
                    points.resize(points.len().max(point_index + 1), None);
                    points[point_index] = value;
                }
            }
            data.values = match data.values {
                ChartValues::Numbers(_) => ChartValues::Numbers(
                    levels
                        .remove(0)
                        .into_iter()
                        .map(|value| value.and_then(|text| text.parse::<f64>().ok()))
                        .collect(),
                ),
                ChartValues::Strings(_) => ChartValues::Strings(levels.remove(0)),
                ChartValues::Categories(_) => ChartValues::Categories(levels),
            };
        }
        Ok(())
    }
}

fn shift_date(value: Option<String>, offset: f64) -> Result<Option<String>> {
    if offset == 0. {
        return Ok(value);
    }
    let Some(value) = value else {
        return Ok(None);
    };
    let serial = value.parse::<f64>()?;
    Ok(Some((serial + offset).to_string()))
}
