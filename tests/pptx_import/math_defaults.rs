use super::*;
use std::io::Read;

const M: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const A14: &str = "http://schemas.microsoft.com/office/drawing/2010/main";

fn import(zones: &str) -> Presentation {
    import_content(&math_wrapper(zones))
}

fn math_wrapper(zones: &str) -> String {
    format!("<a14:m xmlns:a14=\"{A14}\" xmlns:m=\"{M}\">{zones}</a14:m>")
}

fn import_content(content: &str) -> Presentation {
    let shape = shape("replace").replace("<a:r><a:t>replace</a:t></a:r>", content);
    let p = pptx::read(&fixture(&shape, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    p
}

fn display(body: &str) -> Presentation {
    import(&format!(
        "<m:oMathPara><m:oMath>{body}</m:oMath></m:oMathPara>"
    ))
}

fn math_paragraph(justification: &str, text: &str) -> String {
    format!(
        "<m:oMathPara><m:oMathParaPr><m:jc m:val=\"{justification}\"/></m:oMathParaPr><m:oMath>{}</m:oMath></m:oMathPara>",
        run(text)
    )
}

fn run(text: &str) -> String {
    format!("<m:r><m:t>{text}</m:t></m:r>")
}

fn math_runs(p: &Presentation) -> Vec<&Run> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs)
        .filter(|r| r.math.is_some())
        .collect()
}

fn part(p: &Presentation, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(pptx::write(p).unwrap())).unwrap();
    let mut text = String::new();
    zip.by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn slide_xml(p: &Presentation) -> String {
    part(p, "ppt/slides/slide1.xml")
}

#[test]
fn bar_and_nary_defaults_respect_display_and_inline_context() {
    for (position, expected) in [
        ("", "bot"),
        ("<m:pos/>", "bot"),
        ("<m:pos m:val=\"top\"/>", "top"),
    ] {
        let p = display(&format!(
            "<m:bar><m:barPr>{position}</m:barPr><m:e>{}</m:e></m:bar>",
            run("x")
        ));
        let (back, _) = compile_import(&p);
        let xml = slide_xml(&back);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert!(
            doc.descendants()
                .any(|n| n.has_tag_name((M, "pos")) && n.attribute((M, "val")) == Some(expected))
        );
    }
    for (display, character, lim, expected) in [
        (true, "∑", "", "undOvr"),
        (false, "∑", "", "subSup"),
        (true, "∫", "", "subSup"),
        (true, "∑", "<m:limLoc m:val=\"subSup\"/>", "subSup"),
        (false, "∑", "<m:limLoc/>", "undOvr"),
    ] {
        let zone = format!(
            "<m:oMath><m:nary><m:naryPr><m:chr m:val=\"{character}\"/>{lim}</m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary></m:oMath>",
            run("i"),
            run("n"),
            run("x")
        );
        let p = import(&if display {
            format!("<m:oMathPara>{zone}</m:oMathPara>")
        } else {
            zone
        });
        let (back, _) = compile_import(&p);
        let xml = slide_xml(&back);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert!(doc.descendants().any(|n| n.has_tag_name((M, "limLoc")) && n.attribute((M, "val")) == Some(expected)), "{display} {character} {lim}: {xml}");
    }
}

#[test]
fn cancellation_directions_survive_two_roundtrips() {
    for direction in ["strikeH", "strikeV", "strikeBLTR", "strikeTLBR"] {
        let mut p = display(&format!(
            "<m:borderBox><m:borderBoxPr><m:hideTop/><m:hideBot/><m:hideLeft/><m:hideRight/><m:{direction}/></m:borderBoxPr><m:e>{}</m:e></m:borderBox>",
            run("x")
        ));
        for _ in 0..2 {
            p = compile_import(&p).0;
            let xml = slide_xml(&p);
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let strikes: Vec<_> = doc
                .descendants()
                .filter(|n| n.tag_name().name().starts_with("strike"))
                .map(|n| n.tag_name().name())
                .collect();
            assert_eq!(strikes, [direction]);
            p = pptx::read(&pptx::write(&p).unwrap()).unwrap();
        }
    }
}

#[test]
fn manual_run_and_box_breaks_survive_editable_typst() {
    for body in [
        format!(
            "{}<m:r><m:rPr><m:brk/></m:rPr><m:t>+b</m:t></m:r>",
            run("a")
        ),
        format!(
            "{}<m:box><m:boxPr><m:opEmu/><m:brk/></m:boxPr><m:e>{}</m:e></m:box>{}",
            run("a"),
            run("+"),
            run("b")
        ),
        format!(
            "{}<m:r><m:rPr><m:brk m:alnAt=\"2\"/></m:rPr><m:t>+c</m:t></m:r>",
            run("a+b")
        ),
    ] {
        let mut p = display(&body);
        let text = math_runs(&p)[0].text.clone();
        assert_eq!(text.contains('\n'), !body.contains("<m:box>"));
        for _ in 0..2 {
            let (back, source) = compile_import(&p);
            assert!(source.contains("math-break"));
            assert_eq!(math_runs(&back)[0].text, text);
            let xml = slide_xml(&back);
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let breaks: Vec<_> = doc
                .descendants()
                .filter(|n| n.has_tag_name((M, "brk")))
                .collect();
            assert_eq!(breaks.len(), 1, "{xml}");
            assert!(breaks[0].parent().unwrap().has_tag_name((
                M,
                if body.contains("<m:box>") {
                    "boxPr"
                } else {
                    "rPr"
                }
            )));
            assert_eq!(
                breaks[0].attribute((M, "alnAt")),
                body.contains("alnAt").then_some("2")
            );
            p = pptx::read(&pptx::write(&back).unwrap()).unwrap();
        }
    }
}

#[test]
fn boxed_breaks_keep_their_operand_and_do_not_become_run_breaks() {
    for operator in ["", "<m:opEmu m:val=\"0\"/>", "<m:opEmu m:val=\"1\"/>"] {
        let p = display(&format!(
            "{}<m:box><m:boxPr>{operator}<m:brk/></m:boxPr><m:e>{}</m:e></m:box>",
            run("a"),
            run("+b=c")
        ));
        let (back, _) = compile_import(&p);
        assert_eq!(math_runs(&p)[0].text, "a+b=c");
        assert_eq!(math_runs(&back)[0].text, "a+b=c");
        let xml = slide_xml(&back);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let brk = doc
            .descendants()
            .find(|n| n.has_tag_name((M, "brk")))
            .unwrap();
        let props = brk.parent().unwrap();
        assert!(props.has_tag_name((M, "boxPr")));
        let boxed_text: String = props
            .parent()
            .unwrap()
            .descendants()
            .filter(|n| n.has_tag_name((M, "t")))
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(boxed_text, "+b=c");
        assert_eq!(
            props
                .children()
                .find(|n| n.has_tag_name((M, "opEmu")))
                .unwrap()
                .attribute((M, "val")),
            Some(if operator.contains("1") { "1" } else { "0" })
        );
    }
}

#[test]
fn math_justification_and_independent_equations_survive_roundtrip() {
    for jc in ["left", "right", "center", "centerGroup"] {
        let p = import(&format!(
            "<m:oMathPara><m:oMathParaPr><m:jc m:val=\"{jc}\"/></m:oMathParaPr><m:oMath>{}</m:oMath><m:oMath>{}</m:oMath></m:oMathPara>",
            run("a=1"),
            run("b=2")
        ));
        let (back, _) = compile_import(&p);
        assert_eq!(math_runs(&back)[0].text, "a=1\nb=2");
        assert_eq!(
            math_runs(&back)[0]
                .math_justification
                .map(MathJustification::as_str),
            Some(jc)
        );
        let xml = slide_xml(&back);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(
            doc.descendants()
                .filter(|n| n.has_tag_name((M, "oMath")))
                .count(),
            2
        );
        assert!(
            doc.descendants()
                .any(|n| n.has_tag_name((M, "jc")) && n.attribute((M, "val")) == Some(jc))
        );
    }
}

#[test]
fn document_math_settings_survive_package_and_typst_roundtrips() {
    for (binary, subtraction) in [
        ("before", "--"),
        ("after", "--"),
        ("repeat", "--"),
        ("repeat", "-+"),
        ("repeat", "+-"),
    ] {
        let mut p = display(&run("a-b"));
        p.math_settings = Some(MathSettings {
            break_binary: binary.parse().unwrap(),
            break_subtraction: subtraction.parse().unwrap(),
        });
        let (imported, back, _) = roundtrip(&p);
        assert_eq!(imported.math_settings, p.math_settings);
        assert_eq!(back.math_settings, p.math_settings);
        let xml = part(&back, "ppt/presProps.xml");
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert!(
            doc.descendants()
                .any(|n| n.has_tag_name((M, "brkBin")) && n.attribute((M, "val")) == Some(binary))
        );
        assert!(
            doc.descendants().any(|n| n.has_tag_name((M, "brkBinSub"))
                && n.attribute((M, "val")) == Some(subtraction))
        );
    }
}

#[test]
fn first_math_justification_applies_to_later_math_in_the_same_paragraph() {
    let first = math_wrapper(&math_paragraph("right", "a=1"));
    let second = math_wrapper(&math_paragraph("left", "b=2"));
    let p = import_content(&format!("{first}{second}"));
    assert_eq!(math_runs(&p).len(), 2);
    for deck in [&p, &compile_import(&p).0] {
        assert!(
            math_runs(deck)
                .iter()
                .all(|run| run.math_justification == Some(MathJustification::Right))
        );
    }
}

#[test]
fn display_alignment_positions_the_equation_within_the_original_text_box() {
    for justification in ["left", "right", "center", "centerGroup"] {
        let p = import(&math_paragraph(justification, "x=1"));
        let back = compile_import(&p).0;
        let bounds = elements(&back)
            .into_iter()
            .find_map(|element| match element {
                Element::Text(text)
                    if text
                        .paragraphs
                        .iter()
                        .any(|p| p.runs.iter().any(|r| r.math.is_some())) =>
                {
                    Some(text.bounds)
                }
                _ => None,
            })
            .unwrap();
        let (actual, expected) = match justification {
            "left" => (bounds.x, 10.),
            "right" => (bounds.right(), 310.),
            _ => (bounds.x + bounds.width / 2., 160.),
        };
        assert!(
            (actual - expected).abs() < 0.1,
            "{justification}: {bounds:?}"
        );
    }
}

#[test]
fn document_math_metadata_also_survives_plain_typst() {
    let mut p = display(&run("a-b"));
    p.math_settings = Some(MathSettings {
        break_binary: MathBinaryBreak::Repeat,
        break_subtraction: MathSubtractionBreak::MinusPlus,
    });
    let (back, _) = compile_import_with(&p, typst_source::SlidePackage::Plain);
    assert_eq!(back.math_settings, p.math_settings);
    assert_eq!(back.slides.len(), 1, "metadata must not add a page");
}

#[test]
fn matrix_and_barless_fraction_obey_drawingml_math_restrictions() {
    for body in [
        format!(
            "<m:m><m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr></m:m>",
            run("a"),
            run("b")
        ),
        format!(
            "<m:f><m:fPr><m:type m:val=\"noBar\"/></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>",
            run("a"),
            run("b")
        ),
    ] {
        let (back, _) = compile_import(&display(&body));
        let xml = slide_xml(&back);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        for forbidden in ["mcJc", "cGp", "cGpRule", "cSp", "rSp", "rSpRule"] {
            assert!(
                !doc.descendants().any(|n| n.has_tag_name((M, forbidden))),
                "forbidden {forbidden}"
            );
        }
    }
}
