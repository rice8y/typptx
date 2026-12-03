use super::*;

const D: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const DSP: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";
const DRAWING_REL: &str = "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing";

fn frame() -> String {
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="SmartArt"/></p:nvGraphicFramePr><p:xfrm><a:off x="635000" y="508000"/><a:ext cx="6350000" cy="3048000"/></p:xfrm><a:graphic><a:graphicData uri="{D}"><dgm:relIds xmlns:dgm="{D}" r:dm="data" r:lo="layout" r:qs="style" r:cs="colors"/></a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn cached_shape(id: &str, value: &str) -> String {
    shape(value)
        .replace("p:", "dsp:")
        .replacen("<dsp:sp>", &format!(r#"<dsp:sp modelId="{id}">"#), 1)
        // PowerPoint often writes zero for every cached nonvisual shape ID.
        .replace("id=\"2\"", "id=\"0\"")
}

fn parts(body: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "ppt/slides/_rels/slide1.xml.rels",
            rels(&[
                ("data", "diagramData", "../diagrams/data.xml"),
                ("layout", "diagramLayout", "../diagrams/layout.xml"),
                ("style", "diagramQuickStyle", "../diagrams/style.xml"),
                ("drawing", "diagramDrawing", "../diagrams/drawing.xml"),
            ])
            .replace(&format!("{R}/diagramDrawing"), DRAWING_REL),
        ),
        (
            "ppt/diagrams/data.xml",
            format!(
                r#"<dgm:dataModel xmlns:dgm="{D}" xmlns:a="{A}" xmlns:dsp="{DSP}"><dgm:ptLst><dgm:pt modelId="one" type="pres"><dgm:prSet presAssocID="semantic" presName="shape"/></dgm:pt><dgm:pt modelId="text" type="pres"><dgm:prSet presAssocID="semantic" presName="label"/></dgm:pt></dgm:ptLst><dgm:extLst><a:ext uri="{DSP}"><dsp:dataModelExt relId="drawing"/></a:ext></dgm:extLst></dgm:dataModel>"#
            ),
        ),
        (
            "ppt/diagrams/layout.xml",
            format!(
                r#"<dgm:layoutDef xmlns:dgm="{D}"><dgm:layoutNode name="shape" styleLbl="wrong"><dgm:alg type="sp"/><dgm:layoutNode name="label" styleLbl="text"><dgm:alg type="tx"/></dgm:layoutNode></dgm:layoutNode></dgm:layoutDef>"#
            ),
        ),
        (
            "ppt/diagrams/style.xml",
            format!(
                r#"<dgm:styleDef xmlns:dgm="{D}" xmlns:a="{A}"><dgm:styleLbl name="text"><dgm:txPr/><dgm:style><a:fontRef idx="minor"><a:srgbClr val="123456"/></a:fontRef></dgm:style></dgm:styleLbl></dgm:styleDef>"#
            ),
        ),
        (
            "ppt/diagrams/drawing.xml",
            format!(
                r#"<dsp:drawing xmlns:dsp="{DSP}" xmlns:a="{A}" xmlns:r="{R}"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>{body}</dsp:spTree></dsp:drawing>"#
            ),
        ),
    ]
}

fn read(body: &str) -> Presentation {
    pptx::read(&fixture(&frame(), parts(body))).unwrap()
}

fn texts(p: &Presentation) -> Vec<&TextBlock> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[test]
fn saved_smartart_keeps_editable_text_lists_geometry_and_margins() {
    let first = cached_shape("one", "First")
        .replace(
            "<a:noFill/>",
            "<a:solidFill><a:srgbClr val=\"4080C0\"/></a:solidFill>",
        )
        .replace(
            "<a:pPr>",
            "<a:pPr lvl=\"1\" marL=\"254000\" indent=\"-127000\"><a:buChar char=\"•\"/>",
        );
    let second = cached_shape("two", "Second").replace("y=\"254000\"", "y=\"1651000\"");
    let p = read(&format!("{first}{second}"));
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.slides[0].elements.len(), 1);
    let blocks = texts(&p);
    assert_eq!(blocks.len(), 2);
    assert_eq!((blocks[0].bounds.x, blocks[0].bounds.y), (60., 60.));
    assert_eq!((blocks[1].bounds.x, blocks[1].bounds.y), (60., 170.));
    assert!(blocks[0].source_id.ends_with("#one"));
    assert!(blocks[1].source_id.ends_with("#two"));
    assert_eq!(blocks[0].paragraphs[0].level, 1);
    assert!(blocks[0].paragraphs[0].bullet.is_some());
    assert_eq!(
        blocks[0].paragraphs[0].runs[0].style.color,
        [0x12, 0x34, 0x56, 255]
    );
    assert_eq!(
        elements(&p)
            .iter()
            .filter(|e| matches!(e, Element::Shape(_)))
            .count(),
        1
    );
    let (back, source) = compile_import(&p);
    assert!(source.contains("list("));
    let imported = pptx::read(&pptx::write(&back).unwrap()).unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    assert_eq!(text(&imported), "FirstSecond");
    assert!(
        elements(&imported)
            .iter()
            .any(|e| matches!(e, Element::Shape(_)))
    );
    assert!(
        !elements(&imported)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. }))
    );
}

#[test]
fn smartart_text_style_uses_associated_text_layout_and_local_overrides() {
    let body = cached_shape("one", "Styled")
        .replace("<dsp:txBody>", "<dsp:style><a:fontRef idx=\"minor\"><a:srgbClr val=\"FF0000\"/></a:fontRef></dsp:style><dsp:txBody>")
        .replace("</a:p>", "<a:r><a:rPr><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:rPr><a:t>Local</a:t></a:r></a:p>");
    let p = read(&body);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let runs = &texts(&p)[0].paragraphs[0].runs;
    assert_eq!(runs[0].style.color, [0x12, 0x34, 0x56, 255]);
    assert_eq!(runs[1].style.color, [0, 255, 0, 255]);
    assert_eq!(runs[0].style.font, "Libertinus Serif");
}

#[test]
fn smartart_background_is_painted_before_the_cached_objects() {
    let entries = parts(&cached_shape("one", "Foreground")).into_iter().map(|(path, xml)| {
        (path, xml.replace("<dgm:extLst>", "<dgm:bg><a:solidFill><a:srgbClr val=\"ABCDEF\"/></a:solidFill></dgm:bg><dgm:extLst>"))
    }).collect();
    let p = pptx::read(&fixture(&frame(), entries)).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let Element::Group(g) = &p.slides[0].elements[0] else {
        panic!()
    };
    let Element::Shape(bg) = &g.elements[0] else {
        panic!()
    };
    assert_eq!(
        (bg.bounds.x, bg.bounds.y, bg.bounds.width, bg.bounds.height),
        (50., 40., 500., 240.)
    );
    assert!(matches!(
        bg.fill,
        Some(Brush::Solid {
            color: [0xAB, 0xCD, 0xEF, 255]
        })
    ));
    assert!(matches!(g.elements[1], Element::Text(_)));
}

#[test]
fn unsupported_smartart_background_and_whole_effects_are_diagnosed() {
    for (xml, code) in [
        (
            "<dgm:bg><a:pattFill prst=\"pct5\"/></dgm:bg>",
            "unsupported_pptx_smartart",
        ),
        (
            "<dgm:whole><a:ln w=\"12700\"/></dgm:whole>",
            "unsupported_pptx_smartart",
        ),
        (
            "<dgm:bg><a:effectLst><a:glow rad=\"12700\"/></a:effectLst></dgm:bg>",
            "pptx_effects",
        ),
    ] {
        let entries = parts(&cached_shape("one", "Kept"))
            .into_iter()
            .map(|(path, value)| {
                (
                    path,
                    value.replace("<dgm:extLst>", &format!("{xml}<dgm:extLst>")),
                )
            })
            .collect();
        let p = pptx::read(&fixture(&frame(), entries)).unwrap();
        assert_eq!(text(&p), "Kept");
        assert!(
            p.diagnostics.iter().any(|d| d.code == code),
            "{:?}",
            p.diagnostics
        );
    }
}

#[test]
fn smartart_text_has_its_own_transform() {
    let body = cached_shape("one", "Independent")
        .replace("<a:xfrm>", "<a:xfrm rot=\"5400000\">")
        .replace("<a:noFill/>", "<a:solidFill><a:srgbClr val=\"4080C0\"/></a:solidFill>")
        .replace("</dsp:sp>", "<dsp:txXfrm rot=\"1800000\"><a:off x=\"381000\" y=\"508000\"/><a:ext cx=\"1905000\" cy=\"762000\"/></dsp:txXfrm></dsp:sp>");
    let p = read(&body);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let t = texts(&p)[0];
    assert_eq!(
        (t.bounds.x, t.bounds.y, t.bounds.width, t.bounds.height),
        (80., 80., 150., 60.)
    );
    let rotations: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Group(g) if g.rotation != 0. => {
                Some((g.rotation, matches!(g.elements[0], Element::Text(_))))
            }
            _ => None,
        })
        .collect();
    assert_eq!(rotations, [(90., false), (30., true)]);
}

#[test]
fn smartart_root_and_nested_group_transforms_preserve_font_size() {
    let transform = r#"<a:xfrm><a:off x="127000" y="254000"/><a:ext cx="2540000" cy="1270000"/><a:chOff x="0" y="0"/><a:chExt cx="1270000" cy="1270000"/></a:xfrm>"#;
    for root in [true, false] {
        let body = cached_shape("one", "Grouped");
        let body = if root {
            body
        } else {
            format!("<dsp:grpSp><dsp:grpSpPr>{transform}</dsp:grpSpPr>{body}</dsp:grpSp>")
        };
        let mut entries = parts(&body);
        if root {
            entries.last_mut().unwrap().1 = entries.last().unwrap().1.replace(
                "<dsp:grpSpPr/>",
                &format!("<dsp:grpSpPr>{transform}</dsp:grpSpPr>"),
            );
        }
        let p = pptx::read(&fixture(&frame(), entries)).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let t = texts(&p)[0];
        assert_eq!(
            (t.bounds.x, t.bounds.y, t.bounds.width, t.bounds.height),
            (80., 80., 600., 100.)
        );
        assert_eq!(t.paragraphs[0].runs[0].style.size, 18.);
    }
}

#[test]
fn smartart_uses_drawing_relationships_and_restores_slide_relationships() {
    let body = cached_shape("one", "Diagram link")
        .replace("<a:r>", "<a:r><a:rPr><a:hlinkClick r:id=\"link\"/></a:rPr>")
        .replace("<a:noFill/>", "<a:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>");
    let mut entries = parts(&body);
    let link = |url| {
        rels(&[("link", "hyperlink", url)]).replace("Target=", "TargetMode=\"External\" Target=")
    };
    entries[0].1 = entries[0].1.replace(
        "</Relationships>",
        link("https://example.org/slide").split_once('>').unwrap().1,
    );
    entries.push((
        "ppt/diagrams/_rels/drawing.xml.rels",
        rels(&[("image", "image", "../media/diagram.svg")]).replace(
            "</Relationships>",
            link("https://example.org/diagram")
                .split_once('>')
                .unwrap()
                .1,
        ),
    ));
    entries.push(("ppt/media/diagram.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><rect width=\"10\" height=\"10\" fill=\"blue\"/></svg>".into()));
    let after =
        shape("Slide link").replace("<a:r>", "<a:r><a:rPr><a:hlinkClick r:id=\"link\"/></a:rPr>");
    let p = pptx::read(&fixture(&format!("{}{after}", frame()), entries)).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let blocks = texts(&p);
    assert_eq!(blocks.len(), 2);
    for (t, url) in blocks
        .iter()
        .zip(["https://example.org/diagram", "https://example.org/slide"])
    {
        assert_eq!(
            t.paragraphs[0].runs[0].hyperlink,
            Some(LinkTarget::Url(url.into()))
        );
    }
    assert!(
        elements(&p)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. }))
    );
}

#[test]
fn missing_or_invalid_smartart_cache_is_diagnosed_without_losing_following_text() {
    for (from, to, message) in [
        (
            "<dsp:dataModelExt relId=\"drawing\"/>",
            "",
            "no saved drawing",
        ),
        (
            "relId=\"drawing\"",
            "relId=\"missing\"",
            "relationship is missing",
        ),
        (
            DRAWING_REL,
            "urn:wrong",
            "invalid SmartArt saved drawing relationship",
        ),
        (
            "Target=\"../diagrams/drawing.xml\"",
            "TargetMode=\"External\" Target=\"https://example.org/drawing.xml\"",
            "invalid SmartArt saved drawing relationship",
        ),
        (
            "dsp:drawing",
            "dsp:invalid",
            "invalid SmartArt saved drawing root",
        ),
    ] {
        let entries = parts(&cached_shape("one", "Omitted"))
            .into_iter()
            .map(|(name, xml)| (name, xml.replace(from, to)))
            .collect();
        let p = pptx::read(&fixture(&format!("{}{}", frame(), shape("Kept")), entries)).unwrap();
        assert_eq!(text(&p), "Kept");
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_object" && d.message.contains(message)),
            "{:?}",
            p.diagnostics
        );
    }
}

#[test]
fn smartart_compatibility_prefers_fallback_and_keeps_opaque_cache_reference() {
    let mc = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    let body = format!(
        r#"<mc:AlternateContent xmlns:mc="{mc}" xmlns:dgm="{D}"><mc:Choice Requires="dgm">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        frame(),
        shape("Fallback")
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert_eq!(text(&p), "Fallback");
    assert!(p.diagnostics.is_empty());
    let entries = parts(&cached_shape("one", "Cached"))
        .into_iter()
        .map(|(path, xml)| {
            let xml = if path.ends_with("/data.xml") {
                xml.replace(
                    "<dgm:dataModel ",
                    &format!(r#"<dgm:dataModel xmlns:mc="{mc}" mc:Ignorable="dsp" "#),
                )
            } else {
                xml
            };
            (path, xml)
        })
        .collect();
    let p = pptx::read(&fixture(&frame(), entries)).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(text(&p), "Cached");
}

#[test]
fn missing_smartart_cache_obeys_cli_modes() {
    let entries = parts(&cached_shape("one", "Omitted"))
        .into_iter()
        .map(|(path, xml)| {
            (
                path,
                xml.replace("<dsp:dataModelExt relId=\"drawing\"/>", ""),
            )
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.pptx");
    fs::write(
        &input,
        fixture(&format!("{}{}", frame(), shape("Kept")), entries),
    )
    .unwrap();
    for mode in [None, Some("--strict"), Some("--skip-unsupported")] {
        let output = dir.path().join("output.typ");
        fs::write(&output, "Existing output").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_typptx"));
        command
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .args(["--typst-format", "plain"]);
        if let Some(mode) = mode {
            command.arg(mode);
        }
        let result = command.output().unwrap();
        assert_eq!(
            result.status.success(),
            mode == Some("--skip-unsupported"),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let source = fs::read_to_string(output).unwrap();
        if result.status.success() {
            assert!(source.contains("Kept"));
        } else {
            assert_eq!(source, "Existing output");
        }
    }
}
