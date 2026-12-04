use super::*;

fn prose(id: usize, role: &str, bounds: [f64; 4], content: &str) -> String {
    let [x, y, w, h] = bounds.map(|n| (n * 12700.).round() as i64);
    let placeholder = if role.is_empty() {
        String::new()
    } else {
        format!("<p:ph type=\"{role}\"/>")
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Prose {id}"/><p:cNvSpPr/><p:nvPr>{placeholder}</p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"/><a:noFill/></p:spPr><p:txBody><a:bodyPr><a:normAutofit fontScale="50000" lnSpcReduction="20000"/></a:bodyPr><a:lstStyle/>{content}</p:txBody></p:sp>"#
    )
}

fn para(text: &str) -> String {
    format!(
        r#"<a:p><a:pPr><a:lnSpc><a:spcPts val="1000"/></a:lnSpc><a:defRPr sz="2000" spc="400"><a:latin typeface="Libertinus Serif"/></a:defRPr></a:pPr><a:r><a:t>{text}</a:t></a:r></a:p>"#
    )
}

fn import(body: &str) -> Presentation {
    let p = pptx::read(&fixture(body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    p
}

fn bundle(p: &Presentation, format: typst_source::SlidePackage) -> typst_source::SourceBundle {
    typst_source::write_with_options(
        p,
        "assets",
        &typst_source::Options {
            slide_package: format,
            ..Default::default()
        },
    )
    .unwrap()
}

fn compile_bundle(bundle: &typst_source::SourceBundle) -> anyhow::Result<Presentation> {
    let dir = tempfile::tempdir()?;
    for a in &bundle.assets {
        let path = dir.path().join(&a.path);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, &a.bytes)?;
    }
    let path = dir.path().join("deck.typ");
    fs::write(&path, &bundle.source)?;
    let world = CompilerWorld::new(&path, None, &[], &[])?;
    let document = world.compile()?.0;
    lower::convert(&document)
}

fn containing<'a>(p: &'a Presentation, word: &str) -> &'a TextBlock {
    elements(p)
        .into_iter()
        .find_map(|e| match e {
            Element::Text(t)
                if t.paragraphs
                    .iter()
                    .flat_map(|p| &p.runs)
                    .any(|r| r.text.contains(word)) =>
            {
                Some(t)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {word}: {}", text(p)))
}

#[test]
fn editing_prose_reflows_following_content_in_both_formats() {
    let p = import(
        &[
            prose(1, "title", [40., 30., 640., 50.], &para("A title")),
            prose(2, "body", [40., 110., 640., 80.], &para("Intro text.")),
            prose(
                3,
                "body",
                [40., 240., 640., 80.],
                &para("Following paragraph"),
            ),
        ]
        .concat(),
    );
    assert_eq!(
        containing(&p, "A title").placeholder.as_deref(),
        Some("title")
    );
    for format in [
        typst_source::SlidePackage::Touying,
        typst_source::SlidePackage::Plain,
    ] {
        let mut b = bundle(&p, format);
        let before = compile_bundle(&b).unwrap_or_else(|e| panic!("{e:#}\n{}", b.source));
        assert!(before.diagnostics.is_empty(), "{:?}", before.diagnostics);
        let y = containing(&before, "Following").bounds.y;
        // Edit the actual generated source, not its IR or PowerPoint input.
        b.source = b.source.replace(
            "Intro text.",
            &"An added sentence that needs another line. ".repeat(12),
        );
        let after = compile_bundle(&b).unwrap();
        assert_eq!(after.slides.len(), 1);
        assert!(containing(&after, "Following").bounds.y > y + 60.);
        assert_eq!(text(&after).matches("Following").count(), 1);
        let size = containing(&after, "Following").paragraphs[0].runs[0]
            .style
            .size;
        assert!(
            (size - 20.).abs() < 0.01,
            "AutoFit must not halve the text size: {size}"
        );
        assert_eq!(
            containing(&after, "Following").paragraphs[0].runs[0]
                .style
                .letter_spacing,
            0.
        );
    }
}

#[test]
fn two_columns_keep_independent_flow_and_shared_typography() {
    let p = import(
        &[
            prose(1, "title", [40., 30., 640., 50.], &para("Columns")),
            prose(2, "body", [40., 110., 290., 70.], &para("Left intro")),
            prose(3, "body", [40., 220., 290., 70.], &para("Left following")),
            prose(
                4,
                "body",
                [380., 110., 300., 200.],
                &para("Right independent"),
            ),
        ]
        .concat(),
    );
    let mut b = bundle(&p, typst_source::SlidePackage::Touying);
    let before = compile_bundle(&b).unwrap();
    let left_y = containing(&before, "following").bounds.y;
    let right = containing(&before, "independent").bounds;
    b.source = b
        .source
        .replace("Left intro", &"More text in this column. ".repeat(8));
    let after = compile_bundle(&b).unwrap();
    assert!(containing(&after, "following").bounds.y > left_y + 40.);
    assert_eq!(containing(&after, "independent").bounds, right);
    let theme = b
        .assets
        .iter_mut()
        .find(|a| a.path == "theme/typography.typ")
        .unwrap();
    let source = String::from_utf8(theme.bytes.clone()).unwrap();
    theme.bytes = source
        .replace("#let pptx-body-size = 20pt", "#let pptx-body-size = 18pt")
        .into_bytes();
    let restyled = compile_bundle(&b).unwrap();
    for word in ["following", "independent"] {
        assert!((containing(&restyled, word).paragraphs[0].runs[0].style.size - 18.).abs() < 0.01);
    }
}

#[test]
fn overflow_is_reported_without_shrinking_or_silently_adding_slides() {
    let p = import(&prose(1, "body", [40., 30., 640., 400.], &para("Body")));
    let mut b = bundle(&p, typst_source::SlidePackage::Plain);
    b.source = b.source.replace(
        "\"Body\"",
        &format!("{:?}", "Too much editable text. ".repeat(500)),
    );
    let error = compile_bundle(&b).unwrap_err();
    assert!(
        format!("{error:#}").contains("Slide 1 exceeds its content area"),
        "{error:#}"
    );
}

#[test]
fn cli_compile_failure_keeps_editable_source_and_existing_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("deck.pptx");
    let body = para(&"Too much editable text. ".repeat(500));
    fs::write(
        &input,
        fixture(&prose(1, "body", [40., 30., 640., 400.], &body), vec![]),
    )
    .unwrap();
    let pdf = input.with_extension("pdf");
    fs::write(&pdf, b"existing PDF").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&input)
        .args(["--compile", "--typst-format", "plain"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("Slide 1 exceeds its content area"),
        "{stderr}"
    );
    assert!(
        fs::read_to_string(input.with_extension("typ"))
            .unwrap()
            .contains("Too much editable text.")
    );
    assert_eq!(fs::read(pdf).unwrap(), b"existing PDF");
}

#[test]
fn overlap_and_animated_content_keep_the_fixed_canvas() {
    let mut p = import(
        &[
            prose(1, "", [50., 100., 400., 120.], &para("First")),
            prose(2, "", [200., 150., 400., 120.], &para("Second")),
        ]
        .concat(),
    );
    let b = bundle(&p, typst_source::SlidePackage::Plain);
    assert!(b.source.contains("// Fixed layout:"));
    let back = compile_bundle(&b).unwrap();
    assert!(containing(&back, "First").bounds.x < containing(&back, "Second").bounds.x);
    p.slides[0].elements.truncate(1);
    p.slides[0].animation = Some(Animation {
        source_pages: vec![1, 2],
        steps: vec![
            AnimationStep { visible: vec![] },
            AnimationStep { visible: vec![0] },
        ],
    });
    let b = bundle(&p, typst_source::SlidePackage::Plain);
    let back = compile_bundle(&b).unwrap();
    assert_eq!(back.slides[0].animation.as_ref().unwrap().steps.len(), 2);
    assert_eq!(text(&back).matches("First").count(), 1);
}

#[test]
fn adding_a_list_item_keeps_nested_lists_native() {
    let item = |s: &str, level| {
        para(s).replace(
            "<a:pPr>",
            &format!("<a:pPr lvl=\"{level}\"><a:buChar char=\"•\"/>"),
        )
    };
    let body = [item("First", 0), item("Nested", 1), item("Last", 0)].concat();
    let p = import(&prose(1, "body", [40., 30., 640., 400.], &body));
    for format in [
        typst_source::SlidePackage::Touying,
        typst_source::SlidePackage::Plain,
    ] {
        let mut b = bundle(&p, format);
        b.source = b
            .source
            .replace(r##"[#"Last"]"##, r##"[#"Last"], [Added item]"##);
        let back = compile_bundle(&b).unwrap();
        let paragraphs = elements(&back)
            .into_iter()
            .filter_map(|e| {
                if let Element::Text(t) = e {
                    Some(&t.paragraphs)
                } else {
                    None
                }
            })
            .flatten()
            .collect::<Vec<_>>();
        for name in ["First", "Nested", "Last", "Added item"] {
            let p = paragraphs
                .iter()
                .find(|p| p.runs.iter().any(|r| r.text.contains(name)))
                .unwrap();
            assert!(p.bullet.is_some(), "{name} lost its list structure");
            assert_eq!(p.level, if name == "Nested" { 1 } else { 0 });
        }
    }
}

#[test]
fn table_rows_grow_with_edits_and_keep_merged_cells() {
    let original = compile(
        "#table(columns: (220pt, 220pt), rows: (35pt, 35pt), inset: 4pt, table.cell(colspan: 2)[Heading cell], [Alpha], [Beta])\n\nFollowing table",
    );
    let imported = pptx::read(&pptx::write(&original).unwrap()).unwrap();
    let mut b = bundle(&imported, typst_source::SlidePackage::Plain);
    let before = compile_bundle(&b).unwrap();
    let y = containing(&before, "Following").bounds.y;
    b.source = b
        .source
        .replace("Alpha", &"A longer editable cell. ".repeat(7));
    let back = compile_bundle(&b).unwrap();
    assert!(
        containing(&back, "Following").bounds.y > y + 30.,
        "before={y}, after={}\n{}",
        containing(&back, "Following").bounds.y,
        b.source
    );
    let table = elements(&back)
        .into_iter()
        .find_map(|e| {
            if let Element::Table(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    assert!(table.cells.iter().any(|c| c.column_span == 2));
    assert!(table.row_heights[1] > 60.);
    assert_eq!(text(&back).matches("Beta").count(), 1);
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
}

#[test]
fn diagrams_move_as_a_unit_and_footer_placeholders_stay_fixed() {
    let diagram = prose(2, "", [80., 180., 500., 120.], &para("Diagram label")).replace(
        "<a:noFill/>",
        "<a:solidFill><a:srgbClr val=\"CCEEFF\"/></a:solidFill>",
    );
    let p = import(
        &[
            prose(1, "title", [40., 30., 640., 60.], &para("Diagram title")),
            diagram,
            prose(3, "ftr", [40., 505., 640., 20.], &para("Footer")),
        ]
        .concat(),
    );
    let mut b = bundle(&p, typst_source::SlidePackage::Touying);
    let before = compile_bundle(&b).unwrap();
    b.source = b
        .source
        .replace("Diagram title", &"A longer title that reflows. ".repeat(5));
    let after = compile_bundle(&b).unwrap();
    let label_before = containing(&before, "label").bounds;
    let label_after = containing(&after, "label").bounds;
    assert!(label_after.y > label_before.y + 20.);
    let rect = |p: &Presentation| {
        elements(p)
            .into_iter()
            .find_map(|e| match e {
                Element::Shape(s)
                    if s.fill
                        == Some(Brush::Solid {
                            color: [204, 238, 255, 255],
                        }) =>
                {
                    Some(s.bounds)
                }
                _ => None,
            })
            .unwrap()
    };
    assert!(((label_before.y - rect(&before).y) - (label_after.y - rect(&after).y)).abs() < 0.01);
    assert_eq!(
        containing(&before, "Footer").bounds,
        containing(&after, "Footer").bounds
    );
}

#[test]
fn images_and_descriptions_form_columns_without_reencoding_assets() {
    let mut p = import(&prose(
        1,
        "body",
        [380., 50., 300., 300.],
        &para("Image description"),
    ));
    let mut png = Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(100, 60, image::Rgba([12, 145, 211, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let bytes = png.into_inner();
    p.slides[0].elements.push(Element::Picture {
        bounds: Rect {
            x: 40.,
            y: 50.,
            width: 290.,
            height: 174.,
        },
        clip: None,
        extension: "png".into(),
        bytes: bytes.clone(),
        svg: None,
        alt: Some("Original picture".into()),
    });
    let mut b = bundle(&p, typst_source::SlidePackage::Plain);
    assert!(b.assets.iter().any(|a| a.bytes == bytes));
    b.source = b
        .source
        .replace("Image description", &"Editable description. ".repeat(15));
    let back = compile_bundle(&b).unwrap();
    let image = elements(&back)
        .into_iter()
        .find_map(|e| match e {
            Element::Picture { bounds, .. } => Some(bounds),
            _ => None,
        })
        .unwrap();
    assert!(image.right() < containing(&back, "Editable").bounds.x);
    assert!((image.width / image.height - 100. / 60.).abs() < 0.01);
}

#[test]
fn math_links_emphasis_and_literal_text_survive_reflow() {
    let original = compile(
        "= Heading\n\n#link(\"https://example.com\")[Website] with *bold*, _italic_, and $frac(x^2, y)$.\n\n#text(\"#panic(\\\"injected\\\") [x] $x$\")",
    );
    let p = pptx::read(&pptx::write(&original).unwrap()).unwrap();
    let b = bundle(&p, typst_source::SlidePackage::Touying);
    let back = compile_bundle(&b).unwrap();
    assert!(text(&back).contains("#panic(\"injected\") [x] $x$"));
    let runs = elements(&back)
        .into_iter()
        .filter_map(|e| {
            if let Element::Text(t) = e {
                Some(&t.paragraphs)
            } else {
                None
            }
        })
        .flatten()
        .flat_map(|p| &p.runs)
        .collect::<Vec<_>>();
    assert!(runs.iter().any(|r| r.text.contains("bold") && r.style.bold));
    assert!(
        runs.iter()
            .any(|r| r.text.contains("italic") && r.style.italic)
    );
    assert!(
        runs.iter()
            .any(|r| r.hyperlink == Some(LinkTarget::Url("https://example.com".into())))
    );
    assert!(runs.iter().any(|r| r.math.is_some()));
}

#[test]
fn cli_defaults_to_reflow_and_allows_explicit_fixed_layout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deck.pptx");
    fs::write(
        &path,
        fixture(
            &prose(1, "body", [40., 30., 640., 400.], &para("Editable body")),
            vec![],
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(path.with_extension("typ"))
            .unwrap()
            .contains("#pptx-flow(")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(&path)
        .args(["--typst-layout", "fixed"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        !fs::read_to_string(path.with_extension("typ"))
            .unwrap()
            .contains("#pptx-flow(")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_typptx"))
        .arg(path.with_extension("typ"))
        .args(["--typst-layout", "fixed"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("only available for PPTX input"));
}

#[test]
fn a_separate_larger_top_line_is_reconstructed_as_a_title() {
    let p = import(
        &[
            prose(
                1,
                "",
                [40., 30., 640., 60.],
                &para("Inferred heading").replace("sz=\"2000\"", "sz=\"3600\""),
            ),
            prose(2, "", [40., 130., 640., 200.], &para("Ordinary paragraph")),
        ]
        .concat(),
    );
    let b = bundle(&p, typst_source::SlidePackage::Touying);
    assert!(b.source.contains("role: \"title\""));
    let back = compile_bundle(&b).unwrap();
    let heading = containing(&back, "Inferred").paragraphs[0].runs[0]
        .style
        .size;
    let body = containing(&back, "Ordinary").paragraphs[0].runs[0]
        .style
        .size;
    assert!(heading > body * 1.5);
    assert!(
        (heading - 36.).abs() < 0.01,
        "heading defaults must not rescale the shared title size: {heading}"
    );
}

#[test]
fn title_only_slides_use_the_nominal_size_without_additional_scaling() {
    let p = import(&prose(
        1,
        "title",
        [40., 30., 640., 400.],
        &para("Standalone title"),
    ));
    let b = bundle(&p, typst_source::SlidePackage::Plain);
    let back = compile_bundle(&b).unwrap();
    let size = containing(&back, "Standalone").paragraphs[0].runs[0]
        .style
        .size;
    assert!((size - 20.).abs() < 0.01, "{size}");
}

#[test]
fn animated_prose_contributes_to_shared_body_typography() {
    let mut p = import(&prose(
        1,
        "body",
        [40., 100., 640., 120.],
        &para("Long ordinary body text repeated throughout the animated slide."),
    ));
    p.slides[0].animation = Some(Animation {
        source_pages: vec![1, 2],
        steps: vec![
            AnimationStep { visible: vec![0] },
            AnimationStep { visible: vec![0] },
        ],
    });
    let mut emphasis = p.slides[0].clone();
    emphasis.animation = None;
    let Element::Text(t) = &mut emphasis.elements[0] else {
        panic!()
    };
    t.paragraphs[0].runs[0].text = "Emphasis".into();
    t.paragraphs[0].runs[0].style.size = 48.;
    p.slides.push(emphasis);
    let b = bundle(&p, typst_source::SlidePackage::Plain);
    let back = compile_bundle(&b).unwrap();
    assert!(
        (containing(&back, "Emphasis").paragraphs[0].runs[0]
            .style
            .size
            - 20.)
            .abs()
            < 0.01
    );
}

#[test]
fn fixed_prose_with_background_drawings_contributes_to_body_typography() {
    let p = compile(&format!(
        "#place(top + left)[#rect(width: 600pt, height: 450pt, fill: luma(240))]\n{}\n#pagebreak()\n#text(size: 48pt)[Emphasis]",
        "Ordinary body text stays useful for typography even with a background drawing. ".repeat(4),
    ));
    let imported = pptx::read(&pptx::write(&p).unwrap()).unwrap();
    let b = bundle(&imported, typst_source::SlidePackage::Plain);
    let back = compile_bundle(&b).unwrap();
    assert!(
        (containing(&back, "Emphasis").paragraphs[0].runs[0]
            .style
            .size
            - 18.)
            .abs()
            < 0.01
    );
}

#[test]
fn compact_table_keeps_relative_cell_styles_and_padding_during_reflow() {
    let source = r#"
#set text(size: 20pt)
This ordinary body paragraph determines the shared body typography.

#text(size: 16pt)[#table(columns: (200pt, 400pt), inset: 3pt,
  ..range(16).map(i => (text(font: "DejaVu Sans Mono", size: 12pt, "code"), [Long explanatory cell text])).flatten()
)]
"#;
    let p = pptx::read(&pptx::write(&compile(source)).unwrap()).unwrap();
    for format in [
        typst_source::SlidePackage::Touying,
        typst_source::SlidePackage::Plain,
    ] {
        let b = bundle(&p, format);
        let back = compile_bundle(&b).unwrap();
        assert_eq!(back.slides.len(), 1);
        let t = elements(&back)
            .into_iter()
            .find_map(|e| match e {
                Element::Table(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(t.row_heights.len(), 16);
        let code = &t.cells[0].paragraphs[0].runs[0];
        let prose = &t.cells[1].paragraphs[0].runs[0];
        assert_eq!(code.style.font, "DejaVu Sans Mono");
        assert!((code.style.size - 12.).abs() < 0.01);
        assert!((prose.style.size - 16.).abs() < 0.01);
        assert!(
            t.bounds.height < 400.,
            "padding inflated the table: {}",
            t.bounds.height
        );
    }
}

#[test]
fn picture_slots_keep_template_positions_and_inherited_masks() {
    let placeholder =
        |kind: &str, idx: u32| format!(r#"<p:nvPr><p:ph type="{kind}" idx="{idx}"/></p:nvPr>"#);
    let title = shape("Cover title").replace("<p:nvPr/>", &placeholder("title", 0));
    let portrait_slot = shape("Placeholder")
        .replace("<p:nvPr/>", &placeholder("pic", 1))
        .replace("prst=\"rect\"", "prst=\"ellipse\"")
        .replace("x=\"127000\"", "x=\"5080000\"");
    for (decoration, local_geometry, inherits_mask) in [
        (shape("Layout caption"), "", true),
        (String::new(), "", true),
        (String::new(), r#"<a:prstGeom prst="rect"/>"#, false),
    ] {
        let layout =
            slide(&format!("{decoration}{title}{portrait_slot}")).replace("p:sld", "p:sldLayout");
        let picture = format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="3" name="Portrait"/>{}</p:nvPicPr><p:blipFill><a:blip r:embed="photo"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{local_geometry}</p:spPr></p:pic>"#,
            placeholder("pic", 1)
        );
        let bytes = with_image(
            fixture(
                &format!("{title}{picture}"),
                vec![
                    (
                        "ppt/slides/_rels/slide1.xml.rels",
                        rels(&[
                            ("layout", "slideLayout", "../slideLayouts/layout.xml"),
                            ("photo", "image", "../media/photo.png"),
                        ]),
                    ),
                    ("ppt/slideLayouts/layout.xml", layout),
                ],
            ),
            "ppt/media/photo.png",
            &sample_png(),
        );
        let deck = pptx::read(&bytes).unwrap();
        assert!(deck.diagnostics.is_empty());
        assert!(
            elements(&deck)
                .into_iter()
                .any(|e| matches!(e, Element::Picture { clip, bounds, .. }
            if clip.is_some() == inherits_mask && bounds.x == 400.))
        );
        let bundle = bundle(&deck, typst_source::SlidePackage::Touying);
        assert!(!bundle.source.contains("#pptx-flow("));
        let compiled = compile_bundle(&bundle).unwrap();
        assert!(text(&compiled).contains("Cover title"));

        let formatter = typstyle_core::Typstyle::default();
        for source in std::iter::once(bundle.source.as_str()).chain(
            bundle
                .assets
                .iter()
                .filter(|asset| asset.path.ends_with(".typ"))
                .map(|asset| std::str::from_utf8(&asset.bytes).unwrap()),
        ) {
            assert_eq!(source, formatter.format_text(source).render().unwrap());
        }
    }
}

#[test]
fn gradient_text_compiles_in_both_layout_modes() {
    let mut deck = import(&prose(
        1,
        "title",
        [40., 30., 640., 60.],
        &para("Gradient title"),
    ));
    let Element::Text(title) = &mut deck.slides[0].elements[0] else {
        panic!("expected a title")
    };
    title.paragraphs[0].runs[0].style.fill = Some(Brush::Linear {
        angle: 45.,
        stops: vec![(0., [0, 255, 0, 255]), (1., [0, 0, 255, 255])],
    });
    for layout in [
        typst_source::LayoutMode::Fixed,
        typst_source::LayoutMode::Reflow,
    ] {
        let bundle = typst_source::write_with_options(
            &deck,
            "assets",
            &typst_source::Options {
                layout,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(bundle.source.contains("gradient.linear("));
        assert!(text(&compile_bundle(&bundle).unwrap()).contains("Gradient title"));
    }
}
