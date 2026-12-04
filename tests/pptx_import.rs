use std::{
    fs,
    io::{Cursor, Write},
    process::Command,
};
use typptx::{ir::*, lower, pptx, typst_source, world::CompilerWorld};

#[path = "pptx_import/reflow.rs"]
mod reflow;

#[path = "pptx_import/math_roundtrip.rs"]
mod math_roundtrip;

#[path = "pptx_import/math_defaults.rs"]
mod math_defaults;

#[path = "pptx_import/package.rs"]
mod package;

#[path = "pptx_import/input_values.rs"]
mod input_values;

#[path = "pptx_import/mce.rs"]
mod mce;

#[path = "pptx_import/effects.rs"]
mod effects;

#[path = "pptx_import/animations.rs"]
mod animations;

#[path = "pptx_import/tables.rs"]
mod tables;

#[path = "pptx_import/image_theme.rs"]
mod image_theme;

#[path = "pptx_import/picture_effects.rs"]
mod picture_effects;

#[path = "pptx_import/text_inheritance.rs"]
mod text_inheritance;

#[path = "pptx_import/charts.rs"]
mod charts;

#[path = "pptx_import/chart_drawings.rs"]
mod chart_drawings;

#[path = "pptx_import/bubble_charts.rs"]
mod bubble_charts;

#[path = "pptx_import/stock_charts.rs"]
mod stock_charts;

#[path = "pptx_import/trendlines.rs"]
mod trendlines;

#[path = "pptx_import/chart_categories.rs"]
mod chart_categories;

#[path = "pptx_import/chart_picture_markers.rs"]
mod chart_picture_markers;

#[path = "pptx_import/diagrams.rs"]
mod diagrams;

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
        "assets",
        &typst_source::Options {
            slide_package,
            layout: typst_source::LayoutMode::Fixed,
        },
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
    let world = CompilerWorld::new(&path, None, &[dir.path().join("assets/fonts")], &[]).unwrap();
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
    // Structural assertions cover code in the slide file, layouts, and editable figures.
    let mut source = bundle.source;
    for module in bundle.assets.iter().filter(|a| a.path.ends_with(".typ")) {
        source.push_str(std::str::from_utf8(&module.bytes).unwrap());
    }
    (converted, source)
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

// Compare rendering independently of preserved native XML: equivalent Office
// settings may have different source spellings and dependency graphs.
fn preview_elements(p: &Presentation) -> Vec<&Element> {
    fn append<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
        if let Element::Chart(chart) = e {
            for e in &chart.preview {
                append(e, out);
            }
        } else {
            out.push(e);
        }
    }
    let mut out = Vec::new();
    for e in p.slides.iter().flat_map(|s| &s.elements) {
        append(e, &mut out);
    }
    out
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
    numbered_fixture(body, extras, 1)
}
fn numbered_fixture(body: &str, extras: Vec<(&str, String)>, number: i64) -> Vec<u8> {
    let mut parts = vec![
        (
            "_rels/.rels",
            rels(&[("document", "officeDocument", "ppt/presentation.xml")]),
        ),
        (
            "ppt/presentation.xml",
            format!(
                "<p:presentation xmlns:p=\"{P}\" xmlns:r=\"{R}\" firstSlideNum=\"{number}\"><p:sldIdLst><p:sldId id=\"256\" r:id=\"slide\"/></p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"6858000\"/></p:presentation>"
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
    assert!(!dir.path().join("input.pdf").exists());
    for file in [
        "theme/theme.typ",
        "theme/typography.typ",
        "theme/layouts.typ",
    ] {
        assert!(dir.path().join(file).exists());
    }
    assert_eq!(
        fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().is_file() && e.path().extension().is_some_and(|ext| ext == "typ"))
            .count(),
        1
    );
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
fn cli_compile_writes_pdf_beside_the_chosen_source_and_checks_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.pptx");
    fs::write(&input, fixture(&shape("Editable text"), vec![])).unwrap();
    let source = dir.path().join("new folder/imported.typ");
    let pdf = source.with_extension("pdf");
    let run = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_typptx"));
        command.arg(&input).arg("--compile").arg("-o").arg(&source);
        command
    };
    let collision = run().arg("--report").arg(&pdf).output().unwrap();
    assert!(!collision.status.success());
    assert!(String::from_utf8_lossy(&collision.stderr).contains("distinct"));
    assert!(!source.exists() && !pdf.exists());

    for package in ["plain", "touying"] {
        let result = run().args(["--typst-format", package]).output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            fs::read_to_string(&source)
                .unwrap()
                .contains("Editable text")
        );
        assert!(fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
        fs::remove_file(&pdf).unwrap();
    }

    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&source)
        .arg("--compile")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("--compile is only available for PPTX input")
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
            "deck/pages/second%20page.xml",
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
        "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><p:cSld name=\"序章 &amp; &quot;背景&quot;\"><p:spTree>{template}</p:spTree></p:cSld></p:sldLayout>"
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
    assert!(source.contains(r#"layout: "序章 & \"背景\"""#));
    assert!(source.contains("layout: layout-1"));
    let bundle = typst_source::write(&p, "assets").unwrap();
    let theme = bundle
        .assets
        .iter()
        .find(|a| a.path == "theme/layouts.typ")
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
    let bundle = typst_source::write(&imported, "media").unwrap();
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
            .contains("missing PPTX part: outside.xml")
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
    let bundle = typst_source::write(&imported, "assets").unwrap();
    let theme = String::from_utf8(
        bundle
            .assets
            .iter()
            .find(|a| a.path == "theme/layouts.typ")
            .unwrap()
            .bytes
            .clone(),
    )
    .unwrap();
    assert_eq!(theme.matches("#let layout-").count(), 1);
    let components = bundle
        .assets
        .iter()
        .find(|a| a.path == "theme/theme.typ")
        .unwrap();
    assert!(String::from_utf8_lossy(&components.bytes).contains("layout: layout-1"));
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
    let theme = dir.path().join("theme/theme.typ");
    fs::create_dir_all(theme.parent().unwrap()).unwrap();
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
fn nested_theme_assets_resolve_from_both_modules_and_remain_relocatable() {
    let mut p = compile("Relocatable bundle");
    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(8, 4, image::Rgba([12, 145, 211, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let bytes = png.into_inner();
    let picture = |x, y| Element::Picture {
        bounds: Rect {
            x,
            y,
            width: 80.,
            height: 40.,
        },
        clip: None,
        extension: "png".into(),
        bytes: bytes.clone(),
        svg: None,
        alt: None,
    };
    p.slides[0].elements.insert(0, picture(0., 0.));
    p.slides[0].elements.push(picture(400., 150.));
    p.slides[0].page_style = Some(PageStyle {
        layout_name: None,
        layout_type: None,
        template_positioned: false,
        source_slide: 1,
        decorations: vec![0],
    });
    let bundle = typst_source::write(&p, "assets/media folder").unwrap();
    assert_eq!(bundle.assets.iter().filter(|a| a.bytes == bytes).count(), 1);
    for file in [
        "theme/theme.typ",
        "theme/typography.typ",
        "theme/layouts.typ",
    ] {
        assert!(bundle.assets.iter().any(|a| a.path == file));
    }
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("slides.typ"), &bundle.source).unwrap();
    for a in &bundle.assets {
        let path = original.join(&a.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &a.bytes).unwrap();
    }
    let moved = dir.path().join("moved project");
    fs::rename(original, &moved).unwrap();
    let world = CompilerWorld::new(
        &moved.join("slides.typ"),
        None,
        &[moved.join("assets/media folder/fonts")],
        &[],
    )
    .unwrap();
    let back = lower::convert(&world.compile().unwrap().0).unwrap();
    assert_eq!(
        elements(&back)
            .iter()
            .filter(|e| matches!(e, Element::Picture { .. }))
            .count(),
        2
    );
    assert_eq!(
        fs::read_dir(&moved)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().is_file())
            .count(),
        1
    );
}

#[test]
fn output_files_cannot_replace_generated_directories() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.pptx");
    fs::write(&input, fixture(&shape("Hello"), vec![])).unwrap();
    let output = dir.path().join("slides.typ");
    let report = dir.path().join("theme");
    fs::write(&output, "existing source").unwrap();
    fs::write(&report, "existing report").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--report")
        .arg(&report)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("distinct"));
    assert_eq!(fs::read_to_string(output).unwrap(), "existing source");
    assert_eq!(fs::read_to_string(report).unwrap(), "existing report");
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
fn hidden_matrix_cells_and_display_math_survive_import() {
    let p = compile("$ mat(a, std.hide(b); std.hide(c), std.hide(d)) $\n\nInline $frac(x,y)$.");
    let imported = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    for format in [
        typst_source::SlidePackage::Touying,
        typst_source::SlidePackage::Plain,
    ] {
        let (back, _) = compile_import_with(&imported, format);
        let math: Vec<_> = elements(&back)
            .into_iter()
            .filter_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .flat_map(|t| &t.paragraphs)
            .flat_map(|p| &p.runs)
            .filter(|r| r.math.is_some())
            .collect();
        assert_eq!(math.len(), 2);
        assert!(!math[0].math_inline, "display math became inline");
        assert!(math[1].math_inline, "inline math became display");
        fn matrix(m: &MathExpr) -> Option<&Vec<Vec<MathExpr>>> {
            match m {
                MathExpr::Matrix { rows, .. } => Some(rows),
                MathExpr::Delimiter { body, .. } | MathExpr::Styled { body, .. } => matrix(body),
                MathExpr::Sequence(items) => items.iter().find_map(matrix),
                _ => None,
            }
        }
        let rows = matrix(math[0].math.as_ref().unwrap()).unwrap();
        assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
        assert!(matches!(rows[0][1], MathExpr::Phantom { .. }));
        assert!(matches!(rows[1][0], MathExpr::Phantom { .. }));
        assert!(matches!(rows[1][1], MathExpr::Phantom { .. }));
    }
}

#[test]
fn matrix_fence_heights_follow_source_layout_and_survive_roundtrips() {
    let p = compile(
        r#"
        $ mat(a,b;c,d) $
        $ mat(a,std.hide(b);std.hide(c),std.hide(d)) $
        $ mat(a,b;std.hide(c),std.hide(d)) $
        $ mat(a,b;frac(1,2),d) $
        $ mat(a,b;std.hide(frac(1,2)),std.hide(d)) $
        $ mat(a,b;c,d; row-gap: #1em, delim: "[") $
        $ vec(a, b, c) $
        $ cases(a, b) $
        $ frac(mat(a;b), 2) $
        $ mat(mat(a;b); mat(c;d)) $
        $ mat(a;b;c;d;e;f;g;h;i;j;k;l) $
    "#,
    );
    fn collect(m: &MathExpr, out: &mut Vec<f64>) {
        match m {
            MathExpr::Delimiter {
                body,
                min_size,
                open,
                close,
            } => {
                if !open.is_empty() || !close.is_empty() {
                    let size = min_size.unwrap_or_else(|| {
                        panic!("source fence height was lost at {}: {m:?}", out.len())
                    });
                    out.push(size.ascent + size.descent);
                }
                collect(body, out);
            }
            MathExpr::Sequence(s) | MathExpr::Rows(s) => {
                for m in s {
                    collect(m, out);
                }
            }
            MathExpr::Matrix { rows, .. } => {
                for m in rows.iter().flatten() {
                    collect(m, out);
                }
            }
            MathExpr::Fraction {
                numerator,
                denominator,
                ..
            } => {
                collect(numerator, out);
                collect(denominator, out);
            }
            MathExpr::Styled { body, .. } | MathExpr::Phantom { body } => collect(body, out),
            _ => {}
        }
    }
    fn heights(p: &Presentation) -> Vec<f64> {
        let mut out = vec![];
        for e in elements(p) {
            if let Element::Text(t) = e {
                for m in t
                    .paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .filter_map(|r| r.math.as_ref())
                {
                    collect(m, &mut out);
                }
            }
        }
        out
    }
    let before = heights(&p);
    assert_eq!(before.len(), 13);
    assert_eq!(before[0], before[1]);
    assert_eq!(before[0], before[2]);
    assert_eq!(before[3], before[4]);
    assert!(before[3] > before[0]);
    assert!(before[5] > before[0]);
    assert!(
        before[12] > 8.0,
        "assembled tall fences need their complete height"
    );
    let (imported, back, _) = roundtrip(&p);
    for after in [heights(&imported), heights(&back)] {
        assert_eq!(before.len(), after.len());
        for (a, b) in before.iter().zip(after) {
            assert!((a - b).abs() < 0.002, "fence changed from {a}em to {b}em");
        }
    }
}

#[test]
fn equation_array_alignment_and_literal_ampersands_stay_distinct() {
    let p = compile("$ a &= b \\ c &= d + \"&\" $");
    let (imported, back, _) = roundtrip(&p);
    for deck in [&imported, &back] {
        fn count(m: &MathExpr) -> (usize, usize) {
            match m {
                MathExpr::AlignPoint => (1, 0),
                MathExpr::Text(t) => (0, t.matches('&').count()),
                MathExpr::Sequence(items) | MathExpr::Rows(items) => items
                    .iter()
                    .map(count)
                    .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)),
                MathExpr::Styled { body, .. } => count(body),
                _ => (0, 0),
            }
        }
        let counts = elements(deck)
            .into_iter()
            .filter_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .flat_map(|t| &t.paragraphs)
            .flat_map(|p| &p.runs)
            .filter_map(|r| r.math.as_ref())
            .map(count)
            .collect::<Vec<_>>();
        assert_eq!(counts, [(2, 1)]);
    }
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
    let bundle = typst_source::write(&imported, "assets").unwrap();
    assert!(
        bundle
            .assets
            .iter()
            .any(|a| a.bytes == fs::read(dir.path().join("image.png")).unwrap())
    );
}

#[test]
fn group_fills_follow_nested_groups_and_keep_child_overrides() {
    let group = |id, fill: &str, body: &str| {
        format!(
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"Group\"/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"9144000\" cy=\"6858000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"9144000\" cy=\"6858000\"/></a:xfrm>{fill}</p:grpSpPr>{body}</p:grpSp>"
        )
    };
    let inherited = shape("Inherited").replace("<a:noFill/>", "<a:grpFill/>");
    let explicit = shape("Own color").replace("id=\"2\"", "id=\"3\"").replace(
        "<a:noFill/>",
        "<a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill>",
    );
    let inner = group(5, "<a:grpFill/>", &(inherited + &explicit));
    let body = group(
        4,
        "<a:solidFill><a:srgbClr val=\"FF0000\"><a:alpha val=\"50000\"/></a:srgbClr></a:solidFill>",
        &inner,
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let fills: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s) => s.fill.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(
        fills,
        vec![
            Brush::Solid {
                color: [255, 0, 0, 128]
            },
            Brush::Solid {
                color: [0, 255, 0, 255]
            }
        ]
    );
    let (back, _) = compile_import(&p);
    assert!(text(&back).contains("Inherited"));
    assert!(text(&back).contains("Own color"));

    // Without a parent fill, grpFill must not fall back to a theme fillRef.
    let orphan = shape("No fill").replace("<a:noFill/>", "<a:grpFill/>");
    let p = pptx::read(&fixture(&orphan, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert!(!elements(&p).iter().any(|e| matches!(e, Element::Shape(_))));
    assert_eq!(text(&p), "No fill");
}

#[test]
fn layout_placeholders_match_master_types_with_independent_indices() {
    let placeholder = |kind: &str, idx: u32, value: &str, x: Option<u32>| {
        let source = shape(value)
            .replace("id=\"2\"", &format!("id=\"{}\"", idx + 100))
            .replace(
                "<p:nvPr/>",
                &format!("<p:nvPr><p:ph type=\"{kind}\" idx=\"{idx}\"/></p:nvPr>"),
            );
        if let Some(x) = x {
            source.replace("x=\"127000\"", &format!("x=\"{}\"", x * 12700))
        } else {
            let start = source.find("<p:spPr>").unwrap();
            let end = source.find("</p:spPr>").unwrap() + "</p:spPr>".len();
            format!("{}<p:spPr/>{}", &source[..start], &source[end..])
        }
    };
    let mut actual = String::new();
    let mut layout = String::new();
    let mut master = placeholder("body", 12, "Wrong master", Some(900));
    for (kind, layout_idx, master_idx, value, x) in [
        ("dt", 10, 2, "Date", 10),
        ("ftr", 11, 3, "Footer", 20),
        ("sldNum", 12, 4, "18", 30),
    ] {
        // PowerPoint can omit the type on the slide; the matching layout
        // supplies it before the master lookup.
        actual.push_str(
            &placeholder(kind, layout_idx, value, None).replace(&format!(" type=\"{kind}\""), ""),
        );
        layout.push_str(&placeholder(kind, layout_idx, "Layout prompt", None));
        master.push_str(&placeholder(kind, master_idx, "Master prompt", Some(x)));
    }
    let p = pptx::read(&fixture(&actual, vec![
        ("ppt/slides/_rels/slide1.xml.rels", rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")])),
        ("ppt/slideLayouts/layout.xml", format!("<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree>{layout}</p:spTree></p:cSld></p:sldLayout>")),
        ("ppt/slideLayouts/_rels/layout.xml.rels", rels(&[("master", "slideMaster", "../slideMasters/master.xml")])),
        ("ppt/slideMasters/master.xml", format!("<p:sldMaster xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree>{master}</p:spTree></p:cSld></p:sldMaster>")),
    ])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let positions: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some((t.paragraphs[0].runs[0].text.as_str(), t.bounds.x)),
            _ => None,
        })
        .collect();
    assert_eq!(positions, vec![("Date", 10.), ("Footer", 20.), ("18", 30.)]);
    assert!(!text(&p).contains("prompt"));
}

fn with_image(bytes: Vec<u8>, name: &str, image: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new_append(Cursor::new(bytes)).unwrap();
    zip.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(image).unwrap();
    zip.finish().unwrap().into_inner()
}

fn sample_png() -> Vec<u8> {
    let bitmap = image::RgbaImage::from_fn(3, 1, |x, _| match x {
        0 => image::Rgba([0, 0, 0, 255]),
        1 => image::Rgba([255, 255, 255, 128]),
        _ => image::Rgba([255, 0, 0, 255]),
    });
    let mut bytes = Cursor::new(Vec::new());
    bitmap
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn picture_filled_shapes_keep_crops_borders_and_editable_text() {
    let png = sample_png();
    let body = shape("Editable label").replace("<a:noFill/>", "<a:blipFill><a:blip r:embed=\"image\"/><a:srcRect l=\"25000\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"123456\"/></a:solidFill></a:ln>");
    let bytes = with_image(
        fixture(
            &body,
            vec![(
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("image", "image", "../media/pixel.png")]),
            )],
        ),
        "ppt/media/pixel.png",
        &png,
    );
    let p = pptx::read(&bytes).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert!(
        matches!(&p.slides[0].elements[0], Element::Picture { bounds, bytes, clip: Some(_), .. } if bytes == &png && (bounds.width - 400.).abs() < 0.001)
    );
    assert!(
        matches!(&p.slides[0].elements[1], Element::Shape(s) if s.fill.is_none() && s.stroke.is_some())
    );
    assert_eq!(text(&p), "Editable label");
    let (back, _) = compile_import(&p);
    assert!(text(&back).contains("Editable label"));
    assert!(
        elements(&back)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. }))
    );
}

#[test]
fn inherited_picture_fills_resolve_relationships_in_the_layout_part() {
    let png = sample_png();
    let template = shape("Prompt")
        .replace("<p:nvPr/>", "<p:nvPr><p:ph idx=\"7\"/></p:nvPr>")
        .replace("<a:noFill/>", "<a:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>");
    let actual = "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Image\"/><p:nvPr><p:ph idx=\"7\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>";
    let bytes = with_image(
        fixture(
            actual,
            vec![
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[
                        ("layout", "slideLayout", "../slideLayouts/layout.xml"),
                        ("image", "image", "../media/missing.png"),
                    ]),
                ),
                (
                    "ppt/slideLayouts/layout.xml",
                    format!(
                        "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><p:cSld><p:spTree>{template}</p:spTree></p:cSld></p:sldLayout>"
                    ),
                ),
                (
                    "ppt/slideLayouts/_rels/layout.xml.rels",
                    rels(&[("image", "image", "../media/pixel.png")]),
                ),
            ],
        ),
        "ppt/media/pixel.png",
        &png,
    );
    let p = pptx::read(&bytes).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert!(matches!(&p.slides[0].elements[0], Element::Picture { bytes, .. } if bytes == &png));
}

#[test]
fn bitmap_fills_keep_grayscale_duotone_and_opacity_effects() {
    let png = sample_png();
    for (effects, expected) in [
        (
            "<a:duotone><a:srgbClr val=\"123456\"/><a:srgbClr val=\"ABCDEF\"/></a:duotone><a:alphaModFix amt=\"50000\"/>",
            [[18, 52, 86, 128], [171, 205, 239, 64]],
        ),
        (
            "<a:grayscl/><a:alphaModFix amt=\"50000\"/>",
            [[0, 0, 0, 128], [255, 255, 255, 64]],
        ),
    ] {
        let body = shape("").replace("<a:noFill/>", &format!("<a:blipFill><a:blip r:embed=\"image\">{effects}</a:blip><a:stretch><a:fillRect/></a:stretch></a:blipFill>"));
        let bytes = with_image(
            fixture(
                &body,
                vec![(
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("image", "image", "../media/pixel.png")]),
                )],
            ),
            "ppt/media/pixel.png",
            &png,
        );
        let p = pptx::read(&bytes).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let Element::Picture {
            bytes, extension, ..
        } = &p.slides[0].elements[0]
        else {
            panic!("missing picture")
        };
        assert_eq!(extension, "png");
        let bitmap = image::load_from_memory(bytes).unwrap().to_rgba8();
        assert_eq!(bitmap.get_pixel(0, 0).0, expected[0]);
        assert_eq!(bitmap.get_pixel(1, 0).0, expected[1]);
        if effects.contains("grayscl") {
            let pixel = bitmap.get_pixel(2, 0);
            assert_eq!(pixel[0], pixel[1]);
            assert_eq!(pixel[1], pixel[2]);
        }
    }
}

#[test]
fn rotated_connectors_with_zero_height_generate_valid_typst() {
    let connector = "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"2\" name=\"Line\"/></p:nvCxnSpPr><p:spPr><a:xfrm rot=\"5400000\"><a:off x=\"1270000\" y=\"1270000\"/><a:ext cx=\"1270000\" cy=\"0\"/></a:xfrm><a:prstGeom prst=\"line\"/><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln></p:spPr></p:cxnSp>";
    let p = pptx::read(&fixture(connector, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let Element::Group(group) = &p.slides[0].elements[0] else {
        panic!("missing rotated connector")
    };
    assert_eq!(group.bounds.x + group.bounds.width / 2., 150.);
    assert_eq!(group.bounds.y + group.bounds.height / 2., 100.);
    assert_eq!(group.rotation, 90.);
    let (back, _) = compile_import(&p);
    assert!(
        elements(&back)
            .iter()
            .any(|e| matches!(e, Element::Shape(s) if s.stroke.is_some()))
    );
}

#[test]
fn deeply_nested_groups_compile_with_the_generated_touying_theme() {
    let mut p = compile("Deeply grouped text");
    for _ in 0..6 {
        let children = std::mem::take(&mut p.slides[0].elements);
        p.slides[0].elements = vec![Element::group(children)];
    }
    let (back, _) = compile_import(&p);
    assert_eq!(back.slides.len(), 1);
    assert!(text(&back).contains("Deeply grouped text"));
}

#[test]
fn master_body_bullets_apply_only_to_nonempty_placeholder_paragraphs() {
    let ordinary = shape("Text box");
    let placeholder = shape("List item")
        .replace("id=\"2\"", "id=\"3\"")
        .replace("<p:nvPr/>", "<p:nvPr><p:ph/></p:nvPr>")
        .replace("</p:txBody>", "<a:p><a:endParaRPr/></a:p></p:txBody>");
    let p = pptx::read(&fixture(&(ordinary + &placeholder), vec![
        ("ppt/slides/_rels/slide1.xml.rels", rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")])),
        ("ppt/slideLayouts/layout.xml", format!("<p:sldLayout xmlns:p=\"{P}\"><p:cSld><p:spTree/></p:cSld></p:sldLayout>")),
        ("ppt/slideLayouts/_rels/layout.xml.rels", rels(&[("master", "slideMaster", "../slideMasters/master.xml")])),
        ("ppt/slideMasters/master.xml", format!("<p:sldMaster xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree/></p:cSld><p:txStyles><p:bodyStyle><a:lvl1pPr><a:buChar char=\"•\"/></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:buNone/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>")),
    ])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let blocks: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .collect();
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].paragraphs[0].bullet.is_none());
    assert_eq!(blocks[1].paragraphs.len(), 2);
    assert!(blocks[1].paragraphs[0].bullet.is_some());
    assert!(blocks[1].paragraphs[1].bullet.is_none());
}

fn transformed_group(body: &str, attributes: &str) -> String {
    format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"100\" name=\"Group\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm {attributes}><a:off x=\"1270000\" y=\"1905000\"/><a:ext cx=\"5080000\" cy=\"635000\"/><a:chOff x=\"63500\" y=\"127000\"/><a:chExt cx=\"2540000\" cy=\"1270000\"/></a:xfrm></p:grpSpPr>{body}</p:grpSp>"
    )
}

#[test]
fn group_resize_reflows_text_without_scaling_fonts_or_insets() {
    let body = shape("Wide frame")
        .replace("cx=\"3810000\"", "cx=\"1270000\"")
        .replace("lIns=\"0\"", "lIns=\"38100\"");
    let p = pptx::read(&fixture(&transformed_group(&body, ""), vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let text = elements(&p)
        .into_iter()
        .find_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        text.bounds,
        Rect {
            x: 110.,
            y: 155.,
            width: 200.,
            height: 50.
        }
    );
    assert_eq!(text.inset[3], 3.);
    assert_eq!(text.paragraphs[0].runs[0].style.size, 18.);
    let (back, _) = compile_import(&p);
    let runs: Vec<_> = elements(&back)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs)
        .collect();
    assert!(runs.iter().all(|r| (r.style.size - 18.).abs() < 1e-6));
    assert_eq!(
        runs.iter().map(|r| r.text.as_str()).collect::<String>(),
        "Wide frame"
    );
}

#[test]
fn reflected_nested_groups_keep_text_readable_and_rotations_intact() {
    for (outer, inner, mirrored) in [
        ("flipH=\"1\"", "", true),
        ("flipV=\"1\"", "", true),
        ("flipH=\"1\" flipV=\"1\"", "", false),
        ("flipH=\"1\"", "flipH=\"1\"", false),
    ] {
        let body = transformed_group(&shape("Readable"), &format!("rot=\"1800000\" {inner}"));
        let p = pptx::read(&fixture(&transformed_group(&body, outer), vec![])).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let all = elements(&p);
        let text = all
            .iter()
            .find_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(text.mirror_x, mirrored);
        assert!(
            all.iter()
                .any(|e| matches!(e, Element::Group(g) if g.rotation == 30.))
        );
        for e in all {
            if let Element::Group(g) = e {
                assert_eq!(g.bounds, g.content_bounds);
            }
        }
        compile_import(&p);
    }
}

#[test]
fn centered_and_right_aligned_paragraphs_use_the_full_text_frame() {
    for alignment in ["ctr", "r"] {
        let body = shape("Aligned").replace("<a:pPr>", &format!("<a:pPr algn=\"{alignment}\">"));
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        let (back, _) = compile_import(&p);
        let t = elements(&back)
            .into_iter()
            .find_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .unwrap();
        // Alignment needs the complete source frame. A shrink-to-fit paragraph
        // loses the space in which its centered/right-aligned text can move.
        assert_eq!(t.bounds.x, 10.);
        assert_eq!(t.bounds.width, 300.);
        assert_eq!(t.paragraphs[0].alignment, alignment);
    }
}

#[test]
fn trailing_paragraph_spaces_do_not_force_an_extra_line() {
    let mut heights = Vec::new();
    for value in ["One two", "One two                    "] {
        let body = shape(value).replace("cx=\"3810000\"", "cx=\"1270000\"");
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        let (back, _) = compile_import(&p);
        let t = elements(&back)
            .into_iter()
            .find_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .unwrap();
        heights.push(t.bounds.height);
        assert_eq!(text(&back), "One two");
    }
    assert_eq!(heights[0], heights[1]);
}

fn decorated_line(ends: &str, geometry: &str) -> String {
    format!(
        "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"9\" name=\"Arrow\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x=\"1270000\" y=\"1270000\"/><a:ext cx=\"1270000\" cy=\"0\"/></a:xfrm>{geometry}<a:noFill/><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"FF0000\"><a:alpha val=\"50000\"/></a:srgbClr></a:solidFill>{ends}</a:ln></p:spPr></p:cxnSp>"
    )
}

#[test]
fn arrowheads_preserve_endpoints_sizes_alpha_and_editable_geometry() {
    let body = decorated_line(
        "<a:headEnd type=\"triangle\" w=\"sm\" len=\"sm\"/><a:tailEnd type=\"triangle\" w=\"lg\" len=\"lg\"/>",
        "<a:prstGeom prst=\"line\"/>",
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let shapes: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(shapes.len(), 3);
    assert_eq!(
        shapes[0].commands,
        [PathCommand::Move([4., 0.]), PathCommand::Line([90., 0.])]
    );
    for (shape, tip) in shapes[1..].iter().zip([[100., 100.], [200., 100.]]) {
        let PathCommand::Move(p) = shape.commands[0] else {
            panic!("missing tip")
        };
        assert_eq!([shape.bounds.x + p[0], shape.bounds.y + p[1]], tip);
        assert!(shape.bounds.width > 0. && shape.bounds.height > 0.);
    }
    for s in &shapes[1..] {
        assert_eq!(
            s.fill,
            Some(Brush::Solid {
                color: [255, 0, 0, 128]
            })
        );
        assert!(s.stroke.is_none());
        assert_eq!(s.commands.last(), Some(&PathCommand::Close));
    }
    let native = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    assert!(native.diagnostics.is_empty(), "{:?}", native.diagnostics);
    let native_heads: Vec<_> = elements(&native)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s) if s.fill.is_some() => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(native_heads.len(), 2);
    for (before, after) in shapes[1..].iter().zip(native_heads) {
        assert_eq!(before.bounds, after.bounds);
        assert_eq!(before.commands, after.commands);
    }
    let (back, _) = compile_import(&p);
    assert!(
        elements(&back)
            .iter()
            .all(|e| !matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
    );
}

#[test]
fn curved_and_degenerate_connectors_support_all_line_end_types() {
    let geometry = "<a:custGeom><a:pathLst><a:path w=\"100\" h=\"100\" fill=\"none\"><a:moveTo><a:pt x=\"0\" y=\"0\"/></a:moveTo><a:cubicBezTo><a:pt x=\"0\" y=\"0\"/><a:pt x=\"60\" y=\"100\"/><a:pt x=\"100\" y=\"100\"/></a:cubicBezTo></a:path></a:pathLst></a:custGeom>";
    for kind in ["triangle", "stealth", "diamond", "oval", "arrow", "none"] {
        let body = decorated_line(
            &format!("<a:headEnd type=\"{kind}\"/><a:tailEnd type=\"{kind}\"/>"),
            geometry,
        )
        .replace("cy=\"0\"", "cy=\"1270000\"");
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert!(p.diagnostics.is_empty(), "{kind}: {:?}", p.diagnostics);
        assert_eq!(
            p.slides[0].elements.len(),
            if kind == "none" { 1 } else { 3 }
        );
        compile_import(&p);
    }
    for width in ["0", "1270"] {
        let body = decorated_line(
            "<a:headEnd type=\"triangle\"/><a:tailEnd type=\"triangle\"/>",
            "<a:prstGeom prst=\"line\"/>",
        )
        .replace("<a:ext cx=\"1270000\"", &format!("<a:ext cx=\"{width}\""));
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        compile_import(&p);
    }
}

fn rendered_samples(p: &Presentation, points: &[[u32; 2]]) -> Vec<[u8; 4]> {
    let bundle = typst_source::write_with_options(
        p,
        "assets",
        &typst_source::Options {
            slide_package: typst_source::SlidePackage::Plain,
            layout: typst_source::LayoutMode::Fixed,
        },
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    for asset in &bundle.assets {
        let path = dir.path().join(&asset.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &asset.bytes).unwrap();
    }
    let path = dir.path().join("render.typ");
    fs::write(&path, &bundle.source).unwrap();
    let document = CompilerWorld::new(&path, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap()
        .0;
    let bitmap = typst_render::render(&document.pages()[0], &Default::default());
    points
        .iter()
        .map(|[x, y]| {
            let p = bitmap.pixel(x * 2, y * 2).unwrap();
            let paper = 255 - p.alpha();
            [
                p.red().saturating_add(paper),
                p.green().saturating_add(paper),
                p.blue().saturating_add(paper),
                255,
            ]
        })
        .collect()
}

#[test]
fn picture_masks_and_fill_offsets_clip_pixels_without_rasterizing_the_source() {
    let mut buffer = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(10, 10, image::Rgba([255, 0, 0, 255]))
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    let png = buffer.into_inner();
    for (geometry, fill_rect, crop, points, colors) in [
        (
            "ellipse",
            "",
            "",
            vec![[160, 70], [12, 22], [300, 110]],
            vec![[255, 0, 0, 255], [255, 255, 255, 255], [255, 255, 255, 255]],
        ),
        (
            "rect",
            "l=\"10000\" r=\"10000\"",
            "l=\"25000\"",
            vec![[160, 70], [20, 70], [300, 70]],
            vec![[255, 0, 0, 255], [255, 255, 255, 255], [255, 255, 255, 255]],
        ),
        (
            "ellipse",
            "l=\"10000\" r=\"10000\"",
            "l=\"25000\"",
            vec![[160, 70], [20, 70], [300, 70], [45, 25]],
            vec![
                [255, 0, 0, 255],
                [255, 255, 255, 255],
                [255, 255, 255, 255],
                [255, 255, 255, 255],
            ],
        ),
    ] {
        let body = shape("").replace("prst=\"rect\"", &format!("prst=\"{geometry}\""))
            .replace("<a:noFill/>",&format!("<a:blipFill><a:blip r:embed=\"image\"/><a:srcRect {crop}/><a:stretch><a:fillRect {fill_rect}/></a:stretch></a:blipFill>"));
        let p = pptx::read(&with_image(
            fixture(
                &body,
                vec![(
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("image", "image", "../media/red.png")]),
                )],
            ),
            "ppt/media/red.png",
            &png,
        ))
        .unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        assert_eq!(
            rendered_samples(&p, &points),
            colors,
            "{geometry} {fill_rect}"
        );
        let bundle = typst_source::write(&p, "assets").unwrap();
        assert!(bundle.assets.iter().any(|a| a.bytes == png));
        compile_import(&p);
    }
}

#[test]
fn inherited_background_images_resolve_their_own_relationships() {
    let png = sample_png();
    let background = "<p:bg><p:bgPr><a:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill></p:bgPr></p:bg>";
    let layout = slide("")
        .replace("p:sld", "p:sldLayout")
        .replace("<p:spTree>", &format!("{background}<p:spTree>"));
    let bytes = with_image(
        fixture(
            &shape("Foreground"),
            vec![
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[
                        ("layout", "slideLayout", "../slideLayouts/layout.xml"),
                        ("image", "image", "../media/missing.png"),
                    ]),
                ),
                ("ppt/slideLayouts/layout.xml", layout),
                (
                    "ppt/slideLayouts/_rels/layout.xml.rels",
                    rels(&[("image", "image", "../media/background.png")]),
                ),
            ],
        ),
        "ppt/media/background.png",
        &png,
    );
    let p = pptx::read(&bytes).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert!(
        matches!(&p.slides[0].elements[0], Element::Picture {bytes,bounds,..} if bytes==&png && bounds.width==720. && bounds.height==540.)
    );
    let (back, _) = compile_import(&p);
    assert!(text(&back).contains("Foreground"));
}

#[test]
fn mislabeled_raster_assets_use_the_actual_encoding() {
    let mut image = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(10, 10, image::Rgb([255, 0, 0]))
        .write_to(&mut image, image::ImageFormat::Jpeg)
        .unwrap();
    let jpeg = image.into_inner();
    let body = shape("").replace(
        "<a:noFill/>",
        "<a:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>",
    );
    let p = pptx::read(&with_image(
        fixture(
            &body,
            vec![(
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("image", "image", "../media/mislabeled.png")]),
            )],
        ),
        "ppt/media/mislabeled.png",
        &jpeg,
    ))
    .unwrap();
    assert!(
        matches!(&p.slides[0].elements[0],Element::Picture{bytes,extension,..} if bytes==&jpeg && matches!(extension.as_str(),"jpg"|"jpeg"))
    );
    compile_import(&p);
}

#[test]
fn gradient_end_colors_extend_to_the_edges_of_the_shape() {
    for stops in [
        "<a:gs pos=\"20000\"><a:srgbClr val=\"ff0000\"/></a:gs><a:gs pos=\"80000\"><a:srgbClr val=\"0000ff\"/></a:gs>",
        "<a:gs pos=\"50000\"><a:srgbClr val=\"ff0000\"/></a:gs>",
    ] {
        let body = shape("").replace(
            "<a:noFill/>",
            &format!(
                "<a:gradFill><a:gsLst>{stops}</a:gsLst><a:lin ang=\"0\" scaled=\"1\"/></a:gradFill>"
            ),
        );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        let colors = rendered_samples(&p, &[[20, 70], [300, 70]]);
        assert_eq!(colors[0], [255, 0, 0, 255]);
        assert_eq!(
            colors[1],
            if stops.contains("0000ff") {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            }
        );
        compile_import(&p);
    }
}

#[test]
fn additional_preset_shapes_preserve_holes_adjustments_and_ellipse_angles() {
    for preset in ["star4", "homePlate", "teardrop", "donut", "frame", "pie"] {
        let body = shape("")
            .replace("prst=\"rect\"", &format!("prst=\"{preset}\""))
            .replace(
                "<a:noFill/>",
                "<a:solidFill><a:srgbClr val=\"ff0000\"/></a:solidFill>",
            );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert!(p.diagnostics.is_empty(), "{preset}: {:?}", p.diagnostics);
        if matches!(preset, "donut" | "frame") {
            assert_eq!(rendered_samples(&p, &[[160, 70]])[0], [255, 255, 255, 255]);
        }
        compile_import(&p);
    }
    let body=shape("").replace("<a:prstGeom prst=\"rect\"/>","<a:prstGeom prst=\"pie\"><a:avLst><a:gd name=\"adj1\" fmla=\"val 2700000\"/><a:gd name=\"adj2\" fmla=\"val 5400000\"/></a:avLst></a:prstGeom>")
        .replace("<a:noFill/>","<a:solidFill><a:srgbClr val=\"ff0000\"/></a:solidFill>");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    let Element::Shape(s) = &p.slides[0].elements[0] else {
        panic!()
    };
    let PathCommand::Move(start) = s.commands[0] else {
        panic!()
    };
    assert!(
        ((start[0] - 150.) - (start[1] - 50.)).abs() < 1e-8,
        "45 degree ray: {start:?}"
    );
    let PathCommand::Cubic(points) = s.commands[1] else {
        panic!()
    };
    assert!((points[2][0] - 150.).abs() < 1e-8 && (points[2][1] - 100.).abs() < 1e-8);
}

#[test]
fn slide_number_fields_use_presentation_numbering_instead_of_cached_tokens() {
    let body = shape("").replace(
        "<a:r><a:t></a:t></a:r>",
        "<a:fld type=\"slidenum\" id=\"n\"><a:t>‹#›</a:t></a:fld>",
    );
    let bytes = numbered_fixture(&body, vec![], 12);
    let p = pptx::read(&bytes).unwrap();
    assert_eq!(text(&p), "12");
}

#[test]
fn table_tracks_are_not_scaled_to_stale_graphic_frame_extents() {
    let body = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Grid\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"3000000\" cy=\"3000000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w=\"3810000\"/><a:gridCol w=\"5080000\"/></a:tblGrid><a:tr h=\"6350000\"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>";
    let body = body.replace(
        "<a:tcPr/>",
        "<a:tcPr><a:solidFill><a:srgbClr val=\"ff0000\"/></a:solidFill></a:tcPr>",
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let Element::Table(t) = &p.slides[0].elements[0] else {
        panic!()
    };
    assert_eq!(t.column_widths, vec![300., 400.]);
    assert_eq!(t.row_heights, vec![500.]);
    assert_eq!(
        [t.bounds.x, t.bounds.y, t.bounds.width, t.bounds.height],
        [10., 20., 700., 500.]
    );
    let (back, _) = compile_import(&p);
    assert!(elements(&back).iter().any(|e| matches!(e, Element::Table(t) if (t.bounds.width-700.).abs()<0.01 && (t.bounds.height-500.).abs()<0.01)));
}

#[test]
fn custom_arc_angles_are_resolved_before_nonuniform_path_scaling() {
    let body = shape("").replace("<a:prstGeom prst=\"rect\"/>", "<a:custGeom><a:avLst/><a:gdLst/><a:pathLst><a:path w=\"100\" h=\"100\"><a:moveTo><a:pt x=\"100\" y=\"50\"/></a:moveTo><a:arcTo wR=\"50\" hR=\"50\" stAng=\"0\" swAng=\"2700000\"/></a:path></a:pathLst></a:custGeom>")
        .replace("<a:noFill/>","<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"ff0000\"/></a:solidFill></a:ln>");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    let Element::Shape(s) = &p.slides[0].elements[0] else {
        panic!()
    };
    let PathCommand::Cubic(points) = s.commands[1] else {
        panic!()
    };
    assert!((points[2][0] - 150. * (1. + 2_f64.sqrt() / 2.)).abs() < 1e-8);
    assert!((points[2][1] - 50. * (1. + 2_f64.sqrt() / 2.)).abs() < 1e-8);
}

#[test]
fn numbered_list_markers_follow_text_color_on_dark_backgrounds() {
    let body=shape("Item").replace("<a:pPr>","<a:pPr marL=\"635000\" indent=\"-254000\"><a:buAutoNum type=\"arabicPeriod\" startAt=\"1\"/>")
        .replace("<a:latin typeface=\"Libertinus Serif\"/>","<a:latin typeface=\"Libertinus Serif\"/><a:solidFill><a:srgbClr val=\"ffff00\"/></a:solidFill>");
    let mut p = pptx::read(&fixture(&body, vec![])).unwrap();
    p.slides[0].background = Some([0, 0, 0, 255]);
    let points: Vec<_> = (40..60)
        .flat_map(|x| (20..50).map(move |y| [x, y]))
        .collect();
    let colors = rendered_samples(&p, &points);
    assert!(
        colors.iter().any(|c| c[0] > 180 && c[1] > 180 && c[2] < 80),
        "Number must be visible before the body text"
    );
    compile_import(&p);
}

#[test]
fn identity_picture_opacity_preserves_original_compressed_media() {
    let png = sample_png();
    for effect in ["<a:alphaModFix/>", "<a:alphaModFix amt=\"100000\"/>"] {
        let body=shape("").replace("<a:noFill/>",&format!("<a:blipFill><a:blip r:embed=\"image\">{effect}</a:blip><a:stretch><a:fillRect/></a:stretch></a:blipFill>"));
        let p = pptx::read(&with_image(
            fixture(
                &body,
                vec![(
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("image", "image", "../media/sample.png")]),
                )],
            ),
            "ppt/media/sample.png",
            &png,
        ))
        .unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        assert!(matches!(&p.slides[0].elements[0],Element::Picture{bytes,..} if bytes==&png));
    }
}

#[test]
fn rotated_frames_larger_than_the_slide_keep_their_own_pivot() {
    let body = shape("")
        .replace("<a:xfrm>", "<a:xfrm rot=\"5400000\">")
        .replace(
            "<a:off x=\"127000\" y=\"254000\"/>",
            "<a:off x=\"4318000\" y=\"-1651000\"/>",
        )
        .replace(
            "<a:ext cx=\"3810000\" cy=\"1270000\"/>",
            "<a:ext cx=\"508000\" cy=\"10160000\"/>",
        )
        .replace(
            "<a:noFill/>",
            "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>",
        );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    let pixels = rendered_samples(&p, &[[100, 270], [100, 140], [600, 270]]);
    assert_eq!(
        pixels,
        vec![[255, 0, 0, 255], [255, 255, 255, 255], [255, 0, 0, 255]]
    );
}

#[test]
fn text_highlights_columns_and_plain_wordart_compile_and_roundtrip() {
    let body = shape("Highlight").replace("<a:bodyPr ", "<a:bodyPr numCol=\"2\" spcCol=\"127000\" ")
        .replace("<a:latin typeface=\"Libertinus Serif\"/>", "<a:latin typeface=\"Libertinus Serif\"/><a:highlight><a:srgbClr val=\"FFFF00\"/></a:highlight>");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    let Element::Text(t) = &p.slides[0].elements[0] else {
        panic!()
    };
    assert_eq!((t.columns, t.column_spacing), (2, 10.));
    assert_eq!(
        t.paragraphs[0].runs[0].style.highlight,
        Some([255, 255, 0, 255])
    );
    let reimport = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    let Element::Text(t) = &reimport.slides[0].elements[0] else {
        panic!()
    };
    assert_eq!((t.columns, t.column_spacing), (2, 10.));
    assert_eq!(
        t.paragraphs[0].runs[0].style.highlight,
        Some([255, 255, 0, 255])
    );
    compile_import(&p);
    let body = shape("1").replace(
        "<a:bodyPr lIns=\"0\" rIns=\"0\" tIns=\"0\" bIns=\"0\"/>",
        "<a:bodyPr><a:prstTxWarp prst=\"textPlain\"/></a:bodyPr>",
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty());
    let (back, _) = compile_import(&p);
    assert_eq!(text(&back), "1");
    let Element::Text(t) = &p.slides[0].elements[0] else {
        panic!()
    };
    assert!(t.fit_to_frame);
}

#[test]
fn official_presets_and_singular_line_groups_preserve_geometry() {
    for name in [
        "flowChartAlternateProcess",
        "flowChartDelay",
        "blockArc",
        "round2SameRect",
        "leftBrace",
        "wedgeRectCallout",
        "wedgeEllipseCallout",
    ] {
        let body = shape("")
            .replace("prst=\"rect\"", &format!("prst=\"{name}\""))
            .replace(
                "<a:noFill/>",
                "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>",
            );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert!(p.diagnostics.is_empty(), "{name}: {:?}", p.diagnostics);
        assert!(
            elements(&p)
                .iter()
                .any(|e| matches!(e,Element::Shape(s) if s.commands.len()>2))
        );
        compile_import(&p);
    }
    let line = shape("")
        .replace("prst=\"rect\"", "prst=\"line\"")
        .replace("cy=\"1270000\"", "cy=\"0\"")
        .replace(
            "<a:noFill/>",
            "<a:ln><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:ln>",
        );
    let body = format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"10\" name=\"lines\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"127000\" y=\"127000\"/><a:ext cx=\"3810000\" cy=\"0\"/><a:chOff x=\"127000\" y=\"254000\"/><a:chExt cx=\"3810000\" cy=\"0\"/></a:xfrm></p:grpSpPr>{line}</p:grpSp>"
    );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let Element::Group(g) = &p.slides[0].elements[0] else {
        panic!()
    };
    assert!((g.elements[0].bounds().y - 10.).abs() < 0.001);
    compile_import(&p);
}

fn chart_fixture(chart: &str) -> Vec<u8> {
    let frame = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"6350000\" cy=\"3810000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>";
    fixture(
        frame,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart1.xml")]),
            ),
            (
                "ppt/charts/chart1.xml",
                format!(
                    "<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"{A}\"><c:chart><c:plotArea>{chart}</c:plotArea><c:legend><c:legendPos val=\"b\"/></c:legend></c:chart></c:chartSpace>"
                ),
            ),
        ],
    )
}
fn chart_series(values: &[f64]) -> String {
    let categories = values
        .iter()
        .enumerate()
        .map(|(i, _)| format!("<c:pt idx=\"{i}\"><c:v>Category {i}</c:v></c:pt>"))
        .collect::<String>();
    let points = values
        .iter()
        .enumerate()
        .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
        .collect::<String>();
    format!(
        "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>Revenue</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></c:spPr><c:cat><c:strLit>{categories}</c:strLit></c:cat><c:val><c:numLit>{points}</c:numLit></c:val><c:marker><c:symbol val=\"circle\"/></c:marker></c:ser>"
    )
}

#[test]
fn cached_charts_become_native_marks_labels_and_legends() {
    let axes = "<c:catAx><c:axId val=\"1\"/><c:axPos val=\"b\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:axPos val=\"l\"/><c:majorGridlines/></c:valAx>";
    for kind in [
        "barChart",
        "lineChart",
        "pieChart",
        "doughnutChart",
        "radarChart",
    ] {
        let series = chart_series(&[2., 4., 3.]);
        let chart =
            format!("<c:{kind}>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:{kind}>{axes}");
        let p = pptx::read(&chart_fixture(&chart)).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .all(|d| !d.code.starts_with("unsupported_")),
            "{kind}: {:?}",
            p.diagnostics
        );
        assert!(
            text(&p).contains(if matches!(kind, "pieChart" | "doughnutChart") {
                "Category 0"
            } else {
                "Revenue"
            })
        );
        assert!(
            elements(&p)
                .iter()
                .filter(|e| matches!(e, Element::Shape(_)))
                .count()
                >= 3
        );
        let (back, _) = compile_import(&p);
        assert_eq!(back.slides.len(), 1);
        assert!(
            !elements(&back)
                .iter()
                .any(|e| matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
        );
    }
    let series = chart_series(&[-2., 4.]);
    let p = pptx::read(&chart_fixture(&format!(
        "<c:barChart>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{axes}"
    )))
    .unwrap();
    let bars: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s)
                if s.fill
                    == Some(Brush::Solid {
                        color: [255, 0, 0, 255],
                    })
                    && s.bounds.height > 10. =>
            {
                Some(s)
            }
            _ => None,
        })
        .collect();
    assert_eq!(bars.len(), 2);
    assert!((bars[1].bounds.height / bars[0].bounds.height - 2.).abs() < 1e-6);
    assert!((bars[1].bounds.bottom() - bars[0].bounds.y).abs() < 1e-6);
}

#[test]
fn charts_without_cached_data_and_unknown_plot_types_stay_diagnosed() {
    for chart in [
        "<c:futureChart/>",
        "<c:barChart><c:ser><c:val><c:numRef><c:f>Sheet1!A1</c:f></c:numRef></c:val></c:ser></c:barChart>",
        "<c:lineChart><c:ser><c:val><c:numLit><c:pt idx=\"1000000000\"><c:v>5</c:v></c:pt></c:numLit></c:val></c:ser></c:lineChart>",
    ] {
        let p = pptx::read(&chart_fixture(chart)).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code.starts_with("unsupported_")),
            "{:?}",
            p.diagnostics
        );
    }
}

fn red_emf() -> Vec<u8> {
    let mut records = Vec::new();
    for (kind, words) in [
        (39u32, vec![1u32, 0, 255, 0]),
        (37, vec![1]),
        (43, vec![0, 0, 100, 100]),
        (14, vec![0, 0, 20]),
    ] {
        records.extend_from_slice(&kind.to_le_bytes());
        records.extend_from_slice(&(8u32 + words.len() as u32 * 4).to_le_bytes());
        for word in words {
            records.extend_from_slice(&word.to_le_bytes());
        }
    }
    let mut header = vec![
        1u32,
        88,
        0,
        0,
        100,
        100,
        0,
        0,
        2646,
        2646,
        0x464d4520,
        0x10000,
        88 + records.len() as u32,
        5,
        2,
        0,
        0,
        0,
        1024,
        768,
        270,
        203,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect::<Vec<_>>();
    header.extend(records);
    header
}

#[test]
fn emf_and_tiff_images_render_without_external_converters() {
    let mut tiff = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 128, 255, 255]))
        .write_to(&mut tiff, image::ImageFormat::Tiff)
        .unwrap();
    for (extension, bytes, expected) in [
        ("emf", red_emf(), [255, 0, 0, 255]),
        ("tiff", tiff.into_inner(), [0, 128, 255, 255]),
    ] {
        let body=shape("").replace("<a:noFill/>","<a:blipFill><a:blip r:embed=\"image\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>");
        let target = format!("../media/sample.{extension}");
        let path = format!("ppt/media/sample.{extension}");
        let p = pptx::read(&with_image(
            fixture(
                &body,
                vec![(
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("image", "image", &target)]),
                )],
            ),
            &path,
            &bytes,
        ))
        .unwrap();
        assert!(p.diagnostics.is_empty(), "{extension}: {:?}", p.diagnostics);
        assert_eq!(rendered_samples(&p, &[[160, 70]])[0], expected);
        compile_import(&p);
    }
}

#[test]
fn off_frame_radial_focus_is_diagnosed_without_a_clamped_replacement() {
    for path in ["circle", "rect"] {
        let gradient = format!(
            "<a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"FFFFFF\"/></a:gs><a:gs pos=\"100000\"><a:srgbClr val=\"000000\"/></a:gs></a:gsLst><a:path path=\"{path}\"><a:fillToRect l=\"20000\" t=\"-80000\" r=\"40000\" b=\"180000\"/></a:path></a:gradFill>"
        );
        let body = shape("").replace("<a:noFill/>", &gradient);
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_gradient")
        );
        assert!(!elements(&p).iter().any(|e| matches!(
            e,
            Element::Shape(VectorShape {
                fill: Some(Brush::Radial { .. }),
                ..
            })
        )));
    }
}

#[test]
fn empty_local_line_properties_keep_the_theme_line_color_width_and_dash() {
    let theme = format!(
        "<a:theme xmlns:a=\"{A}\"><a:themeElements><a:fmtScheme><a:lnStyleLst><a:ln w=\"38100\" cap=\"rnd\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"dash\"/></a:ln></a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>"
    );
    for (line, width) in [("<a:ln/>", 3.), ("<a:ln w=\"25400\"/>", 2.)] {
        let body=shape("").replace("</p:spPr>",&format!("{line}</p:spPr><p:style><a:lnRef idx=\"1\"><a:srgbClr val=\"FFCC00\"/></a:lnRef></p:style>"));
        let p = pptx::read(&fixture(
            &body,
            vec![
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")]),
                ),
                (
                    "ppt/slideLayouts/layout.xml",
                    format!(
                        "<p:sldLayout xmlns:p=\"{P}\"><p:cSld><p:spTree/></p:cSld></p:sldLayout>"
                    ),
                ),
                (
                    "ppt/slideLayouts/_rels/layout.xml.rels",
                    rels(&[("master", "slideMaster", "../slideMasters/master.xml")]),
                ),
                (
                    "ppt/slideMasters/master.xml",
                    format!(
                        "<p:sldMaster xmlns:p=\"{P}\"><p:cSld><p:spTree/></p:cSld></p:sldMaster>"
                    ),
                ),
                (
                    "ppt/slideMasters/_rels/master.xml.rels",
                    rels(&[("theme", "theme", "../theme/theme.xml")]),
                ),
                ("ppt/theme/theme.xml", theme.clone()),
            ],
        ))
        .unwrap();
        let Element::Shape(s) = &p.slides[0].elements[0] else {
            panic!()
        };
        let stroke = s.stroke.as_ref().unwrap();
        assert_eq!(
            stroke.paint,
            Brush::Solid {
                color: [255, 204, 0, 255]
            }
        );
        assert_eq!(stroke.width, width);
        assert_eq!(stroke.dash, vec![width * 4., width * 3.]);
        assert_eq!(stroke.cap, "rnd");
    }
}

#[test]
fn list_items_preserve_baseline_spacing_for_bullets_and_numbers() {
    for bullet in [
        "<a:buChar char=\"•\"/>",
        "<a:buAutoNum type=\"arabicPeriod\"/>",
    ] {
        let body = shape("HHHH").replace("<a:pPr>", &format!("<a:pPr marL=\"457200\" indent=\"-228600\"><a:lnSpc><a:spcPts val=\"3600\"/></a:lnSpc>{bullet}"));
        let start = body.find("<a:p>").unwrap();
        let end = body.find("</a:p>").unwrap() + 6;
        let body = format!(
            "{}{}{}",
            &body[..start],
            body[start..end].repeat(3),
            &body[end..]
        );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        let points: Vec<_> = (20..150)
            .flat_map(|y| (60..100).map(move |x| [x, y]))
            .collect();
        let pixels = rendered_samples(&p, &points);
        let rows: Vec<_> = pixels
            .chunks(40)
            .map(|row| row.iter().any(|p| p[0] < 100 && p[1] < 100 && p[2] < 100))
            .collect();
        let starts: Vec<_> = rows
            .iter()
            .enumerate()
            .filter(|(i, ink)| **ink && (*i == 0 || !rows[i - 1]))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(starts.len(), 3, "{bullet}: {starts:?}");
        for pair in starts.windows(2) {
            assert!(
                (pair[1] as f64 - pair[0] as f64 - 36.).abs() <= 1.,
                "{starts:?}"
            );
        }
    }
}

#[test]
fn fitting_wordart_preserves_fill_instead_of_magnifying_the_outline() {
    let body = shape("O").replace("bIns=\"0\"/>", "bIns=\"0\"><a:prstTxWarp prst=\"textPlain\"/></a:bodyPr>")
        .replace("<a:r><a:t>", "<a:r><a:rPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill><a:ln w=\"19050\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln></a:rPr><a:t>");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    let points: Vec<_> = (10..310)
        .flat_map(|x| (20..120).map(move |y| [x, y]))
        .collect();
    let pixels = rendered_samples(&p, &points);
    let red = pixels
        .iter()
        .filter(|p| p[0] > 180 && p[1] < 80 && p[2] < 80)
        .count();
    let black = pixels
        .iter()
        .filter(|p| p[0] < 80 && p[1] < 80 && p[2] < 80)
        .count();
    assert!(black > 0 && red > black, "fill={red}, outline={black}");
}

#[test]
fn normal_autofit_reduces_percentage_line_spacing_only() {
    for (spacing, expected) in [
        ("<a:lnSpc><a:spcPct val=\"150000\"/></a:lnSpc>", 28.08),
        ("<a:lnSpc><a:spcPts val=\"3000\"/></a:lnSpc>", 30.),
        ("", 17.28),
    ] {
        let body = shape("First line</a:t></a:r><a:br/><a:r><a:t>Second line")
            .replace(
                "bIns=\"0\"/>",
                "bIns=\"0\"><a:normAutofit fontScale=\"75000\" lnSpcReduction=\"20%\"/></a:bodyPr>",
            )
            .replace(
                "<a:pPr>",
                &format!("<a:pPr>{spacing}<a:spcBef><a:spcPts val=\"400\"/></a:spcBef>"),
            );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        let block = elements(&p)
            .into_iter()
            .find_map(|e| {
                if let Element::Text(t) = e {
                    Some(t)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(block.font_scale, Some(0.75));
        assert!((block.paragraphs[0].line_spacing - expected).abs() < 1e-6);
        assert_eq!(block.paragraphs[0].space_before, 4.);
        compile_import(&p);
    }
}

#[test]
fn local_autofit_and_horizontal_text_override_placeholder_defaults() {
    let placeholder = |s: String| s.replace("<p:nvPr/>", "<p:nvPr><p:ph idx=\"5\"/></p:nvPr>");
    let template = placeholder(shape("Template")).replace("bIns=\"0\"/>", "bIns=\"0\" vert=\"vert\"><a:normAutofit fontScale=\"50000\" lnSpcReduction=\"20000\"/></a:bodyPr>");
    let layout = format!(
        "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><p:cSld><p:spTree>{template}</p:spTree></p:cSld></p:sldLayout>"
    );
    for fit in ["<a:noAutofit/>", "<a:spAutoFit/>", "<a:normAutofit/>"] {
        let body = placeholder(shape("Local text")).replace(
            "bIns=\"0\"/>",
            &format!("bIns=\"0\" vert=\"horz\">{fit}</a:bodyPr>"),
        );
        let p = pptx::read(&fixture(
            &body,
            vec![
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")]),
                ),
                ("ppt/slideLayouts/layout.xml", layout.clone()),
            ],
        ))
        .unwrap();
        let block = elements(&p)
            .into_iter()
            .find_map(|e| {
                if let Element::Text(t) = e {
                    Some(t)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(block.font_scale.unwrap_or(1.), 1.);
        assert_eq!(block.vertical, None);
        assert!((block.paragraphs[0].line_spacing - 21.6).abs() < 1e-6);
        compile_import(&p);
    }
}

#[test]
fn combined_charts_share_primary_scales_but_keep_secondary_scales_independent() {
    for secondary in [false, true] {
        let axis = if secondary { "3" } else { "2" };
        let bars = chart_series(&[1., 2.]);
        let line = chart_series(&[100., 50.]).replace("FF0000", "0000FF");
        let chart = format!(
            "<c:barChart>{bars}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart><c:lineChart>{line}<c:axId val=\"1\"/><c:axId val=\"{axis}\"/></c:lineChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/></c:valAx><c:valAx><c:axId val=\"3\"/></c:valAx>"
        );
        let p = pptx::read(&chart_fixture(&chart)).unwrap();
        let bars: Vec<_> = elements(&p)
            .into_iter()
            .filter_map(|e| match e {
                Element::Shape(s)
                    if s.fill
                        == Some(Brush::Solid {
                            color: [255, 0, 0, 255],
                        })
                        && s.bounds.width > 10. =>
                {
                    Some(s)
                }
                _ => None,
            })
            .collect();
        let line = elements(&p)
            .into_iter()
            .find_map(|e| match e {
                Element::Shape(s)
                    if s.fill.is_none()
                        && s.stroke.as_ref().is_some_and(|s| {
                            s.paint
                                == Brush::Solid {
                                    color: [0, 0, 255, 255],
                                }
                        })
                        && s.bounds.width > 50. =>
                {
                    Some(s)
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(bars.len(), 2);
        let plot_height = bars[1].bounds.bottom() - line.bounds.y;
        let ratio = bars[1].bounds.height / plot_height;
        assert!(
            (ratio - if secondary { 1. } else { 0.02 }).abs() < 1e-6,
            "{ratio}"
        );
        compile_import(&p);
    }
}

#[test]
fn fixed_chart_range_controls_automatic_tick_steps() {
    let series = chart_series(&[1000., 2000.]);
    let chart = format!(
        "<c:barChart>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling></c:valAx>"
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    let labels: Vec<_> = elements(&p)
        .into_iter()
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
        .collect();
    for label in ["0", "2", "4", "6", "8", "10"] {
        assert!(labels.contains(&label), "{labels:?}");
    }
}

#[test]
fn zero_series_does_not_expand_a_shared_fractional_axis() {
    let small = chart_series(&[0.1, 0.05]);
    let zero = chart_series(&[0., 0.]).replace("FF0000", "0000FF");
    let chart = format!(
        "<c:barChart>{small}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart><c:lineChart>{zero}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/></c:valAx>"
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    let bars: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s)
                if s.fill
                    == Some(Brush::Solid {
                        color: [255, 0, 0, 255],
                    })
                    && s.bounds.width > 10. =>
            {
                Some(s)
            }
            _ => None,
        })
        .collect();
    assert!(bars[0].bounds.height > 200., "{:?}", bars[0].bounds);
}

#[test]
fn imported_gradients_interpolate_in_srgb() {
    for kind in [
        "<a:lin ang=\"0\" scaled=\"0\"/>",
        "<a:path path=\"circle\"><a:fillToRect l=\"50000\" t=\"50000\" r=\"50000\" b=\"50000\"/></a:path>",
    ] {
        let gradient = format!(
            "<a:gradFill><a:gsLst><a:gs pos=\"0\"><a:srgbClr val=\"FF0000\"/></a:gs><a:gs pos=\"100000\"><a:srgbClr val=\"0000FF\"/></a:gs></a:gsLst>{kind}</a:gradFill>"
        );
        let p = pptx::read(&fixture(
            &shape("").replace("<a:noFill/>", &gradient),
            vec![],
        ))
        .unwrap();
        let point = if kind.contains("a:lin") {
            [160, 70]
        } else {
            [235, 70]
        };
        let color = rendered_samples(&p, &[point])[0];
        assert!(
            (i32::from(color[0]) - 128).abs() <= 4
                && color[1] <= 2
                && (i32::from(color[2]) - 128).abs() <= 4,
            "{color:?}"
        );
    }
}

#[test]
fn inherited_effects_are_reported_and_empty_effect_lists_clear_them() {
    let theme = format!(
        "<a:theme xmlns:a=\"{A}\"><a:themeElements><a:fmtScheme><a:effectStyleLst><a:effectStyle><a:effectLst><a:outerShdw blurRad=\"50000\"><a:srgbClr val=\"000000\"/></a:outerShdw></a:effectLst></a:effectStyle></a:effectStyleLst></a:fmtScheme></a:themeElements></a:theme>"
    );
    for explicit_none in [false, true] {
        let mut body = shape("Editable text").replace(
            "</p:spPr>",
            "</p:spPr><p:style><a:effectRef idx=\"1\"/></p:style>",
        );
        if explicit_none {
            body = body.replace("<a:noFill/>", "<a:noFill/><a:effectLst/>");
        }
        let p = pptx::read(&fixture(
            &body,
            vec![
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")]),
                ),
                (
                    "ppt/slideLayouts/layout.xml",
                    format!(
                        "<p:sldLayout xmlns:p=\"{P}\"><p:cSld><p:spTree/></p:cSld></p:sldLayout>"
                    ),
                ),
                (
                    "ppt/slideLayouts/_rels/layout.xml.rels",
                    rels(&[("master", "slideMaster", "../slideMasters/master.xml")]),
                ),
                (
                    "ppt/slideMasters/master.xml",
                    format!(
                        "<p:sldMaster xmlns:p=\"{P}\"><p:cSld><p:spTree/></p:cSld></p:sldMaster>"
                    ),
                ),
                (
                    "ppt/slideMasters/_rels/master.xml.rels",
                    rels(&[("theme", "theme", "../theme/theme.xml")]),
                ),
                ("ppt/theme/theme.xml", theme.clone()),
            ],
        ))
        .unwrap();
        assert_eq!(
            p.diagnostics.iter().any(|d| d.code == "pptx_effects"),
            !explicit_none
        );
        assert_eq!(text(&p), "Editable text");
        compile_import(&p);
    }
}

#[test]
fn justified_imported_text_does_not_insert_automatic_hyphens() {
    let words = "characteristically internationalization demonstration";
    let body = shape(words)
        .replace("cx=\"3810000\"", "cx=\"1905000\"")
        .replace("<a:pPr>", "<a:pPr algn=\"just\">");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    let (back, _) = compile_import(&p);
    assert!(!text(&back).contains('-'), "{}", text(&back));
}

#[test]
fn capitalization_preserves_original_text_and_local_overrides() {
    let body = shape("Mixed Case")
        .replace("sz=\"1800\"", "sz=\"1800\" cap=\"all\"")
        .replace("</a:r>", "</a:r><a:r><a:rPr cap=\"none\"/><a:t> Keep Case</a:t></a:r><a:r><a:rPr cap=\"small\"/><a:t> Small Caps</a:t></a:r>");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.iter().all(|d| d.code == "pptx_font_feature"));
    assert!(!p.diagnostics.is_empty());
    let Element::Text(block) = &p.slides[0].elements[0] else {
        panic!()
    };
    let runs = &block.paragraphs[0].runs;
    assert_eq!(runs[0].text, "Mixed Case");
    assert_eq!(runs[0].style.capitalization.as_deref(), Some("all"));
    assert_eq!(runs[1].style.capitalization, None);
    assert_eq!(runs[2].style.capitalization.as_deref(), Some("small"));
    let reread = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    let Element::Text(block) = &reread.slides[0].elements[0] else {
        panic!()
    };
    assert_eq!(
        block.paragraphs[0].runs[2].style.capitalization.as_deref(),
        Some("small")
    );
    let (converted, _) = compile_import(&p);
    assert!(text(&converted).contains("MIXED CASE"));
    assert!(text(&converted).contains("Keep Case"));
}

#[test]
fn independent_text_rotation_keeps_the_shape_and_survives_pptx_serialization() {
    let body = shape("Rotate text")
        .replace("<a:bodyPr ", "<a:bodyPr rot=\"5400000\" ")
        .replace(
            "<a:noFill/>",
            "<a:solidFill><a:srgbClr val=\"FFFF00\"/></a:solidFill>",
        );
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let Element::Shape(shape) = &p.slides[0].elements[0] else {
        panic!()
    };
    assert_eq!(shape.bounds.width, 300.);
    let Element::Text(block) = &p.slides[0].elements[1] else {
        panic!()
    };
    assert_eq!(block.text_rotation, 90.);
    let reread = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    assert!(
        elements(&reread)
            .iter()
            .any(|e| matches!(e, Element::Text(b) if b.text_rotation == 90.))
    );
    let (_, source) = compile_import(&p);
    assert!(
        source
            .split_whitespace()
            .collect::<String>()
            .contains("rotate(90deg")
    );
}

#[test]
fn rotated_table_cells_remain_native_and_keep_merged_track_dimensions() {
    let mut p = compile("#table(columns: (120pt, 120pt), rows: (120pt,), [Text], [Other])");
    let table = p.slides[0]
        .elements
        .iter_mut()
        .find_map(|e| {
            if let Element::Table(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    table.cells[0].vertical = Some("vert".into());
    table.cells[1].vertical = Some("vert270".into());
    let imported = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    let table = elements(&imported)
        .into_iter()
        .find_map(|e| {
            if let Element::Table(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(table.cells[0].vertical.as_deref(), Some("vert"));
    assert_eq!(table.cells[1].vertical.as_deref(), Some("vert270"));
    rendered_samples(&imported, &[[0, 0]]);
}

fn scatter_series(xs: &[f64], ys: &[f64]) -> String {
    let values = |vs: &[f64]| {
        vs.iter()
            .enumerate()
            .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
            .collect::<String>()
    };
    format!(
        "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:spPr><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:ln></c:spPr><c:xVal><c:numLit>{}</c:numLit></c:xVal><c:yVal><c:numLit>{}</c:numLit></c:yVal></c:ser>",
        values(xs),
        values(ys)
    )
}

#[test]
fn scatter_charts_use_numeric_x_spacing_and_logarithmic_y_values() {
    let chart = format!(
        "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart><c:valAx><c:axId val=\"1\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling><c:axPos val=\"b\"/></c:valAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:logBase val=\"10\"/><c:min val=\"1\"/><c:max val=\"1000\"/></c:scaling><c:axPos val=\"l\"/></c:valAx>",
        scatter_series(&[0., 1., 10.], &[1., 10., 1000.])
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .all(|d| !d.code.starts_with("unsupported_")),
        "{:?}",
        p.diagnostics
    );
    let markers: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s)
                if (s.bounds.width - 5.).abs() < 1e-8
                    && s.commands
                        .iter()
                        .any(|c| matches!(c, PathCommand::Cubic(_))) =>
            {
                Some(s.bounds)
            }
            _ => None,
        })
        .collect();
    assert_eq!(markers.len(), 3);
    assert!(((markers[1].x - markers[0].x) / (markers[2].x - markers[0].x) - 0.1).abs() < 1e-8);
    assert!(((markers[0].y - markers[1].y) / (markers[0].y - markers[2].y) - 1. / 3.).abs() < 1e-8);
    assert!(text(&p).contains("1000"));
    compile_import(&p);
}

#[test]
fn scatter_lines_are_clipped_at_axis_limits_without_pinning_points_to_the_edge() {
    let chart = format!(
        "<c:scatterChart><c:scatterStyle val=\"line\"/>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart><c:valAx><c:axId val=\"1\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling></c:valAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling></c:valAx>",
        scatter_series(&[-10., 10.], &[0., 10.])
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    let line = elements(&p)
        .into_iter()
        .find_map(|e| match e {
            Element::Shape(s)
                if s.fill.is_none()
                    && s.stroke.as_ref().is_some_and(|s| {
                        s.paint
                            == (Brush::Solid {
                                color: [255, 0, 0, 255],
                            })
                    }) =>
            {
                Some(s)
            }
            _ => None,
        })
        .unwrap();
    // Frame (10,20,500,300), plot (45,32,450,243), y intersects at 5.
    assert!((line.bounds.x - 45.).abs() < 1e-8);
    assert!(
        (line.bounds.height - 121.5).abs() < 1e-8,
        "{:?}",
        line.bounds
    );
    compile_import(&p);
}

#[test]
fn area_charts_preserve_stacked_bands_and_gaps() {
    for grouping in ["standard", "stacked", "percentStacked"] {
        let chart = format!(
            "<c:areaChart><c:grouping val=\"{grouping}\"/>{}{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:areaChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/></c:valAx>",
            chart_series(&[1., 2., 3.]),
            chart_series(&[2., 3., 4.]).replace("FF0000", "0000FF")
        );
        let p = pptx::read(&chart_fixture(&chart)).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .all(|d| !d.code.starts_with("unsupported_")),
            "{:?}",
            p.diagnostics
        );
        let areas: Vec<_> = elements(&p)
            .into_iter()
            .filter_map(|e| match e {
                Element::Shape(s) if s.commands.len() == 7 && s.fill.is_some() => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(areas.len(), 2, "{grouping}");
        if grouping != "standard" {
            assert!(areas[1].bounds.y < areas[0].bounds.y);
        }
        compile_import(&p);
    }
}

#[test]
fn bitmap_color_changes_respect_alpha_matching_and_transparency() {
    for (effects, expected) in [
        (
            "<a:clrChange><a:clrFrom><a:srgbClr val=\"000000\"/></a:clrFrom><a:clrTo><a:srgbClr val=\"123456\"><a:alpha val=\"0\"/></a:srgbClr></a:clrTo></a:clrChange>",
            [[18, 52, 86, 0], [255, 255, 255, 128]],
        ),
        (
            "<a:clrChange><a:clrFrom><a:srgbClr val=\"FFFFFF\"/></a:clrFrom><a:clrTo><a:srgbClr val=\"123456\"/></a:clrTo></a:clrChange>",
            [[0, 0, 0, 255], [255, 255, 255, 128]],
        ),
        (
            "<a:clrChange useA=\"0\"><a:clrFrom><a:srgbClr val=\"FFFFFF\"/></a:clrFrom><a:clrTo><a:srgbClr val=\"123456\"/></a:clrTo></a:clrChange>",
            [[0, 0, 0, 255], [18, 52, 86, 128]],
        ),
        (
            "<a:clrRepl><a:srgbClr val=\"123456\"/></a:clrRepl>",
            [[18, 52, 86, 255], [18, 52, 86, 128]],
        ),
    ] {
        let body=shape("").replace("<a:noFill/>",&format!("<a:blipFill><a:blip r:embed=\"image\">{effects}</a:blip><a:stretch><a:fillRect/></a:stretch></a:blipFill>"));
        let bytes = with_image(
            fixture(
                &body,
                vec![(
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("image", "image", "../media/pixel.png")]),
                )],
            ),
            "ppt/media/pixel.png",
            &sample_png(),
        );
        let p = pptx::read(&bytes).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let Element::Picture { bytes, .. } = &p.slides[0].elements[0] else {
            panic!()
        };
        let pixels = image::load_from_memory(bytes).unwrap().to_rgba8();
        assert_eq!(pixels.get_pixel(0, 0).0, expected[0]);
        assert_eq!(pixels.get_pixel(1, 0).0, expected[1]);
    }
}

#[test]
fn error_bars_keep_fixed_percentage_and_cached_asymmetric_amounts() {
    for (amount, low, high) in [
        ("<c:errValType val=\"fixedVal\"/><c:val val=\"2\"/>", 3., 7.),
        (
            "<c:errValType val=\"percentage\"/><c:val val=\"20\"/>",
            4.,
            6.,
        ),
        (
            "<c:errValType val=\"cust\"/><c:plus><c:numLit><c:pt idx=\"0\"><c:v>3</c:v></c:pt></c:numLit></c:plus><c:minus><c:numLit><c:pt idx=\"0\"><c:v>1</c:v></c:pt></c:numLit></c:minus>",
            4.,
            8.,
        ),
    ] {
        let series=chart_series(&[5.]).replace("</c:ser>",&format!("<c:errBars><c:errBarType val=\"both\"/>{amount}<c:spPr><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:ln></c:spPr></c:errBars></c:ser>"));
        let chart = format!(
            "<c:lineChart>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"10\"/></c:scaling></c:valAx>"
        );
        let p = pptx::read(&chart_fixture(&chart)).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .all(|d| !d.code.starts_with("unsupported_")),
            "{:?}",
            p.diagnostics
        );
        let bars: Vec<_> = elements(&p)
            .into_iter()
            .filter_map(|e| match e {
                Element::Shape(s)
                    if s.stroke.as_ref().is_some_and(|s| {
                        s.paint
                            == Brush::Solid {
                                color: [0, 255, 0, 255],
                            }
                    }) =>
                {
                    Some(s)
                }
                _ => None,
            })
            .collect();
        assert_eq!(bars.len(), 3);
        assert!((bars[0].bounds.y - (275. - high / 10. * 243.)).abs() < 1e-8);
        assert!((bars[0].bounds.bottom() - (275. - low / 10. * 243.)).abs() < 1e-8);
        compile_import(&p);
    }
}

#[test]
fn uncached_custom_error_bars_are_not_silently_replaced() {
    let extra = "<c:errBars><c:errValType val=\"cust\"/><c:errBarType val=\"plus\"/><c:plus><c:numRef><c:f>Sheet1!A1:A3</c:f></c:numRef></c:plus></c:errBars>";
    let series = chart_series(&[1., 2., 3.]).replace("</c:ser>", &format!("{extra}</c:ser>"));
    let chart = format!(
        "<c:lineChart>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/></c:valAx>"
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.code == "unsupported_pptx_chart")
    );
}

#[test]
fn missing_area_points_split_filled_regions_instead_of_joining_across_the_gap() {
    let series =
        chart_series(&[1., 2., 3., 4., 5.]).replace("<c:pt idx=\"2\"><c:v>3</c:v></c:pt>", "");
    let chart = format!(
        "<c:areaChart>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:areaChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/></c:valAx>"
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    let areas: Vec<_> = elements(&p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s)
                if s.fill
                    == Some(Brush::Solid {
                        color: [255, 0, 0, 255],
                    })
                    && s.bounds.width > 10. =>
            {
                Some(s)
            }
            _ => None,
        })
        .collect();
    assert_eq!(areas.len(), 2);
    assert!(areas[0].bounds.right() < areas[1].bounds.x);
    compile_import(&p);
}

#[test]
fn logarithmic_axes_reject_nonpositive_data_and_invalid_bases() {
    for scaling in ["<c:logBase val=\"1\"/>", "<c:logBase val=\"10\"/>"] {
        let chart = format!(
            "<c:lineChart>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling>{scaling}</c:scaling></c:valAx>",
            chart_series(&[-1., 0., 5.])
        );
        let p = pptx::read(&chart_fixture(&chart)).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code.starts_with("unsupported_"))
        );
    }
}

#[test]
fn logarithmic_scatter_x_rejects_zero_data_even_with_positive_saved_limits() {
    let chart = format!(
        "<c:scatterChart>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart><c:valAx><c:axId val=\"1\"/><c:scaling><c:logBase val=\"10\"/><c:min val=\"1\"/><c:max val=\"100\"/></c:scaling></c:valAx><c:valAx><c:axId val=\"2\"/></c:valAx>",
        scatter_series(&[0., 10.], &[1., 2.])
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.code.starts_with("unsupported_") && d.message.contains("non-positive"))
    );
}

#[test]
fn logarithmic_auto_range_includes_positive_error_bar_endpoints() {
    let series=chart_series(&[10.]).replace("</c:ser>","<c:errBars><c:errBarType val=\"both\"/><c:errValType val=\"fixedVal\"/><c:val val=\"9\"/></c:errBars></c:ser>");
    let chart = format!(
        "<c:lineChart>{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart><c:catAx><c:axId val=\"1\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:logBase val=\"10\"/></c:scaling></c:valAx>"
    );
    let p = pptx::read(&chart_fixture(&chart)).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .all(|d| !d.code.starts_with("unsupported_")),
        "{:?}",
        p.diagnostics
    );
    let labels = elements(&p)
        .into_iter()
        .filter_map(|e| {
            if let Element::Text(b) = e {
                Some(
                    b.paragraphs
                        .iter()
                        .flat_map(|p| &p.runs)
                        .map(|r| r.text.as_str())
                        .collect::<String>(),
                )
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert!(labels.iter().any(|s| s == "1"));
    assert!(labels.iter().any(|s| s == "100"));
    compile_import(&p);
}

#[test]
fn closed_bezier_paths_do_not_gain_typst_smoothing_segments() {
    let body = r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Curve"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="1270000" y="1270000"/><a:ext cx="1270000" cy="1270000"/></a:xfrm><a:custGeom><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:cubicBezTo><a:pt x="0" y="0"/><a:pt x="0" y="100"/><a:pt x="100" y="100"/></a:cubicBezTo><a:close/></a:path></a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr></p:sp>"#;
    let p = pptx::read(&fixture(body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let colors = rendered_samples(&p, &[[210, 180], [140, 180], [170, 130]]);
    assert_eq!(
        colors,
        vec![[255, 255, 255, 255], [0, 0, 255, 255], [255, 255, 255, 255]]
    );
}

#[path = "pptx_import/chart_completion.rs"]
mod chart_completion;

#[path = "pptx_import/native_charts.rs"]
mod native_charts;
