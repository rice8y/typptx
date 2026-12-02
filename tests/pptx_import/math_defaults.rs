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

fn run(text: &str) -> String {
    format!("<m:r><m:t>{text}</m:t></m:r>")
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
