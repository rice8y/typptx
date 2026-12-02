use std::{fs, path::Path};
use typptx::{capture::Capture, ir::*, lower, pptx, typst_source, world::CompilerWorld};
use typst::{foundations::Bytes, layout::FrameItem, text::Font};
use write_fonts::{
    FontBuilder,
    from_obj::ToOwnedTable,
    read::{FontRef, TableProvider},
    types::Tag,
};

// Replace GPOS/kerx with zero or more legacy kern subtables.
fn legacy_kern_font(subtables: u16) -> Font {
    let (base, _) = typst_kit::fonts::embedded()
        .find(|(f, _)| f.info().family == "DejaVu Sans Mono")
        .expect("embedded DejaVu Sans Mono");
    let face = rustybuzz::Face::from_slice(base.data().as_slice(), 0).unwrap();
    for ch in "العَرَبِيَّةAV".chars() {
        assert!(face.glyph_index(ch).is_some(), "fixture must cover {ch}");
    }
    let a = face.glyph_index('A').unwrap().0;
    let v = face.glyph_index('V').unwrap().0;
    let mut kern = Vec::new();
    kern.extend_from_slice(&0u16.to_be_bytes()); // OpenType kern version.
    kern.extend_from_slice(&subtables.to_be_bytes());
    for _ in 0..subtables {
        for value in [0u16, 20, 1, 1, 6, 0, 0, a, v] {
            kern.extend_from_slice(&value.to_be_bytes());
        }
        kern.extend_from_slice(&(-120i16).to_be_bytes());
    }

    let parsed = FontRef::new(base.data().as_slice()).unwrap();
    let mut names: write_fonts::tables::name::Name = parsed.name().unwrap().to_owned_table();
    for name in &mut names.name_record {
        if [1, 3, 4, 6, 16, 21].contains(&name.name_id.to_u16()) {
            name.string = if name.name_id.to_u16() == 6 {
                format!("TypptxKernTest{subtables}")
            } else {
                format!("Typptx Kern Test {subtables}")
            }
            .into();
        }
    }
    let mut builder = FontBuilder::new();
    for record in parsed.table_directory.table_records() {
        let tag = record.tag();
        if ![
            Tag::new(b"GPOS"),
            Tag::new(b"kerx"),
            Tag::new(b"kern"),
            Tag::new(b"name"),
        ]
        .contains(&tag)
        {
            builder.add_raw(tag, parsed.table_data(tag).unwrap().as_bytes());
        }
    }
    builder.add_table(&names).unwrap();
    if subtables != 0 {
        builder.add_raw(Tag::new(b"kern"), kern);
    }
    Font::new(Bytes::new(builder.build()), 0).unwrap()
}

fn shape(font: &Font, text: &str, rtl: bool, kerning: bool) -> Vec<(u16, u32, i32, i32, i32)> {
    let face = rustybuzz::Face::from_slice(font.data().as_slice(), 0).unwrap();
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.set_direction(if rtl {
        rustybuzz::Direction::RightToLeft
    } else {
        rustybuzz::Direction::LeftToRight
    });
    buffer.guess_segment_properties();
    let feature = rustybuzz::Feature::new(
        rustybuzz::ttf_parser::Tag::from_bytes(b"kern"),
        u32::from(kerning),
        ..,
    );
    let output = rustybuzz::shape(&face, &[feature], buffer);
    output
        .glyph_infos()
        .iter()
        .zip(output.glyph_positions())
        .map(|(g, p)| {
            (
                g.glyph_id as u16,
                g.cluster,
                p.x_advance,
                p.x_offset,
                p.y_offset,
            )
        })
        .collect()
}

#[test]
fn disabled_legacy_kerning_preserves_rtl_glyph_order_and_positions() {
    let reference = legacy_kern_font(0);
    for count in [1, 2, 3] {
        let font = legacy_kern_font(count);
        for (text, rtl) in [("العربية", true), ("العَرَبِيَّة", true), ("AV", false)]
        {
            assert_eq!(
                shape(&font, text, rtl, false),
                shape(&reference, text, rtl, false),
                "{text}, {count} kern subtables"
            );
            if rtl {
                // The Latin-only pairs must not affect Arabic shaping.
                assert_eq!(
                    shape(&font, text, rtl, true),
                    shape(&reference, text, rtl, true)
                );
            }
        }
        // Enabled kerning must still apply each subtable.
        let width = |enabled| {
            shape(&font, "AV", false, enabled)
                .iter()
                .map(|g| g.2)
                .sum::<i32>()
        };
        assert_eq!(width(false) - width(true), 120 * i32::from(count));
    }
}

fn compile(path: &Path, font_dir: &Path) -> typst_layout::PagedDocument {
    let world = CompilerWorld::new(path, None, &[font_dir.to_path_buf()], &[]).unwrap();
    let (doc, warnings) = world.compile().unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    doc
}

#[test]
fn arabic_without_kerning_stays_editable_through_pptx_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let font_dir = dir.path().join("fonts");
    fs::create_dir(&font_dir).unwrap();
    let font = legacy_kern_font(1);
    fs::write(font_dir.join("kern.ttf"), font.data().as_slice()).unwrap();
    let input = dir.path().join("source.typ");
    fs::write(
        &input,
        r#"#set page(width:400pt,height:200pt,margin:20pt)
#set text(font:"Typptx Kern Test 1",size:24pt,kerning:false,lang:"ar",dir:rtl)
العربية
"#,
    )
    .unwrap();
    let doc = compile(&input, &font_dir);
    for leaf in Capture::new(&doc).pages.iter().flatten() {
        if let FrameItem::Text(t) = &leaf.item {
            assert_eq!(t.font.info().family, font.info().family);
        }
    }
    let source = lower::convert(&doc).unwrap();
    assert!(source.diagnostics.is_empty(), "{:?}", source.diagnostics);
    let imported = pptx::read(&pptx::write(&source).unwrap()).unwrap();
    let bundle = typst_source::write_with_options(
        &imported,
        "assets",
        &typst_source::Options {
            slide_package: typst_source::SlidePackage::Plain,
            layout: typst_source::LayoutMode::Fixed,
        },
    )
    .unwrap();
    assert!(bundle.source.contains("kerning: false"));
    for asset in &bundle.assets {
        let path = dir.path().join(&asset.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &asset.bytes).unwrap();
    }
    fs::write(&input, bundle.source).unwrap();
    let back = lower::convert(&compile(&input, &font_dir)).unwrap();
    for p in [&source, &imported, &back] {
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let runs: Vec<_> = p
            .slides
            .iter()
            .flat_map(|s| &s.elements)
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
            .collect();
        assert_eq!(
            runs.iter().map(|r| r.text.as_str()).collect::<String>(),
            "العربية"
        );
        assert!(runs.iter().all(|r| !r.style.kerning));
    }
    pptx::write(&back).unwrap();
}
