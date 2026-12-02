use super::*;

fn runs(p: &Presentation) -> Vec<&Run> {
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

fn body(content: &str) -> String {
    let source = shape("");
    let start = source.find("<p:txBody>").unwrap();
    format!(
        "{}<p:txBody><a:bodyPr/><a:lstStyle/>{content}</p:txBody></p:sp>",
        &source[..start]
    )
}

#[test]
fn inherited_kerning_and_baseline_use_the_final_run_size() {
    for size in [800, 1199, 1200, 2400, 3600, 4800] {
        for (kern, expected) in [
            ("", size >= 1200),
            (" kern=\"0\"", false),
            (" kern=\"3000\"", size >= 3000),
        ] {
            let xml = body(&format!(
                "<a:p><a:pPr><a:defRPr sz=\"2400\" baseline=\"20000\"{kern}><a:latin typeface=\"Libertinus Serif\"/></a:defRPr></a:pPr><a:r><a:rPr sz=\"{size}\"/><a:t>Probe</a:t></a:r></a:p>"
            ));
            let p = pptx::read(&fixture(&xml, vec![])).unwrap();
            let s = &runs(&p)[0].style;
            assert_eq!(s.kerning, expected, "{size} {kern}");
            assert!((s.baseline - size as f64 / 100. * 0.2).abs() < 1e-8);
            assert!((s.size - size as f64 / 100. * 2. / 3.).abs() < 1e-8);
            let (back, _) = compile_import(&p);
            let s = &runs(&back)[0].style;
            assert!((s.baseline - size as f64 / 100. * 0.2).abs() < 1e-8);
            assert_eq!(s.kerning, expected);
        }
    }
}

#[test]
fn default_kerning_uses_twelve_points_for_plain_runs_and_empty_paragraphs() {
    for size in [800, 1199, 1200, 2400, 4800] {
        for content in [
            format!("<a:r><a:rPr sz=\"{size}\"/><a:t>AVAV</a:t></a:r>"),
            format!("<a:endParaRPr sz=\"{size}\"/>"),
        ] {
            let p = pptx::read(&fixture(&body(&format!("<a:p>{content}</a:p>")), vec![])).unwrap();
            assert_eq!(runs(&p)[0].style.kerning, size >= 1200);
        }
    }
    let p = pptx::read(&fixture(
        &body("<a:p><a:r><a:t>AVAV</a:t></a:r></a:p>"),
        vec![],
    ))
    .unwrap();
    assert!(runs(&p)[0].style.kerning);
}

#[test]
fn list_defaults_follow_office_level_properties_without_defppr() {
    for level in 0..9 {
        for explicit in [false, true] {
            let level_style = if explicit {
                format!(
                    "<a:lvl{}pPr><a:defRPr><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:defRPr></a:lvl{}pPr>",
                    level + 1,
                    level + 1
                )
            } else {
                String::new()
            };
            let xml = body(&format!("<a:p><a:pPr lvl=\"{level}\"/><a:r><a:t>Level</a:t></a:r></a:p>"))
                .replace("<a:lstStyle/>", &format!("<a:lstStyle><a:defPPr><a:defRPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:defRPr></a:defPPr>{level_style}</a:lstStyle>"));
            let p = pptx::read(&fixture(&xml, vec![])).unwrap();
            assert_eq!(
                runs(&p)[0].style.color,
                if explicit {
                    [0, 255, 0, 255]
                } else {
                    [0, 0, 0, 255]
                }
            );
        }
    }
}

fn themed(body: &str, master: &str, font_scheme: &str) -> Vec<u8> {
    fixture(
        body,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")]),
            ),
            (
                "ppt/slideLayouts/layout.xml",
                format!("<p:sldLayout xmlns:p=\"{P}\"><p:cSld><p:spTree/></p:cSld></p:sldLayout>"),
            ),
            (
                "ppt/slideLayouts/_rels/layout.xml.rels",
                rels(&[("master", "slideMaster", "../slideMasters/master.xml")]),
            ),
            (
                "ppt/slideMasters/master.xml",
                format!(
                    "<p:sldMaster xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree>{master}</p:spTree></p:cSld><p:txStyles/></p:sldMaster>"
                ),
            ),
            (
                "ppt/slideMasters/_rels/master.xml.rels",
                rels(&[("theme", "theme", "../theme/theme.xml")]),
            ),
            (
                "ppt/theme/theme.xml",
                format!(
                    "<a:theme xmlns:a=\"{A}\"><a:themeElements><a:fontScheme>{font_scheme}</a:fontScheme></a:themeElements></a:theme>"
                ),
            ),
        ],
    )
}

const FONTS: &str = "<a:majorFont><a:latin typeface=\"Courier New\"/><a:ea typeface=\"Major Asian\"/><a:cs typeface=\"Major Complex\"/></a:majorFont><a:minorFont><a:latin typeface=\"Arial\"/><a:ea typeface=\"\"/><a:cs typeface=\"Minor Complex\"/><a:font script=\"Jpan\" typeface=\"Japanese Font\"/></a:minorFont>";

#[test]
fn local_font_reference_does_not_inherit_a_master_shape_reference() {
    let placeholder = body("<a:p><a:r><a:t>Probe</a:t></a:r></a:p>").replace(
        "<p:nvPr/>",
        "<p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr>",
    );
    let with_ref = |value: &str| {
        placeholder.replace(
            "<p:txBody>",
            &format!("<p:style><a:fontRef idx=\"{value}\"/></p:style><p:txBody>"),
        )
    };
    for (reference, expected) in [
        ("absent", "Arial"),
        ("none", "Arial"),
        ("major", "Courier New"),
        ("minor", "Arial"),
    ] {
        let xml = if reference == "absent" {
            placeholder.clone()
        } else {
            with_ref(reference)
        };
        let p = pptx::read(&themed(&xml, &with_ref("major"), FONTS)).unwrap();
        assert_eq!(runs(&p)[0].style.font, expected, "{reference}");
    }
}

#[test]
fn mixed_text_resolves_script_and_symbol_fonts_after_inheritance() {
    let xml = body(
        "<a:p><a:pPr><a:defRPr><a:latin typeface=\"Arial\"/><a:ea typeface=\"Japanese Font\"/><a:cs typeface=\"Complex Font\"/><a:sym typeface=\"Symbol Font\"/></a:defRPr></a:pPr><a:r><a:rPr lang=\"ja-JP\"/><a:t>Latin日本語العربية\u{f02b}</a:t></a:r></a:p>",
    );
    let p = pptx::read(&themed(&xml, "", FONTS)).unwrap();
    assert_eq!(
        runs(&p)
            .iter()
            .map(|r| (r.text.as_str(), r.style.font.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Latin", "Arial"),
            ("日本語", "Japanese Font"),
            ("العربية", "Complex Font"),
            ("\u{f02b}", "Symbol Font")
        ]
    );
    for (reference, text, expected) in [
        ("+mj-ea", "日本語", "Major Asian"),
        ("+mn-ea", "日本語", "Japanese Font"),
        ("+mj-cs", "العربية", "Major Complex"),
        ("+mn-cs", "العربية", "Minor Complex"),
        ("+mj-lt", "Latin", "Courier New"),
    ] {
        let xml = body(&format!(
            "<a:p><a:r><a:rPr lang=\"ja-JP\"><a:latin typeface=\"{reference}\"/></a:rPr><a:t>{text}</a:t></a:r></a:p>"
        ));
        let p = pptx::read(&themed(&xml, "", FONTS)).unwrap();
        assert!(
            runs(&p).iter().all(|r| r.style.font == expected),
            "{reference}: {:?}",
            runs(&p)
        );
    }
}
