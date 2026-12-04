use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const CDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing";

fn frame() -> String {
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"6350000\" cy=\"3810000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    )
}

fn chart(reference: bool) -> String {
    format!(
        "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><c:chart><c:plotArea><c:barChart>{}</c:barChart></c:plotArea></c:chart>{}</c:chartSpace>",
        chart_series(&[2., 4., 3.]),
        if reference {
            "<c:userShapes r:id=\"drawing\"/>"
        } else {
            ""
        }
    )
}

fn drawing(anchors: &str) -> String {
    format!(
        "<c:userShapes xmlns:c=\"{C}\" xmlns:cdr=\"{CDR}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\">{anchors}</c:userShapes>"
    )
}

fn annotation(label: &str, id: u32, transform: &str) -> String {
    format!(
        "<cdr:sp><cdr:nvSpPr><cdr:cNvPr id=\"{id}\" name=\"Annotation\"/><cdr:cNvSpPr/></cdr:nvSpPr><cdr:spPr>{transform}<a:prstGeom prst=\"rect\"/><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></cdr:spPr><cdr:txBody><a:bodyPr lIns=\"0\" rIns=\"0\" tIns=\"0\" bIns=\"0\"/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\"><a:latin typeface=\"Libertinus Serif\"/></a:defRPr></a:pPr><a:r><a:t>{label}</a:t></a:r></a:p></cdr:txBody></cdr:sp>"
    )
}

fn anchor(object: &str, absolute: bool) -> String {
    let kind = if absolute {
        "absSizeAnchor"
    } else {
        "relSizeAnchor"
    };
    let size = if absolute {
        "<cdr:ext cx=\"1270000\" cy=\"635000\"/>"
    } else {
        "<cdr:to><cdr:x>0.7</cdr:x><cdr:y>0.5</cdr:y></cdr:to>"
    };
    format!(
        "<cdr:{kind}><cdr:from><cdr:x>0.1</cdr:x><cdr:y>0.15</cdr:y></cdr:from>{size}{object}</cdr:{kind}>"
    )
}

fn deck(anchors: &str, extras: Vec<(&str, String)>, after: &str) -> Vec<u8> {
    let mut parts = vec![
        (
            "ppt/slides/_rels/slide1.xml.rels",
            rels(&[
                ("chart", "chart", "../charts/chart.xml"),
                ("image", "image", "../media/slide.png"),
            ]),
        ),
        ("ppt/charts/chart.xml", chart(true)),
        (
            "ppt/charts/_rels/chart.xml.rels",
            rels(&[("drawing", "chartUserShapes", "../drawings/drawing.xml")]),
        ),
        ("ppt/drawings/drawing.xml", drawing(anchors)),
    ];
    parts.extend(extras);
    fixture(&format!("{}{after}", frame()), parts)
}

fn text_box<'a>(p: &'a Presentation, label: &str) -> &'a TextBlock {
    elements(p)
        .into_iter()
        .find_map(|e| match e {
            Element::Text(t)
                if t.paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .any(|r| r.text == label) =>
            {
                Some(t)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {label}: {:?}", p.diagnostics))
}

fn only_chart_layout_warning(p: &Presentation) {
    assert!(
        p.diagnostics.iter().all(|d| d.code == "pptx_chart_layout"),
        "{:?}",
        p.diagnostics
    );
}

#[test]
fn chart_drawings_use_relative_and_absolute_anchors_and_keep_z_order() {
    let anchors = format!(
        "{}{}",
        anchor(&annotation("RELATIVE", 90, ""), false),
        anchor(&annotation("ABSOLUTE", 91, ""), true)
    );
    let p = pptx::read(&deck(&anchors, vec![], "")).unwrap();
    only_chart_layout_warning(&p);
    assert_eq!(
        text_box(&p, "RELATIVE").bounds,
        Rect {
            x: 60.,
            y: 65.,
            width: 300.,
            height: 105.
        }
    );
    assert_eq!(
        text_box(&p, "ABSOLUTE").bounds,
        Rect {
            x: 60.,
            y: 65.,
            width: 100.,
            height: 50.
        }
    );
    let preview = preview_elements(&p);
    let tail = &preview[preview.len() - 4..];
    assert!(matches!(
        (&tail[0], &tail[1], &tail[2], &tail[3]),
        (
            Element::Shape(_),
            Element::Text(_),
            Element::Shape(_),
            Element::Text(_)
        )
    ));
    let (back, _) = compile_import(&p);
    for label in ["RELATIVE", "ABSOLUTE"] {
        assert_eq!(text(&back).matches(label).count(), 1);
        assert_eq!(text_box(&back, label).paragraphs[0].runs[0].style.size, 18.);
    }
}

#[test]
fn chart_anchors_override_shape_extents_but_keep_rotation_and_reflection() {
    let transform = "<a:xfrm rot=\"5400000\" flipH=\"1\"><a:off x=\"999999\" y=\"888888\"/><a:ext cx=\"12700\" cy=\"12700\"/></a:xfrm>";
    let p = pptx::read(&deck(
        &anchor(&annotation("ROTATED", 90, transform), true),
        vec![],
        "",
    ))
    .unwrap();
    only_chart_layout_warning(&p);
    let Element::Group(g) = preview_elements(&p).last().copied().unwrap() else {
        panic!("expected rotated group")
    };
    assert_eq!(
        g.bounds,
        Rect {
            x: 60.,
            y: 65.,
            width: 100.,
            height: 50.
        }
    );
    assert_eq!(g.rotation, 90.);
    assert!(g.flip_x);
    assert_eq!(
        text_box(&p, "ROTATED").paragraphs[0].runs[0].style.size,
        18.
    );
}

#[test]
fn chart_drawing_groups_resize_child_frames_without_scaling_fonts() {
    let transform =
        "<a:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"635000\" cy=\"254000\"/></a:xfrm>";
    let group = format!(
        "<cdr:grpSp><cdr:nvGrpSpPr><cdr:cNvPr id=\"89\" name=\"Group\"/><cdr:cNvGrpSpPr/></cdr:nvGrpSpPr><cdr:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"1270000\"/><a:chOff x=\"127000\" y=\"254000\"/><a:chExt cx=\"1270000\" cy=\"1270000\"/></a:xfrm></cdr:grpSpPr>{}</cdr:grpSp>",
        annotation("GROUPED", 90, transform)
    );
    let p = pptx::read(&deck(&anchor(&group, true), vec![], "")).unwrap();
    only_chart_layout_warning(&p);
    let text = text_box(&p, "GROUPED");
    assert_eq!(
        text.bounds,
        Rect {
            x: 60.,
            y: 65.,
            width: 50.,
            height: 10.
        }
    );
    assert_eq!(text.paragraphs[0].runs[0].style.size, 18.);
}

#[test]
fn chart_drawing_relationships_are_local_and_slide_context_is_restored() {
    let picture = "<cdr:pic><cdr:nvPicPr><cdr:cNvPr id=\"90\" name=\"Picture\"/><cdr:cNvPicPr/></cdr:nvPicPr><cdr:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></cdr:blipFill><cdr:spPr><a:prstGeom prst=\"rect\"/></cdr:spPr></cdr:pic>";
    let linked = annotation("LINKED", 91, "").replace(
        "name=\"Annotation\"/>",
        "name=\"Annotation\"><a:hlinkClick r:id=\"link\"/></cdr:cNvPr>",
    );
    let anchors = format!("{}{}", anchor(picture, true), anchor(&linked, true));
    let after = shape("AFTER").replace(
        "<a:noFill/>",
        "<a:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>",
    );
    let png = sample_png();
    let bytes = with_image(
        with_image(
            deck(
                &anchors,
                vec![(
                    "ppt/drawings/_rels/drawing.xml.rels",
                    format!(
                        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"image\" Type=\"{R}/image\" Target=\"../media/drawing.png\"/><Relationship Id=\"link\" Type=\"{R}/hyperlink\" Target=\"https://example.com/annotation\" TargetMode=\"External\"/></Relationships>"
                    ),
                )],
                &after,
            ),
            "ppt/media/drawing.png",
            &png,
        ),
        "ppt/media/slide.png",
        &png,
    );
    let p = pptx::read(&bytes).unwrap();
    only_chart_layout_warning(&p);
    assert!(text(&p).contains("AFTER"));
    assert_eq!(
        elements(&p)
            .iter()
            .filter(|e| matches!(e,Element::Picture {bytes,..} if bytes==&png))
            .count(),
        2
    );
    assert!(preview_elements(&p).iter().any(|e| matches!(e,Element::Linked {target:LinkTarget::Url(url),..} if url=="https://example.com/annotation")));
}

#[test]
fn chart_drawing_empty_and_missing_controls_preserve_the_chart() {
    let empty = pptx::read(&deck("", vec![], "")).unwrap();
    let absent = pptx::read(&fixture(
        &frame(),
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart.xml")]),
            ),
            ("ppt/charts/chart.xml", chart(false)),
        ],
    ))
    .unwrap();
    only_chart_layout_warning(&empty);
    assert_eq!(
        serde_json::to_value(preview_elements(&empty)).unwrap(),
        serde_json::to_value(preview_elements(&absent)).unwrap()
    );
    let missing = pptx::read(&fixture(
        &frame(),
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart.xml")]),
            ),
            ("ppt/charts/chart.xml", chart(true)),
        ],
    ))
    .unwrap();
    assert!(
        missing
            .diagnostics
            .iter()
            .any(|d| d.code == "unsupported_pptx_chart_drawing")
    );
    assert_eq!(
        serde_json::to_value(preview_elements(&missing)).unwrap(),
        serde_json::to_value(preview_elements(&absent)).unwrap()
    );
}

#[test]
fn malformed_chart_anchors_do_not_hide_valid_siblings() {
    for bad in [
        "<cdr:relSizeAnchor/>",
        &anchor(&annotation("INVALID", 90, ""), true)
            .replace("<cdr:x>0.1</cdr:x>", "<cdr:x>NaN</cdr:x>"),
        &anchor(&annotation("INVALID", 90, ""), true).replace("cx=\"1270000\"", "cx=\"-1\""),
        &anchor(&annotation("INVALID", 90, ""), false)
            .replace("<cdr:x>0.7</cdr:x>", "<cdr:x>0.01</cdr:x>"),
        &anchor(&annotation("INVALID", 90, ""), false)
            .replace("<cdr:y>0.15</cdr:y>", "<cdr:y>1.5</cdr:y>"),
    ] {
        let p = pptx::read(&deck(
            &format!("{bad}{}", anchor(&annotation("VALID", 91, ""), true)),
            vec![],
            "",
        ))
        .unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_chart_drawing"),
            "{:?}",
            p.diagnostics
        );
        assert!(text(&p).contains("VALID"));
        assert!(!text(&p).contains("INVALID"));
        assert!(elements(&p).iter().any(|e| matches!(
            e,
            Element::Shape(s) if s.fill == Some(Brush::Solid { color: [255, 0, 0, 255] })
        )));
    }
}

#[test]
fn chart_drawings_accept_strict_namespaces_and_mce_fallbacks() {
    let anchors = format!(
        "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:x=\"urn:future\"><mc:Choice Requires=\"x\"><x:unknown/></mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>",
        anchor(&annotation("FALLBACK", 90, ""), true)
    );
    let d = drawing(&anchors)
        .replace(CDR, "http://purl.oclc.org/ooxml/drawingml/chartDrawing")
        .replace(C, "http://purl.oclc.org/ooxml/drawingml/chart");
    let bytes = fixture(
        &frame(),
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart.xml")]),
            ),
            ("ppt/charts/chart.xml", chart(true)),
            (
                "ppt/charts/_rels/chart.xml.rels",
                rels(&[("drawing", "chartUserShapes", "../drawings/drawing.xml")]),
            ),
            ("ppt/drawings/drawing.xml", d),
        ],
    );
    let p = pptx::read(&bytes).unwrap();
    only_chart_layout_warning(&p);
    assert!(text(&p).contains("FALLBACK"));
}

#[test]
fn chart_drawing_cycles_stop_at_the_object_depth_limit() {
    let nested = frame().replace("<p:", "<cdr:").replace("</p:", "</cdr:");
    let p = pptx::read(&deck(
        &anchor(&nested, true),
        vec![(
            "ppt/drawings/_rels/drawing.xml.rels",
            rels(&[("chart", "chart", "../charts/chart.xml")]),
        )],
        "",
    ))
    .unwrap();
    assert!(
        p.diagnostics.iter().any(|d| {
            d.code == "unsupported_pptx_chart_drawing" && d.message.contains("nesting")
        }),
        "{:?}",
        p.diagnostics
    );
    assert!(elements(&p).len() < 1000);
}

#[test]
fn broken_chart_drawings_obey_cli_failure_and_skip_modes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.pptx");
    let output = dir.path().join("deck.typ");
    fs::write(&input, deck("<cdr:relSizeAnchor/>", vec![], "")).unwrap();
    for mode in [None, Some("--strict"), Some("--skip-unsupported")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_typptx"));
        command.arg(&input).arg("-o").arg(&output);
        if let Some(mode) = mode {
            command.arg(mode);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.success(), mode == Some("--skip-unsupported"));
        assert_eq!(output.exists(), mode == Some("--skip-unsupported"));
        assert!(String::from_utf8_lossy(&result.stderr).contains("unsupported_pptx_chart_drawing"));
    }
}
