use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const LEAVES: &[(usize, &str)] = &[
    (0, "Jan"),
    (1, "Feb"),
    (2, "Mar"),
    (3, "Apr"),
    (4, "May"),
    (5, "Jun"),
];
const PARENTS: &[(usize, &str)] = &[(0, "North"), (3, "South")];
const GREEN: Brush = Brush::Solid {
    color: [0, 128, 0, 255],
};
const BLUE: Brush = Brush::Solid {
    color: [68, 114, 196, 255],
};
const MANUAL: &str = "<c:layout><c:manualLayout><c:x val=\"0.2\"/><c:y val=\"0.2\"/><c:w val=\"0.7\"/><c:h val=\"0.55\"/></c:manualLayout></c:layout>";

fn categories(levels: &[&[(usize, &str)]]) -> String {
    let levels = levels
        .iter()
        .map(|level| {
            format!(
                "<c:lvl>{}</c:lvl>",
                level
                    .iter()
                    .map(|(i, value)| format!("<c:pt idx=\"{i}\"><c:v>{value}</c:v></c:pt>"))
                    .collect::<String>()
            )
        })
        .collect::<String>();
    format!(
        "<c:multiLvlStrRef><c:f>Sheet1!A1:C6</c:f><c:multiLvlStrCache><c:ptCount val=\"6\"/>{levels}</c:multiLvlStrCache></c:multiLvlStrRef>"
    )
}

fn xml(categories: &str) -> String {
    let values = [2., 5., 4., 8., 7., 9.]
        .iter()
        .enumerate()
        .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
        .collect::<String>();
    let tx = "<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1200\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill><a:latin typeface=\"Arial\"/></a:defRPr></a:pPr><a:endParaRPr/></a:p></c:txPr>";
    format!(
        "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\"><c:chart><c:plotArea>{MANUAL}<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>Data</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"4472C4\"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:cat>{categories}</c:cat><c:val><c:numLit><c:ptCount val=\"6\"/>{values}</c:numLit></c:val></c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart><c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:tickLblPos val=\"nextTo\"/><c:spPr><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"008000\"/></a:solidFill></a:ln></c:spPr>{tx}<c:crossAx val=\"2\"/><c:crosses val=\"autoZero\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:max val=\"10\"/><c:min val=\"0\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/><c:crossBetween val=\"between\"/></c:valAx></c:plotArea></c:chart>{tx}</c:chartSpace>"
    )
}

fn read(source: &str) -> Presentation {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"635000\" y=\"508000\"/><a:ext cx=\"7620000\" cy=\"5080000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    pptx::read(&fixture(
        &frame,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart.xml")]),
            ),
            ("ppt/charts/chart.xml", source.to_owned()),
        ],
    ))
    .unwrap()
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
            .any(|e| matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
    );
}
fn labels(p: &Presentation) -> Vec<(String, &TextBlock)> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some((
                t.paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .map(|r| r.text.as_str())
                    .collect(),
                t,
            )),
            _ => None,
        })
        .collect()
}
fn bounds(p: &Presentation, value: &str) -> Rect {
    labels(p)
        .into_iter()
        .find(|(s, _)| s == value)
        .unwrap_or_else(|| panic!("missing {value}: {:?}", labels(p)))
        .1
        .bounds
}
fn shapes(p: &Presentation, painted: bool) -> Vec<&VectorShape> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s)
                if if painted {
                    s.fill.as_ref() == Some(&BLUE)
                } else {
                    s.stroke.as_ref().is_some_and(|s| s.paint == GREEN)
                } =>
            {
                Some(s)
            }
            _ => None,
        })
        .collect()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}
fn center(r: Rect) -> [f64; 2] {
    [r.x + r.width / 2., r.y + r.height / 2.]
}

#[test]
fn sparse_parent_categories_span_their_children_and_keep_marks_editable() {
    let p = read(&xml(&categories(&[LEAVES, PARENTS])));
    supported(&p);
    assert_eq!(shapes(&p, true).len(), 6);
    for (i, (_, name)) in LEAVES.iter().enumerate() {
        near(center(bounds(&p, name))[0], 205. + 70. * i as f64);
    }
    let north = bounds(&p, "North");
    let south = bounds(&p, "South");
    near(center(north)[0], 275.);
    near(center(south)[0], 485.);
    near(north.width, 210.);
    assert!(north.y >= bounds(&p, "Jan").bottom());
    // One axis line, two group separators and three shared boundaries.
    assert_eq!(shapes(&p, false).len(), 6);
}

#[test]
fn three_levels_preserve_order_distinct_names_and_spans() {
    let p = read(&xml(&categories(&[
        LEAVES,
        &[(0, "Q1"), (2, "Q2"), (3, "Q1"), (5, "Q2")],
        &[(0, "2025"), (3, "2026")],
    ])));
    supported(&p);
    let q1: Vec<_> = labels(&p)
        .into_iter()
        .filter(|(s, _)| s == "Q1")
        .map(|(_, t)| t.bounds)
        .collect();
    assert_eq!(q1.len(), 2);
    near(center(q1[0])[0], 240.);
    near(center(q1[1])[0], 450.);
    near(center(bounds(&p, "2025"))[0], 275.);
    assert!(bounds(&p, "2025").y >= q1[0].bottom());
}

#[test]
fn equal_parent_labels_remain_separate_groups() {
    let p = read(&xml(&categories(&[LEAVES, &[(0, "North"), (3, "North")]])));
    supported(&p);
    let names: Vec<_> = labels(&p)
        .into_iter()
        .filter(|(s, _)| s == "North")
        .collect();
    assert_eq!(names.len(), 2);
    near(names[0].1.bounds.width, 210.);
    near(names[1].1.bounds.width, 210.);
    assert_eq!(shapes(&p, false).len(), 6);
}

#[test]
fn explicit_blanks_end_parent_spans_and_missing_leaves_keep_their_slots() {
    let category = categories(&[
        &[(0, "Jan"), (2, "Mar"), (5, "Jun")],
        &[(0, "North"), (2, ""), (4, "South")],
    ]);
    let p = read(&xml(&category));
    supported(&p);
    near(bounds(&p, "North").width, 140.);
    near(center(bounds(&p, "Jun"))[0], 555.);
    assert_eq!(shapes(&p, true).len(), 6);
    assert!(!labels(&p).iter().any(|(s, _)| s == "Feb"));
    let flat = read(&xml(&category).replace("</c:catAx>", "<c:noMultiLvlLbl/></c:catAx>"));
    supported(&flat);
    for name in ["North Jan", "North", "Mar", "South", "South Jun"] {
        bounds(&flat, name);
    }
    assert!(!labels(&flat).iter().any(|(s, _)| s == "North Mar"));
}

#[test]
fn flat_label_switch_preserves_complete_category_names_and_boolean_default() {
    let source = xml(&categories(&[LEAVES, PARENTS]));
    let absent = read(&source);
    let disabled = read(&source.replace("</c:catAx>", "<c:noMultiLvlLbl val=\"0\"/></c:catAx>"));
    assert_eq!(preview_elements(&absent), preview_elements(&disabled));
    let enabled = read(&source.replace("</c:catAx>", "<c:noMultiLvlLbl val=\"1\"/></c:catAx>"));
    let implied = read(&source.replace("</c:catAx>", "<c:noMultiLvlLbl/></c:catAx>"));
    assert_eq!(preview_elements(&enabled), preview_elements(&implied));
    supported(&enabled);
    assert_eq!(labels(&enabled).len(), 6);
    bounds(&enabled, "North Jan");
    bounds(&enabled, "South Jun");
    assert_eq!(shapes(&enabled, false).len(), 1);
}

#[test]
fn reversed_and_horizontal_axes_keep_labels_with_their_data_groups() {
    let source = xml(&categories(&[LEAVES, PARENTS]));
    for horizontal in [false, true] {
        for reverse in [false, true] {
            let mut s = source.clone();
            if horizontal {
                s = s
                    .replace("barDir val=\"col\"", "barDir val=\"bar\"")
                    .replace("<c:axPos val=\"b\"/>", "<c:axPos val=\"l\"/>");
            }
            if reverse {
                s = s.replace("orientation val=\"minMax\"", "orientation val=\"maxMin\"");
            }
            let p = read(&s);
            supported(&p);
            let marks = shapes(&p, true);
            for (i, (_, name)) in LEAVES.iter().enumerate() {
                let index = usize::from(horizontal);
                let label_center = if horizontal {
                    bounds(&p, name).y + 12. * 1.2 / 2.
                } else {
                    center(bounds(&p, name))[0]
                };
                near(label_center, center(marks[i].bounds)[index]);
            }
            let north = bounds(&p, "North");
            let south = bounds(&p, "South");
            assert_eq!(
                if horizontal {
                    north.y < south.y
                } else {
                    north.x < south.x
                },
                !reverse
            );
        }
    }
}

#[test]
fn high_labels_move_all_tiers_to_the_opposite_side() {
    let source = xml(&categories(&[LEAVES, PARENTS]));
    let p = read(&source.replace("tickLblPos val=\"nextTo\"", "tickLblPos val=\"high\""));
    supported(&p);
    assert!(bounds(&p, "North").bottom() <= bounds(&p, "Jan").y);
    assert!(bounds(&p, "Jan").bottom() <= 120.);
    // The horizontal group dividers must fall between the two rows of ink.
    let parent = bounds(&p, "North");
    let leaf = bounds(&p, "Jan");
    for guide in shapes(&p, false)
        .into_iter()
        .filter(|s| s.bounds.width > 0. && s.bounds.height == 0. && s.bounds.y < 120.)
    {
        assert!(guide.bounds.y > parent.y + 12. * 1.2);
        assert!(guide.bounds.y < leaf.y);
    }
    let p = read(
        &source
            .replace("barDir val=\"col\"", "barDir val=\"bar\"")
            .replace("tickLblPos val=\"nextTo\"", "tickLblPos val=\"high\""),
    );
    supported(&p);
    assert!(bounds(&p, "Jan").x >= 590.);
    assert!(bounds(&p, "North").x >= bounds(&p, "Jan").right());
}

#[test]
fn on_tick_area_axis_keeps_endpoint_labels_on_the_data_points() {
    let source = xml(&categories(&[LEAVES, PARENTS]))
        .replace("barChart", "areaChart")
        .replace("<c:barDir val=\"col\"/>", "")
        .replace("clustered", "standard")
        .replace(
            "crossBetween val=\"between\"",
            "crossBetween val=\"midCat\"",
        );
    for reverse in [false, true] {
        let source = if reverse {
            source.replace("orientation val=\"minMax\"", "orientation val=\"maxMin\"")
        } else {
            source.clone()
        };
        let p = read(&source);
        supported(&p);
        for (i, (_, name)) in LEAVES.iter().enumerate() {
            let i = if reverse { 5 - i } else { i };
            near(center(bounds(&p, name))[0], 170. + 84. * i as f64);
        }
        near(bounds(&p, "North").width, 210.);
        near(bounds(&p, "South").width, 210.);
        let stems: Vec<_> = shapes(&p, false)
            .into_iter()
            .filter(|s| s.bounds.width == 0. && s.bounds.height > 0.)
            .collect();
        // The two endpoint labels sit on the plot boundary. Only the divider
        // between groups may cross the leaf row, not those outer boundaries.
        assert_eq!(stems.len(), 1);
        near(stems[0].bounds.x, 380.);
    }
}

#[test]
fn horizontal_multiline_labels_center_all_lines_on_the_category() {
    let source = xml(&categories(&[
        &[(0, "January\n2026"), (1, "February\n2026")],
        PARENTS,
    ]))
    .replace("barDir val=\"col\"", "barDir val=\"bar\"")
    .replace("<c:axPos val=\"b\"/>", "<c:axPos val=\"l\"/>");
    let p = read(&source);
    supported(&p);
    let marks = shapes(&p, true);
    for (i, name) in ["January\n2026", "February\n2026"].iter().enumerate() {
        near(bounds(&p, name).y + 12. * 1.2, center(marks[i].bounds)[1]);
    }
}

#[test]
fn shared_axis_uses_the_hierarchy_from_a_later_series() {
    let cat = categories(&[LEAVES, PARENTS]);
    let source = xml(&cat).replace(MANUAL, "");
    let start = source.find("<c:ser>").unwrap();
    let end = source.find("</c:ser>").unwrap() + "</c:ser>".len();
    let mut extra = source[start..end].to_owned();
    extra = extra.replace("<c:idx val=\"0\"/>", "<c:idx val=\"1\"/>");
    extra = extra.replace("<c:order val=\"0\"/>", "<c:order val=\"1\"/>");
    let mut plain_first = source.clone();
    plain_first.replace_range(
        start..end,
        &source[start..end].replace(&format!("<c:cat>{cat}</c:cat>"), ""),
    );
    let p = read(&plain_first.replace("</c:barChart>", &format!("{extra}</c:barChart>")));
    supported(&p);
    let expected = read(&source);
    for name in ["North", "South", "Jan", "Jun"] {
        assert_eq!(bounds(&p, name), bounds(&expected, name));
        assert_eq!(labels(&p).iter().filter(|(s, _)| s == name).count(), 1);
    }
    assert_eq!(shapes(&p, true).len(), 12);
}

#[test]
fn pie_legends_and_data_labels_keep_complete_category_names() {
    let source = xml(&categories(&[LEAVES, PARENTS]))
        .replace("barChart", "pieChart")
        .replace("<c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>", "")
        .replace(
            "</c:ser>",
            "</c:ser><c:dLbls><c:showCatName val=\"1\"/></c:dLbls>",
        )
        .replace(
            "</c:plotArea>",
            "</c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend>",
        );
    let p = read(&source);
    supported(&p);
    for name in [
        "North Jan",
        "North Feb",
        "North Mar",
        "South Apr",
        "South May",
        "South Jun",
    ] {
        assert_eq!(labels(&p).iter().filter(|(s, _)| s == name).count(), 2);
    }
    assert!(shapes(&p, false).is_empty());
}

#[test]
fn numeric_xy_categories_use_leaf_values_without_parsing_parent_names() {
    let leaves = &[(0, "0"), (1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5")];
    let hierarchy = categories(&[leaves, PARENTS]);
    let source = xml(&hierarchy)
        .replace("barChart", "scatterChart")
        .replace(
            "<c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>",
            "<c:scatterStyle val=\"lineMarker\"/>",
        )
        .replace("c:cat>", "c:xVal>")
        .replace("c:val>", "c:yVal>")
        .replace("catAx", "valAx");
    let plain = format!(
        "<c:numLit><c:ptCount val=\"6\"/>{}</c:numLit>",
        leaves
            .iter()
            .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
            .collect::<String>()
    );
    let p = read(&source);
    let expected = read(&source.replace(&hierarchy, &plain));
    supported(&p);
    supported(&expected);
    assert_eq!(preview_elements(&p), preview_elements(&expected));
}

#[test]
fn date_axis_with_text_hierarchy_retains_category_spacing() {
    let source = xml(&categories(&[LEAVES, PARENTS]));
    let p = read(&source.replace("catAx", "dateAx").replace(
        "<c:tickLblPos",
        "<c:numFmt formatCode=\"yyyy-mm-dd\" sourceLinked=\"0\"/><c:tickLblPos",
    ));
    supported(&p);
    assert_eq!(preview_elements(&p), preview_elements(&read(&source)));
}

#[test]
fn hidden_labels_and_no_fill_do_not_leave_hierarchy_guides() {
    let source = xml(&categories(&[LEAVES, PARENTS]));
    for s in [
        source.replace("tickLblPos val=\"nextTo\"", "tickLblPos val=\"none\""),
        source.replace("<c:delete val=\"0\"/>", "<c:delete val=\"1\"/>"),
    ] {
        let p = read(&s);
        supported(&p);
        assert!(labels(&p).is_empty());
        assert!(shapes(&p, false).len() <= 1);
        assert_eq!(shapes(&p, true).len(), 6);
    }
    let p = read(&source.replace(
        "<a:solidFill><a:srgbClr val=\"008000\"/></a:solidFill>",
        "<a:noFill/>",
    ));
    supported(&p);
    assert_eq!(labels(&p).len(), 8);
    assert!(shapes(&p, false).is_empty());
}

#[test]
fn label_skip_does_not_change_parent_spans_or_data_points() {
    let p = read(
        &xml(&categories(&[LEAVES, PARENTS]))
            .replace("</c:catAx>", "<c:tickLblSkip val=\"2\"/></c:catAx>"),
    );
    supported(&p);
    let names: Vec<_> = labels(&p).into_iter().map(|(s, _)| s).collect();
    assert_eq!(names, ["Jan", "Mar", "May", "North", "South"]);
    near(bounds(&p, "North").width, 210.);
    assert_eq!(shapes(&p, true).len(), 6);
}

#[test]
fn automatic_layout_and_axis_title_reserve_space_for_all_tiers() {
    let title = "<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Regions</a:t></a:r></a:p></c:rich></c:tx></c:title>";
    let s = xml(&categories(&[LEAVES, PARENTS, &[(0, "World")]]))
        .replace(MANUAL, "")
        .replace("<c:tickLblPos", &format!("{title}<c:tickLblPos"));
    let p = read(&s);
    supported(&p);
    let world = bounds(&p, "World");
    let title = bounds(&p, "Regions");
    assert!(world.bottom() <= title.y + 0.01, "{world:?} {title:?}");
    assert!(title.bottom() <= 440.01);
    for (_, t) in labels(&p) {
        assert!(
            t.bounds.y >= 40. && t.bounds.bottom() <= 440.01,
            "{:?}",
            t.bounds
        );
    }
}

#[test]
fn category_names_decode_ooxml_escapes_once() {
    let p = read(&xml(&categories(&[
        &[(0, "_x0041_"), (1, "_x005F_x0041_"), (2, "_xD83D__xDE00_")],
        &[(0, "東部 &amp; 西部")],
    ])));
    supported(&p);
    for name in ["A", "_x0041_", "😀", "東部 & 西部"] {
        bounds(&p, name);
    }
}

#[test]
fn unsorted_cache_indices_preserve_the_original_category_order() {
    let original = read(&xml(&categories(&[LEAVES, PARENTS])));
    let mut leaves = LEAVES.to_vec();
    leaves.reverse();
    let p = read(&xml(&categories(&[&leaves, &[(3, "South"), (0, "North")]])));
    supported(&p);
    assert_eq!(preview_elements(&p), preview_elements(&original));
}

#[test]
fn malformed_or_excessive_hierarchies_are_diagnosed_without_panics() {
    let good = categories(&[LEAVES, PARENTS]);
    let invalid = [
        "<c:multiLvlStrRef><c:f>A1:C6</c:f></c:multiLvlStrRef>".to_owned(),
        good.replace("idx=\"0\"", "idx=\"-1\""),
        good.replace("idx=\"0\"", "idx=\"0.5\""),
        good.replace("idx=\"0\"", "idx=\"100000\""),
        good.replace("ptCount val=\"6\"", "ptCount val=\"1e30\""),
        good.replace("ptCount val=\"6\"", "ptCount val=\"6.5\""),
        good.replace("<c:v>North</c:v>", ""),
        good.replace("idx=\"1\"", "idx=\"0\""),
        good.replace(
            "</c:multiLvlStrCache>",
            &format!("{}</c:multiLvlStrCache>", "<c:lvl/>".repeat(64)),
        ),
    ];
    for cat in invalid {
        let p = read(&xml(&cat));
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code.starts_with("unsupported_")),
            "{:?}",
            p.diagnostics
        );
    }
    let huge = categories(&[LEAVES, &[(0, &"X".repeat(1024))]])
        .replace("ptCount val=\"6\"", "ptCount val=\"100000\"");
    let p = read(&xml(&huge));
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.message.contains("expanded category labels"))
    );
}

#[test]
fn hierarchy_labels_and_guides_survive_typst_and_pptx_serialization() {
    let p = read(&xml(&categories(&[LEAVES, PARENTS, &[(0, "World")]])));
    supported(&p);
    let (back, _) = compile_import(&p);
    let written = pptx::write(&back).unwrap();
    let imported = pptx::read(&written).unwrap();
    for name in [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "North", "South", "World",
    ] {
        assert_eq!(
            labels(&imported).iter().filter(|(s, _)| s == name).count(),
            1
        );
        // Typst tightens the text frame to its font metrics; the horizontal
        // anchor and top origin must stay fixed rather than its unused height.
        let source = bounds(&p, name);
        let converted = bounds(&back, name);
        let a = [center(source)[0], source.y];
        let b = [center(converted)[0], converted.y];
        assert!(
            (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02,
            "{name}: {a:?} {b:?}"
        );
    }
    assert_eq!(shapes(&p, false).len(), shapes(&back, false).len());
    assert!(
        !elements(&imported)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
    );
}
