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
