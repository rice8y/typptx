use super::*;
use std::io::Read;

fn parts() -> Vec<(String, String)> {
    let mut p = pptx::read(&fixture(&shape("Package contents"), vec![])).unwrap();
    p.slides[0].notes = Some("Package notes".into());
    let Element::Text(text) = &mut p.slides[0].elements[0] else {
        panic!("expected fixture text");
    };
    text.paragraphs[0].runs[0].hyperlink = Some(LinkTarget::Slide(1));
    let bytes = pptx::write(&p).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).unwrap();
            let name = entry.name().to_owned();
            let mut xml = String::new();
            entry.read_to_string(&mut xml).unwrap();
            (name, xml)
        })
        .collect()
}

fn read(parts: &[(String, String)]) -> anyhow::Result<Presentation> {
    pptx::read(&zip(&parts
        .iter()
        .map(|(n, x)| (n.as_str(), x.clone()))
        .collect::<Vec<_>>()))
}

fn assert_contents(p: &Presentation) {
    assert_eq!(text(p), "Package contents");
    assert_eq!(p.slides[0].notes.as_deref(), Some("Package notes"));
    let Element::Text(text) = &p.slides[0].elements[0] else {
        panic!("expected imported text");
    };
    assert_eq!(
        text.paragraphs[0].runs[0].hyperlink,
        Some(LinkTarget::Slide(1))
    );
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
}

#[test]
fn part_and_relationship_names_are_ascii_case_insensitive() {
    for uppercase_targets in [false, true] {
        let mut parts = parts();
        for (name, xml) in &mut parts {
            if uppercase_targets {
                if name.ends_with(".rels") {
                    let doc = roxmltree::Document::parse(xml).unwrap();
                    let targets: Vec<_> = doc
                        .descendants()
                        .filter_map(|n| n.attribute("Target").map(str::to_owned))
                        .collect();
                    for target in targets {
                        *xml = xml.replace(
                            &format!("Target=\"{target}\""),
                            &format!("Target=\"{}\"", target.to_ascii_uppercase()),
                        );
                    }
                }
            } else if name != "[Content_Types].xml" {
                *name = name.to_ascii_uppercase();
            }
        }
        assert_contents(&read(&parts).unwrap());
    }
}

#[test]
fn escaped_ascii_and_colons_remain_part_of_the_name() {
    for (name, reference) in [
        ("slide%201.xml", "slide%201.xml"),
        ("slide%251.xml", "slide%251.xml"),
        ("slide%231.xml", "slide%231.xml"),
        ("slide%3F1.xml", "slide%3f1.xml"),
        ("slide:1.xml", "slide:1.xml"),
        ("%E6%97%A5.xml", "日.xml"),
    ] {
        let mut parts = parts();
        for (path, xml) in &mut parts {
            *path = path.replace("slide1.xml", name);
            *xml = xml.replace("slide1.xml", reference);
            if path.ends_with(".rels") && reference.contains(':') {
                *xml = xml.replace(
                    &format!("Target=\"{reference}\""),
                    &format!("Target=\"./{reference}\""),
                );
            }
        }
        let p = read(&parts).unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert_contents(&p);
        assert_contents(&pptx::read(&pptx::write(&p).unwrap()).unwrap());
    }
}

#[test]
fn dot_segments_resolve_within_the_package_root() {
    for (document, slide) in [
        ("../ppt/presentation.xml", "slides/slide1.xml"),
        ("./../ppt/presentation.xml", "./slides/../slides/slide1.xml"),
        ("ppt/presentation.xml", "../../ppt/slides/slide1.xml"),
        ("ppt/presentation.xml", "/../ppt/slides/slide1.xml"),
        ("ppt/presentation.xml", "../ppt/../ppt/slides/slide1.xml"),
    ] {
        let mut parts = parts();
        for (path, xml) in &mut parts {
            if path == "_rels/.rels" {
                *xml = xml.replace("ppt/presentation.xml", document);
            } else if path == "ppt/_rels/presentation.xml.rels" {
                *xml = xml.replace("slides/slide1.xml", slide);
            }
        }
        assert_contents(&read(&parts).unwrap());
    }
}

#[test]
fn unknown_relationship_types_do_not_shadow_known_types() {
    for strict in [false, true] {
        let mut parts = parts();
        for (path, xml) in &mut parts {
            if strict {
                *xml = xml
                    .replace(R, "http://purl.oclc.org/ooxml/officeDocument/relationships")
                    .replace(P, "http://purl.oclc.org/ooxml/presentationml/main")
                    .replace(A, "http://purl.oclc.org/ooxml/drawingml/main");
            }
            if path.ends_with(".rels") {
                let foreign: String = ["officeDocument", "theme", "slideLayout", "notesSlide"]
                    .iter().enumerate().map(|(i, kind)| format!(
                        "<Relationship Id=\"a{i}\" Type=\"https://example.invalid/{kind}\" Target=\"/docProps/core.xml\"/>"
                    )).collect();
                *xml = xml.replace("</Relationships>", &format!("{foreign}</Relationships>"));
            }
        }
        assert_contents(&read(&parts).unwrap());
    }
}

#[test]
fn referenced_slides_require_the_exact_relationship_type_and_namespace() {
    for replacement in [
        "https://example.invalid/slide".to_owned(),
        format!("{R}/SLIDE"),
        format!("{R}/%73lide"),
    ] {
        let mut parts = parts();
        for (path, xml) in &mut parts {
            if path == "ppt/_rels/presentation.xml.rels" {
                *xml = xml.replace(&format!("{R}/slide\""), &format!("{replacement}\""));
            }
        }
        assert!(
            read(&parts)
                .unwrap_err()
                .to_string()
                .contains("invalid slide relationship")
        );
    }
    let mut parts = parts();
    for (path, xml) in &mut parts {
        if path == "ppt/presentation.xml" {
            *xml = xml.replace(R, "https://example.invalid/relationships");
        }
    }
    assert!(
        read(&parts)
            .unwrap_err()
            .to_string()
            .contains("slide has no relationship ID")
    );
}

#[test]
fn equivalent_part_names_are_rejected_as_duplicates() {
    let mut parts = parts();
    let (_, xml) = parts
        .iter()
        .find(|(p, _)| p == "ppt/slides/slide1.xml")
        .unwrap();
    parts.push(("PPT/SLIDES/SLIDE1.XML".into(), xml.clone()));
    assert!(
        read(&parts)
            .unwrap_err()
            .to_string()
            .contains("duplicate PPTX part")
    );
}

#[test]
fn discarded_package_items_are_ignored() {
    let mut parts = parts();
    parts.push(("[trash]/000A.dat".into(), "discarded".into()));
    assert_contents(&read(&parts).unwrap());
}

#[test]
fn omitted_slide_size_uses_the_office_default() {
    let original = parts();
    let expected = read(&original).unwrap();
    for replacement in ["", "<p:sldSz cx=\"0\" cy=\"6858000\"/>", "<p:sldSz/>"] {
        let mut parts = original.clone();
        let xml = &mut parts
            .iter_mut()
            .find(|(n, _)| n == "ppt/presentation.xml")
            .unwrap()
            .1;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let range = doc
            .descendants()
            .find(|n| n.tag_name().name() == "sldSz")
            .unwrap()
            .range();
        xml.replace_range(range, replacement);
        if replacement.is_empty() {
            let p = read(&parts).unwrap();
            assert_eq!(
                serde_json::to_value(&p).unwrap(),
                serde_json::to_value(&expected).unwrap()
            );
            assert_eq!((p.slides[0].width, p.slides[0].height), (720., 540.));
            assert_contents(&pptx::read(&pptx::write(&p).unwrap()).unwrap());
        } else {
            assert!(
                read(&parts)
                    .unwrap_err()
                    .to_string()
                    .contains("invalid slide dimensions")
            );
        }
    }
}

#[test]
fn invalid_part_names_and_internal_targets_are_rejected() {
    for name in [
        "/outside.xml",
        "../outside.xml",
        "ppt//bad.xml",
        "ppt/./bad.xml",
        "ppt/bad.xml.",
        "ppt/bad%2F.xml",
        "ppt/bad%5c.xml",
        "ppt/%61.xml",
        "ppt/bad%.xml",
        "ppt/bad%GG.xml",
        "ppt/bad space.xml",
        "ppt/bad?x.xml",
        "ppt/bad#x.xml",
        "ppt\\bad.xml",
    ] {
        let mut parts = parts();
        parts.push((name.into(), "unused".into()));
        assert!(read(&parts).is_err(), "accepted invalid part name {name}");
    }
    for target in [
        "file:///ppt/slides/slide1.xml",
        "https://example.invalid/slide1.xml",
        "//example.invalid/slide1.xml",
        "slides:slide1.xml",
        "slides%2fslide1.xml",
        "slides/%73lide1.xml",
        "slides//slide1.xml",
        "slides/slide1.xml#fragment",
        "slides/slide1.xml?query",
        "slides/slide1.xml/..",
        "slides/slide1.xml/.",
    ] {
        let mut parts = parts();
        for (path, xml) in &mut parts {
            if path == "ppt/_rels/presentation.xml.rels" {
                *xml = xml.replace("slides/slide1.xml", target);
            }
        }
        assert!(
            read(&parts).is_err(),
            "accepted invalid internal target {target}"
        );
    }
}
