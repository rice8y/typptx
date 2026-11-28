use std::{
    fs,
    io::{Cursor, Write},
    process::Command,
};
use typptx::{ir::*, lower, pptx, typst_source, world::CompilerWorld};

fn compile(source: &str) -> Presentation {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.typ");
    fs::write(&path,format!("#set page(width: 720pt, height: 540pt, margin: 30pt)\n#set text(font: \"Libertinus Serif\", size: 18pt)\n{source}")).unwrap();
    let world = CompilerWorld::new(&path, None, &[], &[]).unwrap();
    lower::convert(&world.compile().unwrap().0).unwrap()
}
fn roundtrip(p: &Presentation) -> (Presentation, Presentation, String) {
    let imported = pptx::read(&pptx::write(p).unwrap()).unwrap();
    assert!(
        imported
            .diagnostics
            .iter()
            .all(|d| !d.code.starts_with("unsupported_")),
        "{:?}",
        imported.diagnostics
    );
    let (converted, source) = compile_import(&imported);
    (imported, converted, source)
}
fn compile_import(p: &Presentation) -> (Presentation, String) {
    compile_import_with(p, typst_source::SlidePackage::Touying)
}
fn compile_import_with(
    p: &Presentation,
    slide_package: typst_source::SlidePackage,
) -> (Presentation, String) {
    let bundle = typst_source::write_with_options(
        p,
        "deck.assets",
        &typst_source::Options { slide_package },
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    for asset in &bundle.assets {
        let path = dir.path().join(&asset.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &asset.bytes).unwrap();
    }
    let path = dir.path().join("deck.typ");
    fs::write(&path, &bundle.source).unwrap();
    let world =
        CompilerWorld::new(&path, None, &[dir.path().join("deck.assets/fonts")], &[]).unwrap();
    let document = world
        .compile()
        .unwrap_or_else(|error| panic!("{error:#}\n\n{}", bundle.source))
        .0;
    let converted = lower::convert(&document).unwrap();
    assert!(
        converted.diagnostics.is_empty(),
        "{:?}\n\n{}",
        converted.diagnostics,
        bundle.source
    );
    (converted, bundle.source)
}
fn text(p: &Presentation) -> String {
    p.slides
        .iter()
        .flat_map(|s| &s.elements)
        .flat_map(Element::walk)
        .flat_map(|e| match e {
            Element::Text(t) => t.paragraphs.iter().collect::<Vec<_>>(),
            Element::Table(t) => t.cells.iter().flat_map(|c| &c.paragraphs).collect(),
            _ => vec![],
        })
        .flat_map(|p| &p.runs)
        .map(|r| r.text.as_str())
        .collect()
}
fn elements(p: &Presentation) -> Vec<&Element> {
    p.slides
        .iter()
        .flat_map(|s| &s.elements)
        .flat_map(Element::walk)
        .collect()
}

#[test]
fn paragraphs_lists_tables_and_math_remain_native_after_a_roundtrip() {
    let p = compile(
        "= Heading\n- First *bold* and _italic_\n  - Nested\n- Last\n\n#enum(start: 3)[Third][Fourth]\n\n#table(columns: (180pt, 180pt), inset: 5pt, [Alpha], [Beta], [Gamma], [Delta])\n\n$frac(x^2, sqrt(y)) + mat(1, 2; 3, 4)$",
    );
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let (imported, back, source) = roundtrip(&p);
    assert_eq!(back.slides.len(), 1);
    for word in [
        "Heading", "First", "bold", "italic", "Nested", "Last", "Third", "Fourth", "Alpha", "Beta",
        "Gamma", "Delta",
    ] {
        assert_eq!(
            text(&back).matches(word).count(),
            1,
            "{word}: {}",
            text(&back)
        );
    }
    assert!(
        source.contains("#context")
            && source.contains("list(")
            && source.contains("enum(")
            && source.contains("#table(")
    );
    assert!(
        elements(&back)
            .iter()
            .any(|e| matches!(e,Element::Table(t) if t.cells.len()==4))
    );
    assert!(
        elements(&back)
            .iter()
            .filter_map(|e| if let Element::Text(t) = e {
                Some(t)
            } else {
                None
            })
            .any(|t| t
                .paragraphs
                .iter()
                .any(|p| p.level == 1 && p.bullet.is_some()))
    );
    assert!(
        elements(&back)
            .iter()
            .filter_map(|e| if let Element::Text(t) = e {
                Some(t)
            } else {
                None
            })
            .flat_map(|t| &t.paragraphs)
            .flat_map(|p| &p.runs)
            .any(|r| r.math.is_some())
    );
    assert!(
        elements(&imported)
            .iter()
            .all(|e| !matches!(e, Element::Drawing { .. }))
    );
}

#[test]
fn notes_links_backgrounds_and_literal_text_survive() {
    let p = compile(
        "#set page(fill: rgb(\"eeddcc\"))\n#metadata((typptx: \"speaker-note\", text: \"Speaker notes 日本語\\nSecond line\"))\n#link(\"https://example.com/?a=1&b=2\")[Website]\n#text(\"#pagebreak() [literal] $math$ \\\\ \")\n#pagebreak()\nSecond slide",
    );
    let (imported, back, _) = roundtrip(&p);
    assert_eq!(imported.slides.len(), 2);
    assert_eq!(back.slides.len(), 2);
    assert_eq!(back.slides[0].notes, p.slides[0].notes);
    assert_eq!(back.slides[0].background, Some([238, 221, 204, 255]));
    assert!(text(&back).contains("#pagebreak() [literal] $math$ \\"));
    assert!(elements(&back).iter().filter_map(|e|if let Element::Text(t)=e{Some(t)}else{None})
        .flat_map(|t|&t.paragraphs).flat_map(|p|&p.runs)
        .any(|r|matches!(&r.hyperlink,Some(LinkTarget::Url(u)) if u=="https://example.com/?a=1&b=2")));
}

fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
fn rels(items: &[(&str, &str, &str)]) -> String {
    format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
        items
            .iter()
            .map(|(id, kind, target)| format!(
                "<Relationship Id=\"{id}\" Type=\"{R}/{kind}\" Target=\"{target}\"/>"
            ))
            .collect::<String>()
    )
}
fn slide(body: &str) -> String {
    format!(
        "<p:sld xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><p:cSld><p:spTree>{body}</p:spTree></p:cSld></p:sld>"
    )
}
fn shape(text: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Text\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"3810000\" cy=\"1270000\"/></a:xfrm><a:prstGeom prst=\"rect\"/><a:noFill/></p:spPr><p:txBody><a:bodyPr lIns=\"0\" rIns=\"0\" tIns=\"0\" bIns=\"0\"/><a:lstStyle/><a:p><a:pPr><a:defRPr sz=\"1800\"><a:latin typeface=\"Libertinus Serif\"/></a:defRPr></a:pPr><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"
    )
}
fn fixture(body: &str, extras: Vec<(&str, String)>) -> Vec<u8> {
    let mut parts = vec![
        (
            "_rels/.rels",
            rels(&[("document", "officeDocument", "ppt/presentation.xml")]),
        ),
        (
            "ppt/presentation.xml",
            format!(
                "<p:presentation xmlns:p=\"{P}\" xmlns:r=\"{R}\"><p:sldIdLst><p:sldId id=\"256\" r:id=\"slide\"/></p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"6858000\"/></p:presentation>"
            ),
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            rels(&[("slide", "slide", "slides/slide1.xml")]),
        ),
        ("ppt/slides/slide1.xml", slide(body)),
    ];
    parts.extend(extras);
    zip(&parts)
}

#[test]
fn arbitrary_pptx_text_is_escaped_as_content_not_typst_code() {
    let bytes = fixture(
        &shape("#panic(&quot;injected&quot;) [x] $x$ &amp; 日本語"),
        vec![],
    );
    let p = pptx::read(&bytes).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let (back, _) = compile_import(&p);
    assert_eq!(back.slides.len(), 1);
    assert!(text(&back).contains("#panic(\"injected\") [x] $x$ & 日本語"));
}

#[test]
fn cli_detects_pptx_and_preserves_existing_outputs_on_unsupported_objects() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.PPTX");
    fs::write(&input, fixture(&shape("Editable text"), vec![])).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(dir.path().join("input.typ").exists());
    let chart = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"3\" name=\"Chart\"/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"1270000\"/></p:xfrm><a:graphic><a:graphicData uri=\"unsupported-chart\"/></a:graphic></p:graphicFrame>";
    fs::write(&input, fixture(chart, vec![])).unwrap();
    let output = dir.path().join("existing.typ");
    fs::write(&output, "Keep this source").unwrap();
    let report = dir.path().join("report.json");
    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(fs::read_to_string(&output).unwrap(), "Keep this source");
    assert!(
        fs::read_to_string(report)
            .unwrap()
            .contains("unsupported_pptx_object")
    );
    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--skip-unsupported")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn slide_order_comes_from_relationships_not_part_names() {
    let bytes = zip(&[
        (
            "_rels/.rels",
            rels(&[("document", "officeDocument", "deck/main.xml")]),
        ),
        (
            "deck/main.xml",
            format!(
                "<p:presentation xmlns:p=\"{P}\" xmlns:r=\"{R}\"><p:sldIdLst><p:sldId id=\"300\" r:id=\"b\"/><p:sldId id=\"257\" r:id=\"a\"/></p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"6858000\"/></p:presentation>"
            ),
        ),
        (
            "deck/_rels/main.xml.rels",
            rels(&[
                ("a", "slide", "pages/first.xml"),
                ("b", "slide", "pages/second%20page.xml"),
            ]),
        ),
        (
            "deck/pages/first.xml",
            slide(&shape("Last in presentation")),
        ),
        (
            "deck/pages/second page.xml",
            slide(&shape("First in presentation")),
        ),
    ]);
    let p = pptx::read(&bytes).unwrap();
    assert_eq!(p.slides.len(), 2);
    let label = |s: &Slide| {
        s.elements
            .iter()
            .flat_map(Element::walk)
            .filter_map(|e| {
                if let Element::Text(t) = e {
                    Some(t)
                } else {
                    None
                }
            })
            .flat_map(|t| &t.paragraphs)
            .flat_map(|p| &p.runs)
            .map(|r| r.text.as_str())
            .collect::<String>()
    };
    assert_eq!(label(&p.slides[0]), "First in presentation");
    assert_eq!(label(&p.slides[1]), "Last in presentation");
}

#[test]
fn placeholders_inherit_geometry_fonts_and_theme_colors_without_template_text() {
    let actual = "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Title\"/><p:nvPr><p:ph type=\"title\" idx=\"5\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>Real title</a:t></a:r></a:p></p:txBody></p:sp>";
    let template=shape("Template text").replace("<p:nvPr/>","<p:nvPr><p:ph type=\"title\" idx=\"5\"/></p:nvPr>")
        .replace("<a:lstStyle/>","<a:lstStyle><a:lvl1pPr><a:defRPr sz=\"2800\"><a:solidFill><a:schemeClr val=\"accent1\"><a:tint val=\"50000\"/></a:schemeClr></a:solidFill></a:defRPr></a:lvl1pPr></a:lstStyle>");
    let layout = format!(
        "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><p:cSld><p:spTree>{template}</p:spTree></p:cSld></p:sldLayout>"
    );
    let master = format!(
        "<p:sldMaster xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></p:bgPr></p:bg><p:spTree>{}</p:spTree></p:cSld><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz=\"3600\" b=\"1\"><a:latin typeface=\"+mj-lt\"/></a:defRPr></a:lvl1pPr></p:titleStyle></p:txStyles></p:sldMaster>",
        shape("Master label")
    );
    let theme = format!(
        "<a:theme xmlns:a=\"{A}\"><a:themeElements><a:clrScheme name=\"Test\"><a:accent1><a:srgbClr val=\"ABCDEF\"/></a:accent1></a:clrScheme><a:fontScheme name=\"Test\"><a:majorFont><a:latin typeface=\"Libertinus Serif\"/></a:majorFont><a:minorFont><a:latin typeface=\"Arial\"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"
    );
    let bytes = fixture(
        actual,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")]),
            ),
            ("ppt/slideLayouts/layout.xml", layout),
            (
                "ppt/slideLayouts/_rels/layout.xml.rels",
                rels(&[("master", "slideMaster", "../slideMasters/master.xml")]),
            ),
            ("ppt/slideMasters/master.xml", master),
            (
                "ppt/slideMasters/_rels/master.xml.rels",
                rels(&[("theme", "theme", "../theme/custom.xml")]),
            ),
            ("ppt/theme/custom.xml", theme),
        ],
    );
    let p = pptx::read(&bytes).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.slides[0].background, Some([17, 34, 51, 255]));
    assert!(!text(&p).contains("Template text"));
    let title = elements(&p)
        .into_iter()
        .find_map(|e| {
            if let Element::Text(t) = e {
                (t.paragraphs[0].runs[0].text == "Real title").then_some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(
        title.bounds,
        Rect {
            x: 10.,
            y: 20.,
            width: 300.,
            height: 100.
        }
    );
    assert_eq!(title.paragraphs[0].runs[0].style.size, 28.);
    assert_eq!(
        title.paragraphs[0].runs[0].style.color,
        [213, 230, 247, 255]
    );
    assert!(title.paragraphs[0].runs[0].style.bold);
    let (back, source) = compile_import(&p);
    assert_eq!(text(&back).matches("Master label").count(), 1);
    assert!(source.contains("layout: layout-1"));
    let bundle = typst_source::write(&p, "deck.assets").unwrap();
    let theme = bundle
        .assets
        .iter()
        .find(|a| a.path == "deck.theme.typ")
        .unwrap();
    assert!(String::from_utf8_lossy(&theme.bytes).contains("background: ["));
}

#[test]
fn merged_cells_and_transformed_vectors_stay_editable() {
    let p = compile(
        "#table(columns: (100pt, 100pt), rows: (35pt, 35pt), inset: 4pt, table.cell(colspan: 2, fill: yellow)[Merged], [Left], [Right])\n#v(30pt)\n#rotate(25deg)[#rect(width: 80pt, height: 30pt, fill: blue)]",
    );
    let (imported, back, source) = roundtrip(&p);
    for p in [&imported, &back] {
        assert!(
            elements(p)
                .iter()
                .any(|e| matches!(e,Element::Table(t) if t.cells.iter().any(|c|c.column_span==2)))
        );
        assert!(
            elements(p)
                .iter()
                .any(|e| matches!(e,Element::Shape(s) if s.fill.is_some()))
        );
    }
    assert!(source.contains("#curve("));
    assert_eq!(text(&back).matches("Merged").count(), 1);
}

#[test]
fn pictures_keep_original_bytes_in_generated_assets() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("tiny.png");
    image::RgbaImage::from_pixel(8, 4, image::Rgba([12, 145, 211, 255]))
        .save(&image)
        .unwrap();
    let path = dir.path().join("image.typ");
    fs::write(&path,"#set page(width: 400pt, height: 300pt, margin: 20pt)\n#image(\"tiny.png\", width: 100pt, alt: \"Original image\")").unwrap();
    let world = CompilerWorld::new(&path, None, &[], &[]).unwrap();
    let p = lower::convert(&world.compile().unwrap().0).unwrap();
    let (imported, back, _) = roundtrip(&p);
    let bundle = typst_source::write(&imported, "media.assets").unwrap();
    let original = fs::read(image).unwrap();
    assert!(bundle.assets.iter().any(|a| a.bytes == original));
    assert!(
        elements(&back)
            .iter()
            .any(|e| matches!(e,Element::Picture{alt:Some(alt),..} if alt=="Original image"))
    );
}

#[test]
fn invalid_relationships_and_xml_entities_are_rejected() {
    let bytes = zip(&[(
        "_rels/.rels",
        rels(&[("document", "officeDocument", "../../outside.xml")]),
    )]);
    assert!(
        pptx::read(&bytes)
            .unwrap_err()
            .to_string()
            .contains("escapes")
    );
    let bytes = zip(&[
        (
            "_rels/.rels",
            rels(&[("document", "officeDocument", "ppt/presentation.xml")]),
        ),
        (
            "ppt/presentation.xml",
            format!(
                "<!DOCTYPE p:presentation [<!ENTITY external SYSTEM \"file:///etc/passwd\">]><p:presentation xmlns:p=\"{P}\">&external;</p:presentation>"
            ),
        ),
    ]);
    assert!(pptx::read(&bytes).is_err());
    assert!(typst_source::write(&compile("Text"), "../escape").is_err());
}

#[test]
fn click_visibility_and_logical_slides_survive_both_source_formats() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let world = CompilerWorld::new(
        &root.join("powerpoint/animations.typ"),
        Some(&root),
        &[],
        &[],
    )
    .unwrap();
    let original = lower::convert(&world.compile().unwrap().0).unwrap();
    let imported = pptx::read(&pptx::write(&original).unwrap()).unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    fn states(p: &Presentation) -> Vec<Vec<String>> {
        p.slides
            .iter()
            .map(|s| {
                let steps = s
                    .animation
                    .as_ref()
                    .map_or(vec![(0..s.elements.len()).collect()], |a| {
                        a.steps.iter().map(|s| s.visible.clone()).collect()
                    });
                steps
                    .into_iter()
                    .map(|visible: Vec<usize>| {
                        let mut view = p.clone();
                        view.slides = vec![s.clone()];
                        view.slides[0].elements =
                            visible.into_iter().map(|i| s.elements[i].clone()).collect();
                        text(&view)
                            .chars()
                            .filter(|c| !c.is_whitespace() && *c != '\u{200b}')
                            .collect::<String>()
                    })
                    .collect()
            })
            .collect()
    }
    assert_eq!(states(&imported), states(&original));
    for package in [
        typst_source::SlidePackage::Touying,
        typst_source::SlidePackage::Plain,
    ] {
        let (back, _) = compile_import_with(&imported, package);
        assert_eq!(states(&back), states(&original), "{package:?}");
        let twice = pptx::read(&pptx::write(&back).unwrap()).unwrap();
        assert_eq!(states(&twice), states(&original), "{package:?}");
    }
}

#[test]
fn shared_custom_theme_and_slide_links_survive() {
    let original = compile(
        "#set page(background: place(top + left)[#rect(width: 720pt, height: 5pt, fill: blue)])\n#link(<destination>)[Next slide]\n#pagebreak()\nSecond slide <destination>",
    );
    let imported = pptx::read(&pptx::write(&original).unwrap()).unwrap();
    let bundle = typst_source::write(&imported, "deck.assets").unwrap();
    let theme = String::from_utf8(
        bundle
            .assets
            .iter()
            .find(|a| a.path == "deck.theme.typ")
            .unwrap()
            .bytes
            .clone(),
    )
    .unwrap();
    assert_eq!(theme.matches("#let layout-").count(), 1);
    assert_eq!(bundle.source.matches("layout: layout-1").count(), 2);
    assert!(theme.contains("#curve("));
    for package in [
        typst_source::SlidePackage::Touying,
        typst_source::SlidePackage::Plain,
    ] {
        let (back, _) = compile_import_with(&imported, package);
        assert_eq!(back.slides.len(), 2);
        assert!(elements(&back).iter().any(|e| {
            match e {
                Element::Text(t) => t
                    .paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .any(|r| r.hyperlink == Some(LinkTarget::Slide(2))),
                Element::Linked {
                    target: LinkTarget::Slide(2),
                    ..
                } => true,
                _ => false,
            }
        }));
        assert!(back.slides.iter().all(|s| {
            s.page_style
                .as_ref()
                .is_some_and(|s| !s.decorations.is_empty())
        }));
    }
}

#[test]
fn conflicting_theme_and_report_paths_leave_existing_files_intact() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("deck.pptx");
    fs::write(&input, fixture(&shape("Hello"), vec![])).unwrap();
    let output = dir.path().join("deck.typ");
    let theme = dir.path().join("deck.theme.typ");
    fs::write(&output, "existing source").unwrap();
    fs::write(&theme, "existing theme").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&input)
        .arg("--report")
        .arg(&theme)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("distinct"));
    assert_eq!(fs::read_to_string(output).unwrap(), "existing source");
    assert_eq!(fs::read_to_string(theme).unwrap(), "existing theme");
}

#[test]
fn roots_accents_scripts_and_math_decorations_remain_native() {
    let p = compile(
        "$ root(3, x) + binom(n, k) + sum_(i=1)^n i + hat(x) + overbrace(a+b) + cancel(x) + bb(R) + attach(x, tl: 2, bl: 1) $",
    );
    let (_, back, _) = roundtrip(&p);
    assert!(
        elements(&back)
            .iter()
            .filter_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .flat_map(|t| &t.paragraphs)
            .flat_map(|p| &p.runs)
            .any(|r| r.math.is_some())
    );
}

#[test]
fn rectangular_custom_picture_masks_keep_original_media_and_crop() {
    let dir = tempfile::tempdir().unwrap();
    image::RgbaImage::from_pixel(100, 50, image::Rgba([12, 145, 211, 255]))
        .save(dir.path().join("image.png"))
        .unwrap();
    let path = dir.path().join("source.typ");
    fs::write(&path, "#set page(width: 400pt, height: 300pt, margin: 20pt)\n#box(width: 70pt, height: 35pt, clip: true)[#image(\"image.png\", width: 100pt)]").unwrap();
    let world = CompilerWorld::new(&path, None, &[], &[]).unwrap();
    let p = lower::convert(&world.compile().unwrap().0).unwrap();
    let (imported, back, _) = roundtrip(&p);
    for p in [&imported, &back] {
        assert!(
            elements(p)
                .iter()
                .any(|e| matches!(e, Element::Picture { clip: Some(_), .. }))
        );
    }
    let bundle = typst_source::write(&imported, "deck.assets").unwrap();
    assert!(
        bundle
            .assets
            .iter()
            .any(|a| a.bytes == fs::read(dir.path().join("image.png")).unwrap())
    );
}
