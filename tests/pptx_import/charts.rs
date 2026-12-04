use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const C15: &str = "http://schemas.microsoft.com/office/drawing/2012/chart";
const AXES: &str = "<c:catAx><c:axId val=\"1\"/><c:axPos val=\"b\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling><c:axPos val=\"l\"/></c:valAx>";
const IDS: &str = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";

fn read(plot: &str, settings: &str, root: &str) -> Presentation {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"6350000\" cy=\"3810000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    pptx::read(&fixture(&frame, vec![
        ("ppt/slides/_rels/slide1.xml.rels", rels(&[("chart", "chart", "../charts/chart.xml")])),
        ("ppt/charts/chart.xml", format!("<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\" xmlns:c15=\"{C15}\">{root}<c:chart><c:plotArea>{plot}</c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend>{settings}</c:chart></c:chartSpace>")),
    ])).unwrap()
}

fn signature(p: &Presentation) -> serde_json::Value {
    serde_json::to_value(preview_elements(p)).unwrap()
}

fn series(extra: &str) -> String {
    chart_series(&[2., 4., 3.]).replace("</c:ser>", &format!("{extra}</c:ser>"))
}

fn rich(value: &str) -> String {
    format!(
        "<c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"1200\"/><a:t>{value}</a:t></a:r></a:p></c:rich></c:tx>"
    )
}

fn all_runs(p: &Presentation) -> Vec<&Run> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs)
        .collect()
}

#[test]
fn chart_kerning_defaults_and_inherited_thresholds_use_label_size() {
    let tx = |props: &str| {
        format!(
            "<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr {props}/></a:pPr><a:endParaRPr/></a:p></c:txPr>"
        )
    };
    for size in [800, 1200, 2400] {
        for (kern, threshold) in [("", 1200), (" kern=\"0\"", 0), (" kern=\"2000\"", 2000)] {
            let p = read(
                &format!(
                    "<c:barChart>{}{IDS}</c:barChart>{}",
                    series(""),
                    AXES.replace(
                        "<c:valAx>",
                        &format!("<c:valAx>{}", tx(&format!("sz=\"{size}\"")))
                    )
                ),
                "",
                &tx(&format!("sz=\"1000\"{kern}")),
            );
            let label = all_runs(&p).into_iter().find(|r| r.text == "0").unwrap();
            assert_eq!(label.style.size, size as f64 / 100.);
            assert_eq!(
                label.style.kerning,
                threshold > 0 && size >= threshold,
                "{size} {kern}"
            );
        }
    }
    let p = read(
        &format!("<c:barChart>{}{IDS}</c:barChart>{AXES}", series("")),
        "",
        "",
    );
    for run in all_runs(&p) {
        assert_eq!(run.style.size, 10.);
        assert!(!run.style.kerning);
    }
}

#[test]
fn chart_boolean_elements_default_to_true_only_when_present() {
    for key in ["showVal", "varyColors", "delete", "date1904", "noEndCap"] {
        let probe = |attribute: Option<&str>| {
            let element = attribute.map_or(String::new(), |a| format!("<c:{key}{a}/>"));
            let mut s = series("");
            let mut axis = AXES.to_string();
            let mut options = String::new();
            let mut root = String::new();
            match key {
                "showVal" => options = format!("<c:dLbls>{element}</c:dLbls>"),
                "varyColors" => options = element,
                "delete" => axis = axis.replace("<c:catAx>", &format!("<c:catAx>{element}")),
                "date1904" => {
                    let start = s.find("<c:cat>").unwrap();
                    let end = s.find("</c:cat>").unwrap() + "</c:cat>".len();
                    s.replace_range(start..end, "<c:cat><c:numLit><c:formatCode>yyyy-mm-dd</c:formatCode><c:pt idx=\"0\"><c:v>45000</c:v></c:pt></c:numLit></c:cat>");
                    root = element;
                }
                _ => {
                    s = series(&format!(
                        "<c:errBars><c:errBarType val=\"both\"/><c:errValType val=\"fixedVal\"/>{element}<c:val val=\"1\"/></c:errBars>"
                    ))
                }
            }
            read(
                &format!("<c:barChart>{s}{options}{IDS}</c:barChart>{axis}"),
                "",
                &root,
            )
        };
        assert_eq!(
            signature(&probe(Some(""))),
            signature(&probe(Some(" val=\"1\""))),
            "{key}"
        );
        assert_eq!(
            signature(&probe(None)),
            signature(&probe(Some(" val=\"0\""))),
            "{key}"
        );
        assert_ne!(
            signature(&probe(None)),
            signature(&probe(Some(""))),
            "{key}"
        );
    }
}

#[test]
fn chart_default_names_use_point_numbers_and_series_index() {
    let mut s = series("")
        .replace("<c:idx val=\"0\"/>", "<c:idx val=\"7\"/>")
        .replace("<c:tx><c:v>Revenue</c:v></c:tx>", "");
    let start = s.find("<c:cat>").unwrap();
    let end = s.find("</c:cat>").unwrap() + "</c:cat>".len();
    s.replace_range(start..end, "");
    let p = read(&format!("<c:barChart>{s}{IDS}</c:barChart>{AXES}"), "", "");
    let texts: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(
                t.paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .map(|r| r.text.as_str())
                    .collect::<String>(),
            ),
            _ => None,
        })
        .collect();
    for value in ["1", "2", "3", "Series 8"] {
        assert!(texts.iter().any(|t| t == value), "{texts:?}");
    }
    assert!(!texts.iter().any(|t| t == "Series 1"));
}

#[test]
fn chart_cached_strings_decode_xstring_once() {
    // Exercise a UTF-16 surrogate pair with a glyph from a bundled font so
    // roundtripping does not depend on the host's emoji fonts or embedding rights.
    let s = series("")
        .replace("Revenue", "Series_x005F_x0041_")
        .replace("Category 0", "_x005F_x0041_")
        .replace("Category 1", "A_x000D_B")
        .replace("Category 2", "_xD835__xDC00_");
    let p = read(
        &format!("<c:barChart>{s}{IDS}</c:barChart>{AXES}"),
        "",
        "<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr><a:latin typeface=\"New Computer Modern Math\"/></a:defRPr></a:pPr><a:endParaRPr/></a:p></c:txPr>",
    );
    let value = text(&p);
    for expected in ["_x0041_", "A\rB", "𝐀", "Series_x0041_"] {
        assert!(value.contains(expected), "{value:?}");
    }
    assert!(!value.contains("_x005F_"));
    let back = compile_import(&p).0;
    let value = text(&back);
    for expected in ["_x0041_", "𝐀", "Series_x0041_"] {
        assert!(value.contains(expected), "{value:?}");
    }
    assert!(
        all_runs(&back)
            .iter()
            .all(|r| r.style.font == "New Computer Modern Math")
    );
}

#[test]
fn chart_titles_custom_labels_and_cached_ranges_survive_roundtrip() {
    let labels = format!(
        "<c:dLbls><c:dLbl><c:idx val=\"0\"/>{}</c:dLbl><c:dLbl><c:idx val=\"1\"/><c:delete/></c:dLbl><c:showVal val=\"0\"/><c:extLst><c:ext uri=\"range\"><c15:showDataLabelsRange/></c:ext></c:extLst></c:dLbls>",
        rich("CUSTOM_LABEL")
    );
    let range = "<c:extLst><c:ext uri=\"range\"><c15:datalabelsRange><c15:dlblRangeCache><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>REPLACED</c:v></c:pt><c:pt idx=\"1\"><c:v>DELETED</c:v></c:pt><c:pt idx=\"2\"><c:v>CACHED_x005F_x0041_</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>";
    let s = series(&(labels + range));
    let axes = AXES
        .replace(
            "</c:catAx>",
            &format!("<c:title>{}</c:title></c:catAx>", rich("CATEGORY_AXIS")),
        )
        .replace(
            "</c:valAx>",
            &format!("<c:title>{}</c:title></c:valAx>", rich("VALUE_AXIS")),
        );
    let p = read(&format!("<c:barChart>{s}{IDS}</c:barChart>{axes}"), "", "");
    for p in [&p, &compile_import(&p).0] {
        let value = text(p);
        for expected in [
            "CUSTOM_LABEL",
            "CACHED_x0041_",
            "CATEGORY_AXIS",
            "VALUE_AXIS",
        ] {
            assert!(value.contains(expected), "{expected}: {value}");
        }
        assert!(!value.contains("DELETED") && !value.contains("REPLACED"));
    }
}

#[test]
fn filtered_chart_series_do_not_trigger_visible_feature_diagnostics() {
    let baseline = read(
        &format!("<c:lineChart>{}{IDS}</c:lineChart>{AXES}", series("")),
        "",
        "",
    );
    for feature in [
        "<c:trendline><c:trendlineType val=\"linear\"/></c:trendline>",
        "<c:spPr><a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"000000\"/></a:gs><a:gs pos=\"100000\"><a:srgbClr val=\"FFFFFF\"/></a:gs></a:gsLst><a:path path=\"rect\"/></a:gradFill></c:spPr>",
    ] {
        let hidden = format!(
            "<c:extLst><c:ext uri=\"filtered\"><c15:filteredLineSeries>{}</c15:filteredLineSeries></c:ext></c:extLst>",
            series(feature)
                .replace("<c:ser>", "<c15:ser>")
                .replace("</c:ser>", "</c15:ser>")
        );
        let p = read(
            &format!(
                "<c:lineChart>{}{IDS}{hidden}</c:lineChart>{AXES}",
                series("")
            ),
            "",
            "",
        );
        assert_eq!(signature(&p), signature(&baseline));
        assert_eq!(
            p.diagnostics.len(),
            baseline.diagnostics.len(),
            "{:?}",
            p.diagnostics
        );
    }
    let visible = read(
        &format!(
            "<c:lineChart>{}{IDS}</c:lineChart>{AXES}",
            series("<c:trendline><c:trendlineType val=\"linear\"/></c:trendline>")
        ),
        "",
        "",
    );
    assert!(
        !visible
            .diagnostics
            .iter()
            .any(|d| d.code == "unsupported_pptx_chart")
    );
}

#[test]
fn doughnut_rings_retain_every_series_and_small_holes() {
    for hole in [1., 9., 10., 90.] {
        let s = series("");
        let second = s.replace("FF0000", "0000FF").replace("Revenue", "Second");
        let p = read(
            &format!(
                "<c:doughnutChart><c:varyColors val=\"0\"/>{s}{second}<c:holeSize val=\"{hole}\"/></c:doughnutChart>"
            ),
            "",
            "",
        );
        let shapes: Vec<_> = elements(&p)
            .into_iter()
            .filter_map(|e| match e {
                Element::Shape(s) if s.commands.len() > 20 && s.fill.is_some() => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(shapes.len(), 6);
        for (index, shape) in shapes.iter().enumerate() {
            let radii: Vec<_> = shape
                .commands
                .iter()
                .filter_map(|cmd| match cmd {
                    PathCommand::Move(p) | PathCommand::Line(p) => Some(
                        (p[0] + shape.bounds.x - 260.).hypot(p[1] + shape.bounds.y - 153.5)
                            / 109.35,
                    ),
                    _ => None,
                })
                .collect();
            let inner = radii.iter().copied().fold(f64::INFINITY, f64::min);
            let outer = radii.iter().copied().fold(0., f64::max);
            let boundary = (1. + hole / 100.) / 2.;
            let (expected_inner, expected_outer, color) = if index < 3 {
                (hole / 100., boundary, [255, 0, 0, 255])
            } else {
                (boundary, 1., [0, 0, 255, 255])
            };
            assert!(
                (inner - expected_inner).abs() < 1e-8 && (outer - expected_outer).abs() < 1e-8,
                "{index}: {inner}..{outer}"
            );
            assert_eq!(shape.fill, Some(Brush::Solid { color }));
        }
        let pie = read(&format!("<c:pieChart>{s}{second}</c:pieChart>"), "", "");
        assert_eq!(
            elements(&pie)
                .into_iter()
                .filter(
                    |e| matches!(e, Element::Shape(s) if s.commands.len() > 20 && s.fill.is_some())
                )
                .count(),
            3
        );
    }
}

#[test]
fn chart_blank_values_follow_plot_type_rules() {
    for kind in ["lineChart", "areaChart"] {
        for grouping in ["standard", "stacked", "percentStacked"] {
            let s = series("").replace("<c:pt idx=\"1\"><c:v>4</c:v></c:pt>", "");
            let plot =
                format!("<c:{kind}><c:grouping val=\"{grouping}\"/>{s}{IDS}</c:{kind}>{AXES}");
            let probe = |mode: &str| {
                read(
                    &plot,
                    &if mode.is_empty() {
                        String::new()
                    } else {
                        format!("<c:dispBlanksAs val=\"{mode}\"/>")
                    },
                    "",
                )
            };
            if grouping != "standard" {
                let zero = signature(&probe("zero"));
                for mode in ["", "gap", "span", "zero"] {
                    assert_eq!(signature(&probe(mode)), zero, "{kind} {grouping} {mode}");
                }
            } else {
                assert_eq!(signature(&probe("")), signature(&probe("gap")));
                if kind == "areaChart" {
                    assert_eq!(signature(&probe("span")), signature(&probe("gap")));
                } else {
                    assert_ne!(signature(&probe("span")), signature(&probe("gap")));
                }
            }
        }
    }
}

#[test]
fn chart_series_keep_office_xml_order_when_order_values_disagree() {
    let s = series("");
    let other = s.replace("Revenue", "Other").replace("FF0000", "0000FF");
    let a = read(
        &format!("<c:barChart>{s}{other}{IDS}</c:barChart>{AXES}"),
        "",
        "",
    );
    let b = read(
        &format!(
            "<c:barChart>{}{other}{IDS}</c:barChart>{AXES}",
            s.replace("<c:order val=\"0\"/>", "<c:order val=\"7\"/>")
        ),
        "",
        "",
    );
    let c = read(
        &format!("<c:barChart>{other}{s}{IDS}</c:barChart>{AXES}"),
        "",
        "",
    );
    assert_eq!(signature(&a), signature(&b));
    assert_ne!(signature(&a), signature(&c));
}
