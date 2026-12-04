use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

fn unzip(bytes: &[u8]) -> std::collections::BTreeMap<String, String> {
    use std::io::{Cursor, Read};
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .filter_map(|i| {
            let mut entry = zip.by_index(i).unwrap();
            let name = entry.name().to_string();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            String::from_utf8(data).ok().map(|text| (name, text))
        })
        .collect()
}

fn book() -> Vec<u8> {
    let s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    zip(&[
        ("[Content_Types].xml", "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>".into()),
        ("_rels/.rels", rels(&[("book", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", format!("<workbook xmlns=\"{s}\" xmlns:r=\"{R}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"sheet\"/></sheets><definedNames><definedName name=\"Sales\">Data!$B$2:$B$4</definedName></definedNames></workbook>")),
        ("xl/_rels/workbook.xml.rels", rels(&[("sheet", "worksheet", "worksheets/sheet1.xml")])),
        ("xl/worksheets/sheet1.xml", format!("<worksheet xmlns=\"{s}\"><sheetData><row r=\"1\"><c r=\"B1\" t=\"inlineStr\"><is><t>Revenue</t></is></c><c r=\"C1\"><f>1+1</f><v>2</v></c></row><row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>North</t></is></c><c r=\"B2\"><v>2</v></c></row><row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t>South</t></is></c><c r=\"B3\"><v>4</v></c></row></sheetData></worksheet>")),
    ])
}

fn chart() -> String {
    format!(
        r#"<c:chartSpace xmlns:c="{C}" xmlns:a="{A}" xmlns:r="{R}"><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/><c:pieChart><c:varyColors val="1"/><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>Data!$B$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>Revenue</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:f>Data!$A$2:$A$4</c:f><c:strCache><c:ptCount val="3"/><c:pt idx="0"><c:v>North</c:v></c:pt><c:pt idx="1"><c:v>South</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sales</c:f><c:numCache><c:formatCode>0.00</c:formatCode><c:ptCount val="3"/><c:pt idx="0"><c:v>2</c:v></c:pt><c:pt idx="1"><c:v>4</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:firstSliceAng val="35"/></c:pieChart></c:plotArea><c:plotVisOnly val="1"/></c:chart><c:externalData r:id="data"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#
    )
}

fn imported() -> Presentation {
    imported_with(chart(), &book())
}

fn imported_with(xml: String, workbook: &[u8]) -> Presentation {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Native chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"6350000\" cy=\"3810000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    let bytes = fixture(
        &frame,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart1.xml")]),
            ),
            ("ppt/charts/chart1.xml", xml),
            (
                "ppt/charts/_rels/chart1.xml.rels",
                rels(&[("data", "package", "../embeddings/data.xlsx")]),
            ),
        ],
    );
    pptx::read(&with_image(bytes, "ppt/embeddings/data.xlsx", workbook)).unwrap()
}

fn native(p: &Presentation) -> &Chart {
    elements(p)
        .into_iter()
        .find_map(|e| {
            if let Element::Chart(c) = e {
                Some(c.as_ref())
            } else {
                None
            }
        })
        .expect("native chart")
}
fn native_mut(p: &mut Presentation) -> &mut Chart {
    match &mut p.slides[0].elements[0] {
        Element::Chart(c) => c,
        _ => panic!("native chart"),
    }
}
fn workbook(chart: &Chart) -> &[u8] {
    &chart
        .source
        .parts
        .iter()
        .find(|p| p.content_type.ends_with("spreadsheetml.sheet"))
        .unwrap()
        .data
}
fn values(chart: &Chart) -> &ChartValues {
    &chart.data.iter().find(|d| d.role == "val").unwrap().values
}

#[test]
fn native_charts_keep_the_workbook_and_chart_settings_through_typst() {
    let p = imported();
    let original = native(&p);
    assert_eq!(
        values(original),
        &ChartValues::Numbers(vec![Some(2.), Some(4.), None])
    );
    for format in [
        typst_source::SlidePackage::Plain,
        typst_source::SlidePackage::Touying,
    ] {
        let (back, source) = compile_import_with(&p, format);
        assert!(source.contains("chart-start"));
        assert_eq!(workbook(native(&back)), book());
        let bytes = pptx::write(&back).unwrap();
        let files = unzip(&bytes);
        let slide = &files["ppt/slides/slide1.xml"];
        assert!(slide.contains("c:chart"), "{slide}");
        assert!(
            !slide.contains("<p:sp>"),
            "preview must not be exported as duplicate shapes"
        );
        let reread = pptx::read(&bytes).unwrap();
        let back = native(&reread);
        assert_eq!(values(back), values(original));
        assert_eq!(workbook(back), book());
        let root = back
            .source
            .parts
            .iter()
            .find(|p| p.path == back.source.root)
            .unwrap();
        assert_eq!(std::str::from_utf8(&root.data).unwrap(), chart());
        assert!((back.bounds.x - 10.).abs() < 0.01 && (back.bounds.y - 20.).abs() < 0.01);
    }
}

#[test]
fn native_chart_ir_edits_update_named_cells_and_preserve_unrelated_formulas() {
    let mut p = imported();
    let chart = native_mut(&mut p);
    chart
        .data
        .iter_mut()
        .find(|d| d.role == "val")
        .unwrap()
        .values = ChartValues::Numbers(vec![Some(7.), Some(4.), Some(9.)]);
    chart
        .data
        .iter_mut()
        .find(|d| d.role == "cat")
        .unwrap()
        .values = ChartValues::Strings(vec![
        Some("North & East".into()),
        Some("South".into()),
        Some("West".into()),
    ]);
    let (back, _) = compile_import_with(&p, typst_source::SlidePackage::Plain);
    let reread = pptx::read(&pptx::write(&back).unwrap()).unwrap();
    assert_eq!(
        values(native(&reread)),
        &ChartValues::Numbers(vec![Some(7.), Some(4.), Some(9.)])
    );
    let files = unzip(workbook(native(&reread)));
    let xml = &files["xl/worksheets/sheet1.xml"];
    let doc = roxmltree::Document::parse(xml).unwrap();
    let cell = |r| {
        doc.descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "c" && n.attribute("r") == Some(r))
            .unwrap()
    };
    assert_eq!(
        cell("B2")
            .children()
            .find(|n| n.has_tag_name((
                "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
                "v"
            )))
            .unwrap()
            .text(),
        Some("7")
    );
    assert_eq!(
        cell("B4")
            .children()
            .find(|n| n.tag_name().name() == "v")
            .unwrap()
            .text(),
        Some("9")
    );
    assert_eq!(
        cell("C1")
            .children()
            .find(|n| n.tag_name().name() == "f")
            .unwrap()
            .text(),
        Some("1+1")
    );
    assert!(xml.contains("North &amp; East"));
    assert_eq!(files["xl/workbook.xml"], unzip(&book())["xl/workbook.xml"]);
}

#[test]
fn native_chart_dependencies_do_not_collide_between_copies() {
    let mut p = imported();
    let mut second = native(&p).clone();
    second.bounds.x += 100.;
    second
        .data
        .iter_mut()
        .find(|d| d.role == "val")
        .unwrap()
        .values = ChartValues::Numbers(vec![Some(11.), Some(4.), None]);
    p.slides[0].elements.push(Element::Chart(Box::new(second)));
    let bytes = pptx::write(&p).unwrap();
    let back = pptx::read(&bytes).unwrap();
    let charts: Vec<_> = elements(&back)
        .into_iter()
        .filter_map(|e| {
            if let Element::Chart(c) = e {
                Some(c.as_ref())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(charts.len(), 2);
    assert_eq!(
        values(charts[0]),
        &ChartValues::Numbers(vec![Some(2.), Some(4.), None])
    );
    assert_eq!(
        values(charts[1]),
        &ChartValues::Numbers(vec![Some(11.), Some(4.), None])
    );
    assert_ne!(charts[0].source.root, charts[1].source.root);
    assert_ne!(workbook(charts[0]), workbook(charts[1]));
}

#[test]
fn editing_the_generated_chart_asset_updates_the_default_reflow_export() {
    let p = imported();
    let bundle =
        typst_source::write_with_options(&p, "assets", &typst_source::Options::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let title = "Q4 & _x0041_ 😀";
    for asset in &bundle.assets {
        let path = dir.path().join(&asset.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = if asset.path.ends_with(".json") {
            let mut chart: Chart = serde_json::from_slice(&asset.bytes).unwrap();
            chart
                .data
                .iter_mut()
                .find(|d| d.role == "val")
                .unwrap()
                .values = ChartValues::Numbers(vec![Some(12.), None, Some(3.)]);
            chart
                .data
                .iter_mut()
                .find(|d| d.role == "tx")
                .unwrap()
                .values = ChartValues::Strings(vec![Some(title.into())]);
            serde_json::to_vec(&chart).unwrap()
        } else {
            asset.bytes.clone()
        };
        fs::write(path, bytes).unwrap();
    }
    let path = dir.path().join("deck.typ");
    fs::write(&path, &bundle.source).unwrap();
    let world = CompilerWorld::new(&path, None, &[dir.path().join("assets/fonts")], &[]).unwrap();
    let converted = lower::convert(&world.compile().unwrap().0).unwrap();
    assert!(
        converted.diagnostics.is_empty(),
        "{:?}",
        converted.diagnostics
    );
    let output = pptx::write(&converted).unwrap();
    let back = pptx::read(&output).unwrap();
    assert_eq!(
        values(native(&back)),
        &ChartValues::Numbers(vec![Some(12.), None, Some(3.)])
    );
    assert_eq!(
        native(&back)
            .data
            .iter()
            .find(|d| d.role == "tx")
            .unwrap()
            .values,
        ChartValues::Strings(vec![Some(title.into())])
    );
    let files = unzip(workbook(native(&back)));
    assert!(files["xl/worksheets/sheet1.xml"].contains("Q4 &amp; _x005F_x0041_ 😀"));
    assert_eq!(
        unzip(&output)["ppt/slides/slide1.xml"]
            .matches("<c:chart")
            .count(),
        1
    );
}

#[test]
fn native_chart_edits_reject_formula_cells_and_changed_bound_ranges() {
    let mut files = unzip(&book());
    let sheet = files.get_mut("xl/worksheets/sheet1.xml").unwrap();
    *sheet = sheet.replace(
        "<c r=\"B2\"><v>2</v></c>",
        "<c r=\"B2\"><f>C1</f><v>2</v></c>",
    );
    let entries = files
        .iter()
        .map(|(p, v)| (p.as_str(), v.clone()))
        .collect::<Vec<_>>();
    let mut p = imported_with(chart(), &zip(&entries));
    native_mut(&mut p)
        .data
        .iter_mut()
        .find(|d| d.role == "val")
        .unwrap()
        .values = ChartValues::Numbers(vec![Some(8.), Some(4.), None]);
    let error = format!("{:#}", pptx::write(&p).unwrap_err());
    assert!(error.contains("formula cell"), "{error}");

    let mut p = imported();
    native_mut(&mut p)
        .data
        .iter_mut()
        .find(|d| d.role == "val")
        .unwrap()
        .values = ChartValues::Numbers(vec![Some(8.), Some(4.)]);
    let error = format!("{:#}", pptx::write(&p).unwrap_err());
    assert!(error.contains("point count differs"), "{error}");
}

#[test]
fn native_three_dimensional_view_settings_and_unknown_extensions_survive() {
    let xml = chart().replace("pieChart", "pie3DChart").replace("<c:firstSliceAng val=\"35\"/>", "")
        .replace("<c:plotArea>", "<c:view3D><c:rotX val=\"35\"/><c:hPercent val=\"180\"/><c:rotY val=\"50\"/><c:depthPercent val=\"170\"/><c:rAngAx val=\"0\"/><c:perspective val=\"70\"/></c:view3D><c:plotArea>")
        .replace("</c:chartSpace>", "<c:extLst><c:ext uri=\"native-test\"><custom:options xmlns:custom=\"urn:typptx:test\" key=\"preserve\"/></c:ext></c:extLst></c:chartSpace>");
    // view3D inserts a sibling ahead of plotArea, so import the changed source
    // through the reader to derive its new data identities.
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"3D\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"6350000\" cy=\"3810000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    let bytes = fixture(
        &frame,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart1.xml")]),
            ),
            ("ppt/charts/chart1.xml", xml.clone()),
            (
                "ppt/charts/_rels/chart1.xml.rels",
                rels(&[("data", "package", "../embeddings/data.xlsx")]),
            ),
        ],
    );
    let p = pptx::read(&with_image(bytes, "ppt/embeddings/data.xlsx", &book())).unwrap();
    let (back, _) = compile_import_with(&p, typst_source::SlidePackage::Plain);
    let output = pptx::write(&back).unwrap();
    let back = pptx::read(&output).unwrap();
    let c = native(&back);
    assert_eq!(
        c.source
            .parts
            .iter()
            .find(|p| p.path == c.source.root)
            .unwrap()
            .data,
        xml.as_bytes()
    );
}
