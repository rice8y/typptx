use super::*;
use std::{collections::BTreeMap, io::Read};

fn replace_parts(bytes: &[u8], updates: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut parts = BTreeMap::new();
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        parts.insert(entry.name().to_owned(), bytes);
    }
    parts.extend(
        updates
            .iter()
            .map(|(name, bytes)| (name.to_string(), bytes.clone())),
    );
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    output.finish().unwrap().into_inner()
}

fn picture_shape(fill: &str, properties: &str) -> String {
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"2\" name=\"Picture\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill>{fill}</p:blipFill><p:spPr><a:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"3810000\" cy=\"1270000\"/></a:xfrm><a:prstGeom prst=\"rect\"/>{properties}</p:spPr></p:pic>"
    )
}

fn picture_deck(body: &str, name: &str, data: &[u8], types: &str) -> Vec<u8> {
    with_image(
        fixture(
            body,
            vec![
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[("image", "image", &format!("../media/{name}"))]),
                ),
                (
                    "[Content_Types].xml",
                    format!(
                        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">{types}</Types>"
                    ),
                ),
            ],
        ),
        &format!("ppt/media/{name}"),
        data,
    )
}

#[test]
fn image_content_types_resolve_arbitrary_names_and_overrides() {
    let png = sample_png();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"><rect width="30" height="10" fill="red"/></svg>"#;
    for (ext, mime, bytes) in [
        ("png", "image/png", png.as_slice()),
        ("svg", "image/svg+xml", svg.as_slice()),
    ] {
        for (name, use_default) in [
            (format!("image.{ext}"), true),
            ("image.BIN".into(), true),
            ("image.bin".into(), false),
            ("image".into(), false),
        ] {
            let types = if use_default {
                format!(
                    "<Default Extension=\"{}\" ContentType=\"{mime}\"/>",
                    name.rsplit('.').next().unwrap().to_lowercase()
                )
            } else {
                format!(
                    "<Default Extension=\"bin\" ContentType=\"application/octet-stream\"/><Override PartName=\"/PPT/MEDIA/{}\" ContentType=\"{mime}\"/>",
                    name.to_uppercase()
                )
            };
            let body = picture_shape("<a:blip r:embed=\"image\"/><a:stretch/>", "");
            let p = pptx::read(&picture_deck(&body, &name, bytes, &types)).unwrap();
            assert!(p.diagnostics.is_empty(), "{name}: {:?}", p.diagnostics);
            assert!(elements(&p).iter().any(|e| matches!(e, Element::Picture { extension, bytes: data, .. } if extension == ext && data == bytes)));
            let (back, _) = compile_import(&p);
            assert!(
                elements(&back)
                    .iter()
                    .any(|e| matches!(e, Element::Picture { .. }))
            );
        }
    }
}

#[test]
fn pictures_keep_backgrounds_and_outlines_in_paint_order() {
    for fill in [false, true] {
        for outline in [false, true] {
            let properties = format!(
                "{}{}",
                if fill {
                    "<a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill>"
                } else {
                    ""
                },
                if outline {
                    "<a:ln w=\"152400\"><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:ln>"
                } else {
                    ""
                }
            );
            let body = picture_shape("<a:blip r:embed=\"image\"/><a:stretch/>", &properties);
            let p = pptx::read(&picture_deck(&body, "image.png", &sample_png(), "")).unwrap();
            assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
            assert_eq!(
                p.slides[0].elements.len(),
                1 + usize::from(fill) + usize::from(outline)
            );
            let image_index = usize::from(fill);
            assert!(matches!(
                p.slides[0].elements[image_index],
                Element::Picture { .. }
            ));
            if fill {
                assert!(
                    matches!(&p.slides[0].elements[0], Element::Shape(s) if s.fill == Some(Brush::Solid { color: [0,255,0,255] }) && s.stroke.is_none())
                );
            }
            if outline {
                assert!(
                    matches!(p.slides[0].elements.last(), Some(Element::Shape(s)) if s.fill.is_none() && s.stroke.as_ref().is_some_and(|s| s.width == 12.))
                );
            }
            let (back, _) = compile_import(&p);
            let reread = pptx::read(&pptx::write(&back).unwrap()).unwrap();
            assert_eq!(
                elements(&reread)
                    .iter()
                    .filter(|e| matches!(e, Element::Picture { .. }))
                    .count(),
                1
            );
            assert_eq!(elements(&reread).iter().filter(|e| matches!(e, Element::Shape(s) if s.fill == Some(Brush::Solid { color: [0,255,0,255] }))).count(), usize::from(fill));
        }
    }
}

#[test]
fn omitted_image_placement_is_diagnosed_like_explicit_tiling() {
    for is_picture in [false, true] {
        for mode in ["", "<a:tile/>", "<a:stretch/>"] {
            let fill = format!("<a:blip r:embed=\"image\"/>{mode}");
            let body = if is_picture {
                picture_shape(&fill, "")
            } else {
                shape("").replace("<a:noFill/>", &format!("<a:blipFill>{fill}</a:blipFill>"))
            };
            let p = pptx::read(&picture_deck(&body, "image.png", &sample_png(), "")).unwrap();
            assert_eq!(
                p.diagnostics
                    .iter()
                    .any(|d| d.code == "unsupported_pptx_object" && d.message.contains("tiled")),
                mode != "<a:stretch/>",
                "{is_picture} {mode}: {:?}",
                p.diagnostics
            );
        }
    }
}

fn themed_deck(body: &str, theme: &str) -> Vec<u8> {
    fixture(
        body,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml")]),
            ),
            (
                "ppt/slideLayouts/layout.xml",
                format!(
                    "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree/></p:cSld></p:sldLayout>"
                ),
            ),
            (
                "ppt/slideLayouts/_rels/layout.xml.rels",
                rels(&[("master", "slideMaster", "../slideMasters/master.xml")]),
            ),
            (
                "ppt/slideMasters/master.xml",
                format!(
                    "<p:sldMaster xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree/></p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" accent1=\"accent1\"/></p:sldMaster>"
                ),
            ),
            (
                "ppt/slideMasters/_rels/master.xml.rels",
                rels(&[("theme", "theme", "../theme/base.xml")]),
            ),
            (
                "ppt/theme/base.xml",
                format!(
                    "<a:theme xmlns:a=\"{A}\" xmlns:r=\"{R}\"><a:themeElements>{theme}</a:themeElements></a:theme>"
                ),
            ),
        ],
    )
}

#[test]
fn theme_overrides_replace_only_the_declared_schemes() {
    let body = shape("Theme font")
        .replace("Libertinus Serif", "+mn-lt")
        .replace(
            "<a:noFill/>",
            "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>",
        );
    let base = "<a:clrScheme><a:accent1><a:srgbClr val=\"0000FF\"/></a:accent1></a:clrScheme><a:fontScheme><a:minorFont><a:latin typeface=\"Arial\"/></a:minorFont></a:fontScheme>";
    for layout in [false, true] {
        for font_override in [false, true] {
            let override_xml = format!(
                "<a:themeOverride xmlns:a=\"{A}\">{}</a:themeOverride>",
                if font_override {
                    "<a:fontScheme><a:minorFont><a:latin typeface=\"Courier New\"/></a:minorFont></a:fontScheme>"
                } else {
                    "<a:clrScheme><a:accent1><a:srgbClr val=\"FF0000\"/></a:accent1></a:clrScheme>"
                }
            );
            let (rels_path, relationships) = if layout {
                (
                    "ppt/slideLayouts/_rels/layout.xml.rels",
                    rels(&[
                        ("master", "slideMaster", "../slideMasters/master.xml"),
                        ("override", "themeOverride", "../theme/override.xml"),
                    ]),
                )
            } else {
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    rels(&[
                        ("layout", "slideLayout", "../slideLayouts/layout.xml"),
                        ("override", "themeOverride", "../theme/override.xml"),
                    ]),
                )
            };
            let bytes = replace_parts(
                &themed_deck(&body, base),
                &[
                    (rels_path, relationships.into_bytes()),
                    ("ppt/theme/override.xml", override_xml.into_bytes()),
                ],
            );
            let p = pptx::read(&bytes).unwrap();
            assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
            let expected_color = if font_override {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 255]
            };
            assert!(elements(&p).iter().any(|e| matches!(e, Element::Shape(s) if s.fill == Some(Brush::Solid { color: expected_color }))));
            let expected_font = if font_override {
                "Courier New"
            } else {
                "Arial"
            };
            assert!(elements(&p).iter().any(|e| matches!(e, Element::Text(t) if t.paragraphs[0].runs[0].style.font == expected_font)));
        }
    }
}

#[test]
fn master_color_mapping_can_clear_a_layout_override() {
    let body = shape("Color map").replace(
        "<a:noFill/>",
        "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>",
    );
    let theme = "<a:clrScheme><a:accent1><a:srgbClr val=\"FF0000\"/></a:accent1><a:accent2><a:srgbClr val=\"0000FF\"/></a:accent2></a:clrScheme>";
    for reset in [false, true] {
        let layout = format!(
            "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree/></p:cSld><p:clrMapOvr><a:overrideClrMapping accent1=\"accent2\"/></p:clrMapOvr></p:sldLayout>"
        );
        let slide = slide(&body).replace(
            "</p:sld>",
            if reset {
                "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
            } else {
                "</p:sld>"
            },
        );
        let bytes = replace_parts(
            &themed_deck(&body, theme),
            &[
                ("ppt/slideLayouts/layout.xml", layout.into_bytes()),
                ("ppt/slides/slide1.xml", slide.into_bytes()),
            ],
        );
        let p = pptx::read(&bytes).unwrap();
        let expected = if reset {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        };
        assert!(elements(&p).iter().any(
            |e| matches!(e, Element::Shape(s) if s.fill == Some(Brush::Solid { color: expected }))
        ));
    }
}

#[test]
fn theme_picture_relationships_use_the_format_scheme_part() {
    for owner in ["base", "override"] {
        for pattern in [false, true] {
            let fill = if pattern {
                "<a:pattFill prst=\"pct50\"><a:fgClr><a:srgbClr val=\"FF0000\"/></a:fgClr><a:bgClr><a:srgbClr val=\"0000FF\"/></a:bgClr></a:pattFill>"
            } else {
                "<a:blipFill><a:blip r:embed=\"image\"/><a:stretch/></a:blipFill>"
            };
            let format =
                format!("<a:fmtScheme><a:fillStyleLst>{fill}</a:fillStyleLst></a:fmtScheme>");
            let body = shape("Theme picture").replace("<a:noFill/>", "").replace(
                "<p:txBody>",
                "<p:style><a:fillRef idx=\"1\"/></p:style><p:txBody>",
            );
            let mut bytes = themed_deck(&body, if owner == "base" { &format } else { "" });
            if owner == "override" {
                bytes = replace_parts(&bytes, &[
                    ("ppt/slides/_rels/slide1.xml.rels", rels(&[("layout", "slideLayout", "../slideLayouts/layout.xml"), ("override", "themeOverride", "../theme/override.xml")]).into_bytes()),
                    ("ppt/theme/override.xml", format!("<a:themeOverride xmlns:a=\"{A}\" xmlns:r=\"{R}\">{format}</a:themeOverride>").into_bytes()),
                ]);
            }
            let png = sample_png();
            bytes = replace_parts(
                &bytes,
                &[
                    (
                        &format!("ppt/theme/_rels/{owner}.xml.rels"),
                        rels(&[("image", "image", "../media/theme.png")]).into_bytes(),
                    ),
                    ("ppt/media/theme.png", png.clone()),
                ],
            );
            let p = pptx::read(&bytes).unwrap();
            if pattern {
                assert!(
                    p.diagnostics.iter().any(
                        |d| d.code.starts_with("unsupported_") && d.message.contains("pattern")
                    ),
                    "{:?}",
                    p.diagnostics
                );
            } else {
                assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
                assert!(
                    elements(&p)
                        .iter()
                        .any(|e| matches!(e, Element::Picture { bytes, .. } if *bytes == png))
                );
                assert_eq!(text(&p), "Theme picture");
                let (back, _) = compile_import(&p);
                assert!(
                    elements(&back)
                        .iter()
                        .any(|e| matches!(e, Element::Picture { .. }))
                );
            }
        }
    }
}

#[test]
fn empty_solid_fills_inherit_only_from_solid_fills() {
    let base = "<a:fmtScheme><a:fillStyleLst><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></a:fillStyleLst></a:fmtScheme>";
    for (local, expected) in [
        ("<a:solidFill/>", Some([255, 0, 0, 255])),
        ("<a:noFill/>", None),
        (
            "<a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill>",
            Some([0, 0, 255, 255]),
        ),
    ] {
        let body = shape("Fill").replace("<a:noFill/>", local).replace(
            "<p:txBody>",
            "<p:style><a:fillRef idx=\"1\"/></p:style><p:txBody>",
        );
        let p = pptx::read(&themed_deck(&body, base)).unwrap();
        let colors: Vec<_> = elements(&p)
            .into_iter()
            .filter_map(|e| match e {
                Element::Shape(s) => s.fill.clone(),
                _ => None,
            })
            .collect();
        assert_eq!(
            colors,
            expected
                .into_iter()
                .map(|color| Brush::Solid { color })
                .collect::<Vec<_>>()
        );
        let (back, _) = compile_import(&p);
        assert_eq!(
            elements(&back)
                .iter()
                .filter(|e| matches!(e, Element::Shape(s) if s.fill.is_some()))
                .count(),
            usize::from(expected.is_some())
        );
    }
    // A local solidFill must not revive an older color through a noFill layer.
    let placeholder = shape("Fill").replace("<p:nvPr/>", "<p:nvPr><p:ph idx=\"1\"/></p:nvPr>");
    for (parent, expected) in [
        (
            "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>",
            true,
        ),
        ("<a:noFill/>", false),
    ] {
        let local = placeholder.replace("<a:noFill/>", "<a:solidFill/>");
        let layout = format!(
            "<p:sldLayout xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:cSld><p:spTree>{}</p:spTree></p:cSld></p:sldLayout>",
            placeholder.replace("<a:noFill/>", parent)
        );
        let p = pptx::read(&replace_parts(
            &themed_deck(&local, ""),
            &[("ppt/slideLayouts/layout.xml", layout.into_bytes())],
        ))
        .unwrap();
        assert_eq!(elements(&p).iter().filter(|e| matches!(e, Element::Shape(s) if s.fill == Some(Brush::Solid { color: [255,0,0,255] }))).count(), usize::from(expected));
    }
}

#[test]
fn nonrotating_picture_fills_keep_their_orientation_and_rotated_mask() {
    let colors = [
        [255, 0, 0, 255],
        [0, 0, 255, 255],
        [0, 160, 0, 255],
        [255, 200, 0, 255],
    ];
    let bitmap = image::RgbaImage::from_fn(160, 80, |x, y| {
        image::Rgba(colors[usize::from(x >= 80) + 2 * usize::from(y >= 40)])
    });
    let mut png = Cursor::new(Vec::new());
    bitmap.write_to(&mut png, image::ImageFormat::Png).unwrap();
    for rotate in [false, true] {
        for angle in [0, 30, 90] {
            let body = picture_shape("<a:blip r:embed=\"image\"/><a:stretch/>", "")
                .replace(
                    "<p:blipFill>",
                    &format!("<p:blipFill rotWithShape=\"{}\">", u8::from(rotate)),
                )
                .replace("<a:xfrm>", &format!("<a:xfrm rot=\"{}\">", angle * 60000))
                .replace(
                    "<a:off x=\"127000\" y=\"254000\"/>",
                    "<a:off x=\"1270000\" y=\"2540000\"/>",
                )
                .replace(
                    "<a:ext cx=\"3810000\" cy=\"1270000\"/>",
                    "<a:ext cx=\"2032000\" cy=\"1016000\"/>",
                );
            let p = pptx::read(&picture_deck(&body, "image.png", png.get_ref(), "")).unwrap();
            assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
            assert!(
                elements(&p)
                    .iter()
                    .any(|e| matches!(e, Element::Picture { bytes, .. } if bytes == png.get_ref()))
            );
            // Top left, bottom right, then a point that crosses the image's
            // horizontal color boundary only when its fill rotates by 30°.
            let expected = if rotate {
                match angle {
                    30 => vec![colors[0], colors[3], colors[1]],
                    90 => vec![colors[2], colors[1], colors[1]],
                    _ => vec![colors[0], colors[3], colors[3]],
                }
            } else {
                vec![colors[0], colors[3], colors[3]]
            };
            let samples = [[160, 210], [200, 270], [210, 250]];
            assert_eq!(rendered_samples(&p, &samples), expected, "{rotate} {angle}");
            let (back, _) = compile_import(&p);
            let reread = pptx::read(&pptx::write(&back).unwrap()).unwrap();
            assert_eq!(
                rendered_samples(&reread, &samples),
                expected,
                "roundtrip {rotate} {angle}"
            );
        }
    }
}

#[test]
fn picture_opacity_above_one_does_not_amplify_source_alpha() {
    let png = sample_png();
    for (amount, alpha) in [
        (0, 0),
        (50000, 64),
        (100000, 128),
        (150000, 128),
        (200000, 128),
    ] {
        let body = picture_shape(
            &format!(
                "<a:blip r:embed=\"image\"><a:alphaModFix amt=\"{amount}\"/></a:blip><a:stretch/>"
            ),
            "",
        );
        let p = pptx::read(&picture_deck(&body, "image.png", &png, "")).unwrap();
        let Element::Picture { bytes, .. } = &p.slides[0].elements[0] else {
            panic!()
        };
        assert_eq!(
            image::load_from_memory(bytes)
                .unwrap()
                .into_rgba8()
                .get_pixel(1, 0)[3],
            alpha
        );
        if amount >= 100000 {
            assert_eq!(bytes, &png);
        }
    }
}

#[test]
fn chart_theme_overrides_do_not_change_sibling_shapes() {
    let chart = "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:spPr><a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill></c:spPr><c:val><c:numLit><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>10</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart>";
    let bytes = chart_fixture(chart);
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut slide_xml = String::new();
    archive
        .by_name("ppt/slides/slide1.xml")
        .unwrap()
        .read_to_string(&mut slide_xml)
        .unwrap();
    let sibling = shape("Sibling").replace(
        "<a:noFill/>",
        "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>",
    );
    for color in ["FF0000", "00FF00"] {
        let bytes = replace_parts(&bytes, &[
            ("ppt/slides/slide1.xml", slide_xml.replace("</p:spTree>", &(sibling.clone()+"</p:spTree>")).into_bytes()),
            ("ppt/charts/_rels/chart1.xml.rels", rels(&[("override", "themeOverride", "../theme/chart.xml")]).into_bytes()),
            ("ppt/theme/chart.xml", format!("<a:themeOverride xmlns:a=\"{A}\"><a:clrScheme><a:accent1><a:srgbClr val=\"{color}\"/></a:accent1></a:clrScheme></a:themeOverride>").into_bytes()),
        ]);
        let p = pptx::read(&bytes).unwrap();
        let expected = if color == "FF0000" {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        };
        assert!(elements(&p).iter().any(
            |e| matches!(e, Element::Shape(s) if s.fill == Some(Brush::Solid { color: expected }))
        ));
        assert!(elements(&p).iter().any(|e| matches!(e, Element::Shape(s) if s.fill == Some(Brush::Solid { color: [79,129,189,255] }))));
    }
}
