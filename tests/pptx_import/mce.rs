use super::*;

const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn alternate(choices: &str, fallback: &str) -> String {
    format!(
        "<mc:AlternateContent xmlns:mc=\"{MC}\" xmlns:f=\"urn:future\">{choices}{fallback}</mc:AlternateContent>"
    )
}

#[test]
fn requires_selects_first_fully_understood_branch_or_fallback() {
    for (choices, fallback, expected) in [
        (
            format!("<mc:Choice Requires=\"p f\">{}</mc:Choice>", shape("Wrong")),
            format!("<mc:Fallback>{}</mc:Fallback>", shape("Fallback")),
            "Fallback",
        ),
        (
            format!(
                "<mc:Choice Requires=\"p\">{}</mc:Choice><mc:Choice Requires=\"p\">{}</mc:Choice>",
                shape("First"),
                shape("Second")
            ),
            String::new(),
            "First",
        ),
        (
            format!("<mc:Choice Requires=\"f\">{}</mc:Choice>", shape("Wrong")),
            String::new(),
            "",
        ),
    ] {
        let p = pptx::read(&fixture(&alternate(&choices, &fallback), vec![])).unwrap();
        assert_eq!(text(&p), expected);
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    }
}

#[test]
fn compatibility_is_resolved_in_roots_inline_content_and_transitions() {
    let nested = alternate(
        "<mc:Choice Requires=\"f\"><a:r><a:t>Wrong</a:t></a:r></mc:Choice>",
        "<mc:Fallback xmlns:t=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><t:r><t:t xml:space=\"preserve\"> A &amp; B </t:t></t:r></mc:Fallback>",
    );
    let body = shape("").replace("<a:r><a:t></a:t></a:r>", &nested);
    let transition = alternate(
        "<mc:Choice Requires=\"f\"><p:transition/></mc:Choice>",
        "<mc:Fallback><p:transition/></mc:Fallback>",
    );
    let mut parts = vec![
        (
            "_rels/.rels",
            rels(&[("document", "officeDocument", "ppt/presentation.xml")]),
        ),
        (
            "ppt/presentation.xml",
            format!(
                "<p:presentation xmlns:p=\"{P}\" xmlns:r=\"{R}\"><p:sldIdLst><p:sldId id=\"256\" r:id=\"slide\"/></p:sldIdLst></p:presentation>"
            ),
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            rels(&[("slide", "slide", "slides/slide1.xml")]),
        ),
        (
            "ppt/slides/slide1.xml",
            slide(&body).replace("</p:sld>", &format!("{transition}</p:sld>")),
        ),
    ];
    for (name, xml) in &mut parts {
        let (prefix, uri) = if name.ends_with(".rels") {
            (
                "rel",
                "http://schemas.openxmlformats.org/package/2006/relationships",
            )
        } else {
            ("p", P)
        };
        *xml = alternate(
            &format!("<mc:Choice xmlns:{prefix}=\"{uri}\" Requires=\"{prefix}\">{xml}</mc:Choice>"),
            "",
        );
    }
    let p = pptx::read(&zip(&parts)).unwrap();
    assert_eq!(text(&p), " A & B ");
    assert_eq!(p.diagnostics.len(), 1);
    assert_eq!(p.diagnostics[0].code, "pptx_transition");
}

#[test]
fn ignorable_namespaces_are_removed_and_process_content_is_unwrapped() {
    for pattern in ["f:wrap", "f:*"] {
        let body = format!(
            "<f:wrap xmlns:mc=\"{MC}\" xmlns:f=\"urn:future\" xmlns:g=\"urn:ignored\" mc:Ignorable=\"f g\" mc:ProcessContent=\"{pattern}\"><g:sp>{}</g:sp>{}</f:wrap>",
            shape("Wrong"),
            shape("Right")
        );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert_eq!(text(&p), "Right");
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    }
    let body=shape("Paint").replace("<a:noFill/>", &format!("<f:solidFill xmlns:f=\"urn:future\" xmlns:mc=\"{MC}\" mc:Ignorable=\"f\"><a:srgbClr val=\"FF0000\"/></f:solidFill><a:noFill/>"));
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert_eq!(p.slides[0].elements.len(), 1);
    assert!(matches!(p.slides[0].elements[0], Element::Text(_)));
}

#[test]
fn must_understand_is_checked_only_for_retained_markup() {
    for owner in ["AlternateContent", "Choice", "Fallback"] {
        let choice = if owner == "Fallback" { "f" } else { "p" };
        let mut xml = alternate(
            &format!(
                "<mc:Choice Requires=\"{choice}\">{}</mc:Choice>",
                shape("Choice")
            ),
            &format!("<mc:Fallback>{}</mc:Fallback>", shape("Fallback")),
        );
        xml = xml.replacen(
            &format!("<mc:{owner}"),
            &format!("<mc:{owner} mc:MustUnderstand=\"f\""),
            1,
        );
        let error = pptx::read(&fixture(&xml, vec![])).unwrap_err();
        assert!(format!("{error:#}").contains("MustUnderstand"), "{error:#}");
    }
    let xml = alternate(
        "<mc:Choice Requires=\"f\" mc:MustUnderstand=\"f\"><broken/></mc:Choice>",
        &format!("<mc:Fallback>{}</mc:Fallback>", shape("Safe")),
    );
    assert_eq!(text(&pptx::read(&fixture(&xml, vec![])).unwrap()), "Safe");
    let body = format!(
        "{}<p:extLst><p:ext uri=\"test\" xmlns:mc=\"{MC}\" xmlns:f=\"urn:future\" mc:MustUnderstand=\"f\"><mc:AlternateContent><mc:Choice Requires=\"f\">{}</mc:Choice></mc:AlternateContent></p:ext></p:extLst>",
        shape("Safe"),
        shape("Opaque")
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert_eq!(text(&p), "Safe");
    assert!(p.diagnostics.is_empty());
}

#[test]
fn unsupported_content_in_otherwise_empty_groups_is_diagnosed() {
    for body in ["<p:contentPart r:id=\"content\"/>".to_owned(),
        "<p:grpSp><p:grpSpPr/><p:contentPart r:id=\"content\"/></p:grpSp>".to_owned(),
        "<p:grpSp><p:grpSpPr/><p:grpSp><p:grpSpPr/><p:contentPart r:id=\"content\"/></p:grpSp></p:grpSp>".to_owned()] {
        let p=pptx::read(&fixture(&body,vec![])).unwrap();
        assert_eq!(p.diagnostics.len(),1,"{:?}",p.diagnostics);
        assert!(p.diagnostics[0].message.contains("contentPart"));
    }
    let p = pptx::read(&fixture("<p:grpSp><p:grpSpPr/></p:grpSp>", vec![])).unwrap();
    assert!(p.diagnostics.is_empty());
}
