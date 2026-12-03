use super::*;

fn cell(attributes: &str, text: &str) -> String {
    let borders = if text == "End" {
        "<a:lnL w=\"12700\"><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:lnL><a:lnR w=\"25400\"><a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill></a:lnR>"
    } else {
        ""
    };
    format!(
        "<a:tc {attributes}><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\"><a:latin typeface=\"Libertinus Serif\"/></a:defRPr></a:pPr><a:r><a:t>{text}</a:t></a:r></a:p></a:txBody><a:tcPr marL=\"88900\" marR=\"139700\" marT=\"38100\" marB=\"63500\">{borders}</a:tcPr></a:tc>"
    )
}

fn merged_table(rtl: &str) -> Presentation {
    let body = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Table\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"381000\" y=\"381000\"/><a:ext cx=\"4572000\" cy=\"1143000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr {rtl}/><a:tblGrid><a:gridCol w=\"1143000\"/><a:gridCol w=\"1524000\"/><a:gridCol w=\"1905000\"/></a:tblGrid><a:tr h=\"508000\">{}{}{}</a:tr><a:tr h=\"635000\">{}{}{}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
        cell("gridSpan=\"2\"", "Wide"),
        cell("hMerge=\"1\"", ""),
        cell("", "End"),
        cell("", "A"),
        cell("", "B"),
        cell("", "C"),
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    p
}

fn table(p: &Presentation) -> &Table {
    elements(p)
        .into_iter()
        .find_map(|e| match e {
            Element::Table(t) => Some(t),
            _ => None,
        })
        .expect("editable table")
}

fn signature(t: &Table) -> Vec<(String, usize, usize, usize, usize)> {
    let mut cells: Vec<_> = t
        .cells
        .iter()
        .map(|c| {
            (
                c.paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .map(|r| r.text.as_str())
                    .collect(),
                c.row,
                c.column,
                c.row_span,
                c.column_span,
            )
        })
        .collect();
    cells.sort();
    cells
}

#[test]
fn rtl_tables_keep_physical_columns_and_merges_through_typst() {
    let ltr = merged_table("");
    for value in ["0", "1", "false", "true"] {
        let p = merged_table(&format!("rtl=\"{value}\""));
        let rtl = matches!(value, "1" | "true");
        let mut expected = signature(table(&ltr));
        if rtl {
            for (_, _, col, _, span) in &mut expected {
                *col = 3 - *col - *span;
            }
        }
        assert_eq!(signature(table(&p)), expected);
        let widths = if rtl {
            vec![150., 120., 90.]
        } else {
            vec![90., 120., 150.]
        };
        assert_eq!(table(&p).column_widths, widths);
        let end_column = if rtl { 0 } else { 2 };
        let border_widths = |t: &Table| {
            [end_column, end_column + 1].map(|c| t.vertical_borders[0][c].as_ref().unwrap().width)
        };
        assert_eq!(border_widths(table(&p)), [1., 2.]);
        for format in [
            typst_source::SlidePackage::Plain,
            typst_source::SlidePackage::Touying,
        ] {
            let back = compile_import_with(&p, format).0;
            let imported = pptx::read(&pptx::write(&back).unwrap()).unwrap();
            for p in [&back, &imported] {
                let t = table(p);
                assert_eq!(signature(t), expected);
                assert_eq!(border_widths(t), [1., 2.]);
                assert!(
                    t.column_widths
                        .iter()
                        .zip(&widths)
                        .all(|(a, b)| (a - b).abs() < 0.03)
                );
                assert!(t.cells.iter().flat_map(|c| &c.paragraphs).all(|p| !p.rtl));
                assert!(
                    t.cells
                        .iter()
                        .all(|c| (c.inset[3] - 7.).abs() < 0.03 && (c.inset[1] - 11.).abs() < 0.03)
                );
            }
        }
    }
}

const STYLE_ID: &str = "{00000000-0000-0000-0000-000000000001}";

fn styled_table(
    rows: usize,
    cols: usize,
    flags: &str,
    style: &str,
    mode: &str,
    text: &str,
) -> Presentation {
    let definition = format!("styleId=\"{STYLE_ID}\" styleName=\"Test\"");
    let reference = match mode {
        "inline" => format!("<a:tableStyle {definition}>{style}</a:tableStyle>"),
        "none" => String::new(),
        _ => format!("<a:tableStyleId>{STYLE_ID}</a:tableStyleId>"),
    };
    let grid = "<a:gridCol w=\"1524000\"/>".repeat(cols);
    let cell = format!(
        "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p>{text}</a:p></a:txBody><a:tcPr/></a:tc>"
    );
    let row = format!("<a:tr h=\"762000\">{}</a:tr>", cell.repeat(cols));
    let body = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Table\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"381000\" y=\"381000\"/><a:ext cx=\"4572000\" cy=\"2286000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr {flags}>{reference}</a:tblPr><a:tblGrid>{grid}</a:tblGrid>{}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
        row.repeat(rows)
    );
    let p = pptx::read(&zip(&[
        ("_rels/.rels", rels(&[("document", "officeDocument", "ppt/presentation.xml")])),
        ("ppt/presentation.xml", format!("<p:presentation xmlns:p=\"{P}\" xmlns:r=\"{R}\"><p:sldIdLst><p:sldId id=\"256\" r:id=\"slide\"/></p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"6858000\"/></p:presentation>")),
        ("ppt/slides/slide1.xml", slide(&body)),
        ("ppt/_rels/presentation.xml.rels", rels(&[("slide", "slide", "slides/slide1.xml"), ("styles", "tableStyles", "tableStyles.xml")])),
        ("ppt/tableStyles.xml", format!("<a:tblStyleLst xmlns:a=\"{A}\" def=\"{STYLE_ID}\"><a:tblStyle {definition}>{style}</a:tblStyle></a:tblStyleLst>")),
    ])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    p
}

fn part(name: &str, color: &str) -> String {
    format!(
        "<a:{name}><a:tcStyle><a:fill><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill></a:fill></a:tcStyle></a:{name}>"
    )
}

fn fills(p: &Presentation) -> Vec<Option<Brush>> {
    table(p).cells.iter().map(|c| c.fill.clone()).collect()
}

fn solid(color: [u8; 4]) -> Option<Brush> {
    Some(Brush::Solid { color })
}

#[test]
fn inline_table_styles_match_references_and_survive_roundtrip() {
    let style = part("wholeTbl", "FF0000");
    let reference = styled_table(2, 2, "", &style, "reference", "<a:r><a:t>Cell</a:t></a:r>");
    let inline = styled_table(2, 2, "", &style, "inline", "<a:r><a:t>Cell</a:t></a:r>");
    assert_eq!(fills(&reference), vec![solid([255, 0, 0, 255]); 4]);
    assert_eq!(fills(&inline), fills(&reference));
    for format in [
        typst_source::SlidePackage::Plain,
        typst_source::SlidePackage::Touying,
    ] {
        let back = compile_import_with(&inline, format).0;
        assert_eq!(fills(&back), fills(&reference));
        assert_eq!(
            fills(&pptx::read(&pptx::write(&back).unwrap()).unwrap()),
            fills(&reference)
        );
    }
    // tblStyleLst@def is an insertion default, not an implicit style reference.
    assert_eq!(
        fills(&styled_table(1, 1, "", &style, "none", "")),
        vec![None]
    );
}

#[test]
fn table_corners_require_both_corresponding_flags() {
    for (name, row_flag, col_flag, index) in [
        ("nwCell", "firstRow", "firstCol", 0),
        ("neCell", "firstRow", "lastCol", 1),
        ("swCell", "lastRow", "firstCol", 2),
        ("seCell", "lastRow", "lastCol", 3),
    ] {
        let style = part("wholeTbl", "0000FF") + &part(name, "FF0000");
        for row in [0, 1] {
            for col in [0, 1] {
                for mode in ["inline", "reference"] {
                    let p = styled_table(
                        2,
                        2,
                        &format!("{row_flag}=\"{row}\" {col_flag}=\"{col}\""),
                        &style,
                        mode,
                        "",
                    );
                    let mut expected = vec![solid([0, 0, 255, 255]); 4];
                    if row == 1 && col == 1 {
                        expected[index] = solid([255, 0, 0, 255]);
                    }
                    assert_eq!(fills(&p), expected, "{name} {row} {col} {mode}");
                }
            }
        }
    }
}

#[test]
fn overlapping_table_regions_follow_office_precedence() {
    let order = [
        "wholeTbl", "band1H", "band1V", "lastCol", "firstCol", "lastRow", "seCell", "swCell",
        "firstRow", "neCell", "nwCell",
    ];
    let flags =
        "firstRow=\"1\" lastRow=\"1\" firstCol=\"1\" lastCol=\"1\" bandRow=\"1\" bandCol=\"1\"";
    for (rows, cols) in [(1, 1), (1, 2), (2, 1)] {
        for mode in ["inline", "reference"] {
            let mut style = String::new();
            for (i, name) in order.iter().enumerate() {
                style += &part(name, &format!("{:02X}0000", (i + 1) * 20));
                let p = styled_table(rows, cols, flags, &style, mode, "");
                for (j, cell) in table(&p).cells.iter().enumerate() {
                    let r = j / cols;
                    let c = j % cols;
                    let expected = order[..=i]
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, name)| match **name {
                            "lastCol" => c + 1 == cols,
                            "firstCol" => c == 0,
                            "lastRow" => r + 1 == rows,
                            "firstRow" => r == 0,
                            "seCell" => r + 1 == rows && c + 1 == cols,
                            "swCell" => r + 1 == rows && c == 0,
                            "neCell" => r == 0 && c + 1 == cols,
                            "nwCell" => r == 0 && c == 0,
                            "band1H" => r == 0 || i >= 8,
                            "band1V" => c == 0 || i >= 4,
                            _ => true,
                        })
                        .unwrap()
                        .0;
                    assert_eq!(
                        cell.fill,
                        solid([((expected + 1) * 20) as u8, 0, 0, 255]),
                        "{rows}x{cols} {mode} {name} at {r},{c}"
                    );
                }
            }
        }
    }
}

#[test]
fn table_banding_offsets_only_when_first_part_is_defined() {
    for (axis, suffix) in [("Row", "H"), ("Col", "V")] {
        for flag in [0, 1] {
            for defined in [false, true] {
                let mut style = part(&format!("band1{suffix}"), "FF0000")
                    + &part(&format!("band2{suffix}"), "0000FF");
                if defined {
                    style += &part(&format!("first{axis}"), "00FF00");
                }
                let p = styled_table(
                    if axis == "Row" { 3 } else { 1 },
                    if axis == "Col" { 3 } else { 1 },
                    &format!("band{axis}=\"1\" first{axis}=\"{flag}\""),
                    &style,
                    "reference",
                    "",
                );
                let expected = if defined && flag == 1 {
                    [[0, 255, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255]]
                } else {
                    [[255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255]]
                };
                assert_eq!(
                    fills(&p),
                    expected.into_iter().map(solid).collect::<Vec<_>>(),
                    "{axis} {flag} {defined}"
                );
            }
        }
    }
}

#[test]
fn table_fonts_and_three_state_toggles_inherit_before_local_text() {
    // The Latin runs are rendered below; use a bundled font available on all hosts.
    for (toggle, expected) in [("def", true), ("on", true), ("off", false)] {
        for mode in ["inline", "reference"] {
            let style = format!(
                "<a:wholeTbl><a:tcTxStyle b=\"on\" i=\"on\"><a:font><a:latin typeface=\"DejaVu Sans Mono\"/><a:ea typeface=\"Hiragino Mincho ProN\"/><a:cs typeface=\"Times New Roman\"/></a:font></a:tcTxStyle></a:wholeTbl><a:firstRow><a:tcTxStyle b=\"{toggle}\" i=\"{toggle}\"/></a:firstRow>"
            );
            let p = styled_table(
                2,
                1,
                "firstRow=\"1\"",
                &style,
                mode,
                "<a:r><a:t>ABC日本語אב</a:t></a:r><a:r><a:rPr b=\"0\" i=\"0\"><a:latin typeface=\"Libertinus Serif\"/></a:rPr><a:t>Local</a:t></a:r>",
            );
            for (row, cell) in table(&p).cells.iter().enumerate() {
                let runs = &cell.paragraphs[0].runs;
                assert_eq!(runs.len(), 4);
                for (run, font) in runs.iter().zip([
                    "DejaVu Sans Mono",
                    "Hiragino Mincho ProN",
                    "Times New Roman",
                    "Libertinus Serif",
                ]) {
                    assert_eq!(run.style.font, font);
                    let value = run.text != "Local" && (row == 1 || expected);
                    assert_eq!((run.style.bold, run.style.italic), (value, value));
                }
            }
            let latin = styled_table(
                1,
                1,
                "firstRow=\"1\"",
                &style,
                mode,
                "<a:r><a:t>ABC</a:t></a:r>",
            );
            let back = compile_import(&latin).0;
            let run = &table(&back).cells[0].paragraphs[0].runs[0];
            assert_eq!(run.style.font, "DejaVu Sans Mono");
            assert_eq!((run.style.bold, run.style.italic), (expected, expected));
        }
    }
}
