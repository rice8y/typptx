use super::*;
const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
fn deck(xml: &str, extended: bool, extra: Vec<(&str, String)>) -> Vec<u8> {
    let ns = if extended { CX } else { C };
    let relation = if extended {
        "http://schemas.microsoft.com/office/2014/relationships/chartEx".to_string()
    } else {
        format!("{R}/chart")
    };
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"6350000\" cy=\"3810000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{ns}\"><c:chart xmlns:c=\"{ns}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    let mut parts = vec![
        (
            "ppt/slides/_rels/slide1.xml.rels",
            format!(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"chart\" Type=\"{relation}\" Target=\"../charts/chart1.xml\"/></Relationships>"
            ),
        ),
        ("ppt/charts/chart1.xml", xml.into()),
    ];
    parts.extend(extra);
    fixture(&frame, parts)
}
fn read(xml: &str, extended: bool) -> Presentation {
    pptx::read(&deck(xml, extended, vec![])).unwrap()
}
fn supported(p: &Presentation) {
    assert!(
        p.diagnostics.iter().all(|d| d.code == "pptx_chart_layout"),
        "{:?}",
        p.diagnostics
    );
    assert!(
        !elements(p)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. }))
    );
}
fn marks(p: &Presentation) -> Vec<&VectorShape> {
    elements(p)
        .into_iter()
        .filter_map(|e| {
            if let Element::Shape(s) = e {
                Some(s)
            } else {
                None
            }
        })
        .collect()
}
fn filled(p: &Presentation) -> Vec<&VectorShape> {
    marks(p).into_iter().filter(|s| s.fill.is_some()).collect()
}
fn text(p: &Presentation) -> String {
    elements(p)
        .into_iter()
        .filter_map(|e| {
            if let Element::Text(t) = e {
                Some(
                    t.paragraphs
                        .iter()
                        .flat_map(|p| &p.runs)
                        .map(|r| r.text.as_str())
                        .collect::<String>(),
                )
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
fn level(values: &[Option<&str>]) -> String {
    format!(
        "<cx:lvl ptCount=\"{}\">{}</cx:lvl>",
        values.len(),
        values
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.map(|v| format!("<cx:pt idx=\"{i}\">{v}</cx:pt>")))
            .collect::<String>()
    )
}
fn extended(
    kind: &str,
    values: &[Option<&str>],
    categories: &[Vec<Option<&str>>],
    layout: &str,
    extra: &str,
) -> String {
    let cats = if categories.is_empty() {
        String::new()
    } else {
        format!(
            "<cx:strDim type=\"cat\">{}</cx:strDim>",
            categories.iter().map(|v| level(v)).collect::<String>()
        )
    };
    format!(
        "<cx:chartSpace xmlns:cx=\"{CX}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><cx:chartData><cx:data id=\"0\">{cats}<cx:numDim type=\"val\">{}</cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId=\"{kind}\"><cx:tx><cx:txData><cx:v>Samples</cx:v></cx:txData></cx:tx><cx:spPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></cx:spPr><cx:dataId val=\"0\"/><cx:layoutPr>{layout}</cx:layoutPr><cx:axisId>1</cx:axisId><cx:axisId>2</cx:axisId></cx:series>{extra}</cx:plotAreaRegion><cx:axis id=\"1\" hidden=\"1\"><cx:catScaling gapWidth=\"0.5\"/></cx:axis><cx:axis id=\"2\" hidden=\"1\"><cx:valScaling min=\"0\" max=\"10\" majorUnit=\"2\"/></cx:axis></cx:plotArea></cx:chart></cx:chartSpace>",
        level(values)
    )
}
fn legacy(kind: &str, series: &str, options: &str, view: &str) -> String {
    format!(
        "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><c:chart>{view}<c:plotArea><c:layout><c:manualLayout><c:x val=\"0.1\"/><c:y val=\"0.1\"/><c:w val=\"0.8\"/><c:h val=\"0.8\"/></c:manualLayout></c:layout><c:{kind}>{options}{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:{kind}><c:catAx><c:axId val=\"1\"/><c:scaling/><c:delete val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling><c:delete val=\"1\"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"
    )
}
#[test]
fn histograms_count_boundary_values_and_obey_the_closed_side() {
    for (closed, expected) in [("r", vec![3., 2.]), ("l", vec![2., 3.])] {
        let xml = extended(
            "clusteredColumn",
            &[Some("0"), Some("1"), Some("2"), Some("3"), Some("4"), None],
            &[],
            &format!(
                "<cx:binning intervalClosed=\"{closed}\"><cx:binCount>2</cx:binCount></cx:binning>"
            ),
            "",
        );
        let p = read(&xml, true);
        supported(&p);
        let bars = filled(&p);
        assert_eq!(bars.len(), 2);
        for (b, count) in bars.iter().zip(expected) {
            assert!((b.bounds.height - count * 25.).abs() < 1e-8);
        }
        compile_import(&p);
    }
}
#[test]
fn histogram_underflow_overflow_and_pareto_preserve_counts() {
    let xml = extended(
        "clusteredColumn",
        &[
            Some("-4"),
            Some("0"),
            Some("1"),
            Some("2"),
            Some("3"),
            Some("9"),
        ],
        &[],
        "<cx:binning underflow=\"0\" overflow=\"3\"><cx:binSize>1</cx:binSize></cx:binning>",
        "<cx:series layoutId=\"paretoLine\" ownerIdx=\"0\"/>",
    );
    let p = read(&xml, true);
    supported(&p);
    assert_eq!(filled(&p).len(), 5);
    assert!(
        (filled(&p)
            .iter()
            .map(|b| b.bounds.height / 25.)
            .sum::<f64>()
            - 6.)
            .abs()
            < 1e-8
    );
    let curve = marks(&p)
        .into_iter()
        .find(|s| s.fill.is_none() && s.commands.len() == 5)
        .unwrap();
    assert!((curve.bounds.y - 30.).abs() < 1e-8);
    assert!(text(&p).contains("100%"));
}
#[test]
fn waterfall_subtotals_reset_running_values_without_merging_duplicate_labels() {
    let xml = extended(
        "waterfall",
        &[Some("5"), Some("-2"), Some("3"), Some("1")],
        &[vec![Some("A"); 4]],
        "<cx:subtotals><cx:idx val=\"2\"/></cx:subtotals>",
        "",
    );
    let p = read(&xml, true);
    supported(&p);
    let bars = filled(&p);
    assert_eq!(bars.len(), 4);
    for (i, (lo, hi)) in [(0., 5.), (3., 5.), (0., 3.), (3., 4.)]
        .into_iter()
        .enumerate()
    {
        assert!((bars[i].bounds.y - (280. - hi * 25.)).abs() < 1e-8);
        assert!((bars[i].bounds.height - (hi - lo) * 25.).abs() < 1e-8);
        if i > 0 {
            assert!(bars[i].bounds.x > bars[i - 1].bounds.x);
        }
    }
    compile_import(&p);
}
#[test]
fn box_quartiles_follow_inclusive_and_exclusive_median_splits() {
    for (method, q1, q3) in [("inclusive", 2., 4.), ("exclusive", 1.5, 6.5)] {
        let xml = extended(
            "boxWhisker",
            &[Some("1"), Some("2"), Some("3"), Some("4"), Some("9")],
            &[vec![Some("Group"); 5]],
            &format!(
                "<cx:visibility meanMarker=\"0\" outliers=\"0\"/><cx:statistics quartileMethod=\"{method}\"/>"
            ),
            "",
        );
        let p = read(&xml, true);
        supported(&p);
        let boxes = filled(&p);
        assert_eq!(boxes.len(), 1);
        assert!((boxes[0].bounds.y - (280. - q3 * 25.)).abs() < 1e-8);
        assert!((boxes[0].bounds.height - (q3 - q1) * 25.).abs() < 1e-8);
    }
}
#[test]
fn modern_hierarchies_and_funnels_are_editable_and_weighted() {
    for kind in ["treemap", "sunburst", "funnel"] {
        let xml = extended(
            kind,
            &[Some("6"), Some("3"), Some("1")],
            &[vec![Some("Root"); 3], vec![Some("A"), Some("B"), Some("C")]],
            "",
            "",
        );
        let p = read(&xml, true);
        supported(&p);
        assert!(filled(&p).len() >= 3);
        assert!(text(&p).contains("A"));
        if kind == "funnel" {
            let bars = filled(&p);
            assert!((bars[0].bounds.width / bars[1].bounds.width - 2.).abs() < 1e-8);
        }
        compile_import(&p);
    }
}
#[test]
fn chartex_invalid_data_and_unsupported_geographic_charts_stay_diagnosed() {
    for (kind, values, layout) in [
        (
            "clusteredColumn",
            vec![Some("1")],
            "<cx:binning><cx:binCount>0</cx:binCount></cx:binning>",
        ),
        ("funnel", vec![Some("-1")], ""),
        ("treemap", vec![Some("NaN")], ""),
        ("regionMap", vec![Some("1")], ""),
    ] {
        let p = read(
            &extended(kind, &values, &[vec![Some("A")]], layout, ""),
            true,
        );
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code.starts_with("unsupported_pptx")),
            "{kind}"
        );
    }
}
#[test]
fn standard_deviation_is_centered_on_the_mean_and_standard_error_on_points() {
    for mode in ["stdDev", "stdErr"] {
        let series=chart_series(&[2.,4.,8.]).replace("</c:ser>",&format!("<c:errBars><c:errValType val=\"{mode}\"/><c:errBarType val=\"both\"/><c:noEndCap val=\"1\"/><c:val val=\"1\"/><c:spPr><a:ln><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:ln></c:spPr></c:errBars></c:ser>"));
        let p = read(&legacy("lineChart", &series, "", ""), false);
        supported(&p);
        let lines: Vec<_> = marks(&p)
            .into_iter()
            .filter(|s| {
                s.stroke.as_ref().is_some_and(|s| {
                    s.paint
                        == Brush::Solid {
                            color: [0, 255, 0, 255],
                        }
                })
            })
            .collect();
        assert_eq!(lines.len(), 3);
        let sd = (28_f64 / 3.).sqrt();
        let amount = if mode == "stdDev" {
            sd
        } else {
            sd / 3_f64.sqrt()
        };
        for (i, l) in lines.iter().enumerate() {
            let center = if mode == "stdDev" {
                14. / 3.
            } else {
                [2., 4., 8.][i]
            };
            assert!((l.bounds.y - (290. - (center + amount) * 24.)).abs() < 1e-8);
        }
    }
}
#[test]
fn smooth_chart_paths_use_editable_cubics_through_data_points() {
    let s = chart_series(&[1., 8., 2., 7.]).replace("</c:ser>", "<c:smooth val=\"1\"/></c:ser>");
    let p = read(&legacy("lineChart", &s, "", ""), false);
    supported(&p);
    assert!(marks(&p).iter().any(|s| {
        s.commands
            .iter()
            .any(|c| matches!(c, PathCommand::Cubic(..)))
    }));
    compile_import(&p);
}
#[test]
fn three_dimensional_and_surface_charts_emit_faces_and_honor_view_rotation() {
    for kind in [
        "bar3DChart",
        "line3DChart",
        "area3DChart",
        "pie3DChart",
        "surfaceChart",
        "surface3DChart",
    ] {
        let s =
            chart_series(&[2., 4., 8.]) + &chart_series(&[8., 4., 2.]).replace("FF0000", "0000FF");
        let a = read(
            &legacy(
                kind,
                &s,
                "",
                "<c:view3D><c:rotX val=\"20\"/><c:rotY val=\"30\"/></c:view3D>",
            ),
            false,
        );
        supported(&a);
        assert!(filled(&a).len() >= 2, "{kind}");
        let b = read(
            &legacy(
                kind,
                &s,
                "",
                "<c:view3D><c:rotX val=\"45\"/><c:rotY val=\"70\"/></c:view3D>",
            ),
            false,
        );
        supported(&b);
        if kind != "surfaceChart" {
            assert_ne!(
                serde_json::to_value(&a).unwrap(),
                serde_json::to_value(&b).unwrap(),
                "{kind}"
            );
        }
        compile_import(&a);
    }
}
#[test]
fn all_three_dimensional_bar_shapes_preserve_native_paths() {
    for shape in [
        "box",
        "cylinder",
        "cone",
        "coneToMax",
        "pyramid",
        "pyramidToMax",
    ] {
        let p = read(
            &legacy(
                "bar3DChart",
                &chart_series(&[2., 4.]),
                &format!("<c:shape val=\"{shape}\"/>"),
                "",
            ),
            false,
        );
        supported(&p);
        assert!(filled(&p).len() >= 12);
    }
}
#[test]
fn of_pie_splits_keep_secondary_data_editable() {
    for kind in ["pie", "bar"] {
        for mode in ["auto", "pos", "val", "percent", "cust"] {
            let extra = format!(
                "<c:ofPieType val=\"{kind}\"/><c:splitType val=\"{mode}\"/><c:splitPos val=\"2\"/><c:custSplit><c:secondPiePt val=\"0\"/><c:secondPiePt val=\"2\"/></c:custSplit><c:secondPieSize val=\"75\"/><c:serLines/>"
            );
            let p = read(
                &legacy(
                    "ofPieChart",
                    &chart_series(&[1., 2., 3., 4., 5.]),
                    &extra,
                    "",
                ),
                false,
            );
            supported(&p);
            assert!(filled(&p).len() >= 5);
            compile_import(&p);
        }
    }
}
#[test]
fn radar_and_stacked_charts_apply_positive_logarithmic_scales() {
    for kind in ["radarChart", "barChart", "lineChart", "areaChart"] {
        let series = chart_series(&[1., 10., 100.]);
        let options = if kind == "radarChart" {
            ""
        } else {
            "<c:grouping val=\"stacked\"/>"
        };
        let xml = legacy(kind, &series, options, "").replace(
            "<c:min val=\"0\"/><c:max val=\"10\"/>",
            "<c:logBase val=\"10\"/><c:min val=\"1\"/><c:max val=\"100\"/>",
        );
        let p = read(&xml, false);
        supported(&p);
        assert!(!marks(&p).is_empty());
        compile_import(&p);
    }
}

fn workbook() -> Vec<u8> {
    let ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let parts = vec![
        (
            "_rels/.rels",
            rels(&[("book", "officeDocument", "xl/workbook.xml")]),
        ),
        (
            "xl/workbook.xml",
            format!(
                "<workbook xmlns=\"{ns}\" xmlns:r=\"{R}\"><workbookPr date1904=\"1\"/><sheets><sheet name=\"Data's\" sheetId=\"1\" r:id=\"sheet\"/></sheets><definedNames><definedName name=\"Values\">'Data''s'!$B$1:$B$3</definedName></definedNames></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            rels(&[
                ("sheet", "worksheet", "worksheets/sheet1.xml"),
                ("strings", "sharedStrings", "sharedStrings.xml"),
                ("styles", "styles", "styles.xml"),
            ]),
        ),
        (
            "xl/sharedStrings.xml",
            format!("<sst xmlns=\"{ns}\"><si><t>_x005F_x0041_</t></si></sst>"),
        ),
        (
            "xl/styles.xml",
            format!(
                "<styleSheet xmlns=\"{ns}\"><cellXfs count=\"2\"><xf numFmtId=\"0\"/><xf numFmtId=\"14\"/></cellXfs></styleSheet>"
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                "<worksheet xmlns=\"{ns}\"><sheetData><row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><v>2</v></c><c r=\"C1\" s=\"1\"><v>0</v></c></row><row r=\"2\"><c r=\"A2\" t=\"inlineStr\"><is><t>Beta</t></is></c><c r=\"B2\"><f>B1*2</f><v>4</v></c><c r=\"C2\" s=\"1\"><v>1</v></c></row><row r=\"3\"><c r=\"A3\" t=\"inlineStr\"><is><t>Gamma</t></is></c><c r=\"B3\"><f>UNKNOWN()</f></c><c r=\"C3\" s=\"1\"><v>2</v></c></row></sheetData></worksheet>"
            ),
        ),
    ];
    for (n, s) in parts {
        zip.start_file(n, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(s.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn with_book(xml: &str, extended: bool) -> Presentation {
    let relation = rels(&[("book", "package", "../embeddings/data.xlsx")]);
    let bytes = deck(
        xml,
        extended,
        vec![("ppt/charts/_rels/chart1.xml.rels", relation)],
    );
    let bytes = with_image(bytes, "ppt/embeddings/data.xlsx", &workbook());
    pptx::read(&bytes).unwrap()
}
#[test]
fn absent_legacy_caches_read_stored_workbook_values_and_decode_strings_once() {
    let s = "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:cat><c:strRef><c:f>'Data''s'!$A$1:$A$3</c:f></c:strRef></c:cat><c:val><c:numRef><c:f>Values</c:f></c:numRef></c:val></c:ser>";
    let xml = legacy("barChart", s, "", "")
        .replace(
            "</c:chartSpace>",
            "<c:externalData r:id=\"book\"/></c:chartSpace>",
        )
        .replace("<c:delete val=\"1\"/>", "<c:delete val=\"0\"/>");
    let p = with_book(&xml, false);
    supported(&p);
    assert!(text(&p).contains("_x0041_"));
    assert!(text(&p).contains("Beta"));
    let bars = filled(&p);
    assert_eq!(bars.len(), 2);
    assert!((bars[1].bounds.height / bars[0].bounds.height - 2.).abs() < 1e-8);
    compile_import(&p);
    // A saved cache wins over later spreadsheet changes.
    let cached=xml.replace("<c:f>Values</c:f>","<c:f>Values</c:f><c:numCache><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>9</c:v></c:pt></c:numCache>");
    let p = with_book(&cached, false);
    supported(&p);
    assert_eq!(filled(&p).len(), 1);
    assert!((filled(&p)[0].bounds.height - 216.).abs() < 1e-8);
}
#[test]
fn absent_chartex_dimensions_read_embedded_workbook_columns() {
    let mut xml = extended("funnel", &[Some("1")], &[vec![Some("A")]], "", "");
    xml = xml.replace(
        &format!(
            "<cx:numDim type=\"val\">{}</cx:numDim>",
            level(&[Some("1")])
        ),
        "<cx:numDim type=\"val\"><cx:f>Values</cx:f></cx:numDim>",
    );
    xml = xml.replace(
        &format!(
            "<cx:strDim type=\"cat\">{}</cx:strDim>",
            level(&[Some("A")])
        ),
        "<cx:strDim type=\"cat\"><cx:f>'Data''s'!A1:A3</cx:f></cx:strDim>",
    );
    xml = xml.replace(
        "<cx:chartData>",
        "<cx:chartData><cx:externalData r:id=\"book\"/>",
    );
    let p = with_book(&xml, true);
    supported(&p);
    assert_eq!(filled(&p).len(), 2);
    assert!(text(&p).contains("_x0041_"));
}
#[test]
fn recovered_workbook_dates_keep_the_charts_epoch_and_number_format() {
    let s = "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:cat><c:numRef><c:f>'Data''s'!C1:C3</c:f></c:numRef></c:cat><c:val><c:numRef><c:f>Values</c:f></c:numRef></c:val></c:ser>";
    let xml = legacy("barChart", s, "", "")
        .replace(
            "</c:chartSpace>",
            "<c:externalData r:id=\"book\"/></c:chartSpace>",
        )
        .replace("<c:delete val=\"1\"/>", "<c:delete val=\"0\"/>");
    let p = with_book(&xml, false);
    supported(&p);
    assert!(text(&p).contains("01-01-04"), "{}", text(&p));
}
#[test]
fn percent_stacked_errors_normalize_with_the_same_category_total() {
    let series = |factor: f64| {
        chart_series(&[2.*factor,4.*factor]).replace("</c:ser>",&format!("<c:errBars><c:errValType val=\"fixedVal\"/><c:errBarType val=\"minus\"/><c:noEndCap val=\"1\"/><c:val val=\"{}\"/><c:spPr><a:ln><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:ln></c:spPr></c:errBars></c:ser>",factor))+&chart_series(&[2.*factor,6.*factor])
    };
    let read = |factor| {
        read(
            &legacy(
                "barChart",
                &series(factor),
                "<c:grouping val=\"percentStacked\"/>",
                "",
            )
            .replace("<c:max val=\"10\"/>", "<c:max val=\"1\"/>"),
            false,
        )
    };
    let p = read(1.);
    let q = read(10.);
    supported(&p);
    supported(&q);
    let bounds = |p: &Presentation| {
        marks(p)
            .into_iter()
            .filter(|s| {
                s.stroke.as_ref().is_some_and(|s| {
                    s.paint
                        == Brush::Solid {
                            color: [0, 255, 0, 255],
                        }
                })
            })
            .map(|s| s.bounds)
            .collect::<Vec<_>>()
    };
    let bars = bounds(&p);
    assert_eq!(bars.len(), 2);
    assert!((bars[0].height - 60.).abs() < 1e-8);
    assert!((bars[1].height - 24.).abs() < 1e-8);
    assert_eq!(bars, bounds(&q));
}
#[test]
fn histogram_requested_bin_count_includes_underflow_and_overflow() {
    let xml = extended(
        "clusteredColumn",
        &[Some("0"), Some("1"), Some("2"), Some("3"), Some("4")],
        &[],
        "<cx:binning underflow=\"1\" overflow=\"3\"><cx:binCount>3</cx:binCount></cx:binning>",
        "",
    );
    let p = read(&xml, true);
    supported(&p);
    let bars = filled(&p);
    assert_eq!(bars.len(), 3);
    for (b, n) in bars.iter().zip([2., 2., 1.]) {
        assert!((b.bounds.height - 25. * n).abs() < 1e-8);
    }
}

#[test]
fn native_chartex_data_survives_typst_and_pptx_export() {
    let xml = extended(
        "funnel",
        &[Some("8"), Some("3")],
        &[vec![Some("A"), Some("B")]],
        "",
        "",
    );
    let p = read(&xml, true);
    let (back, _) = compile_import_with(&p, typst_source::SlidePackage::Plain);
    let output = pptx::write(&back).unwrap();
    let reread = pptx::read(&output).unwrap();
    supported(&reread);
    let chart = elements(&reread)
        .into_iter()
        .find_map(|e| {
            if let Element::Chart(c) = e {
                Some(c)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(chart.source.namespace, CX);
    assert_eq!(
        chart.data.iter().find(|d| d.role == "val").unwrap().values,
        ChartValues::Numbers(vec![Some(8.), Some(3.)])
    );
    assert_eq!(
        chart
            .source
            .parts
            .iter()
            .find(|p| p.path == chart.source.root)
            .unwrap()
            .data,
        xml.as_bytes()
    );
}
