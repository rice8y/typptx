//! Read cached workbook values, styles, date epochs, and named ranges.
use super::*;

impl Workbook {
    pub(super) fn read(bytes: &[u8]) -> Result<Self> {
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

    pub(super) fn range(
        &self,
        formula: &str,
    ) -> Result<(Vec<Option<String>>, usize, usize, String)> {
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

pub(super) fn address(value: &str) -> Result<(usize, usize)> {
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

pub(super) fn is_date_format(format: &str) -> bool {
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
