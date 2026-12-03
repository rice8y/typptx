use super::*;

fn picture(effects: &str, as_fill: bool) -> String {
    let fill =
        format!("<a:blip r:embed=\"image\">{effects}</a:blip><a:stretch><a:fillRect/></a:stretch>");
    if as_fill {
        shape("").replace("<a:noFill/>", &format!("<a:blipFill>{fill}</a:blipFill>"))
    } else {
        format!(
            "<p:pic><p:nvPicPr><p:cNvPr id=\"2\" name=\"Picture\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill>{fill}</p:blipFill><p:spPr><a:xfrm><a:off x=\"127000\" y=\"254000\"/><a:ext cx=\"3810000\" cy=\"1270000\"/></a:xfrm><a:prstGeom prst=\"rect\"/></p:spPr></p:pic>"
        )
    }
}

fn deck(body: &str, extension: &str, image: &[u8]) -> Vec<u8> {
    with_image(
        fixture(
            body,
            vec![(
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("image", "image", &format!("../media/image.{extension}"))]),
            )],
        ),
        &format!("ppt/media/image.{extension}"),
        image,
    )
}

fn media(p: &Presentation) -> (&str, &[u8]) {
    elements(p)
        .into_iter()
        .find_map(|element| match element {
            Element::Picture {
                extension, bytes, ..
            } => Some((extension.as_str(), bytes.as_slice())),
            _ => None,
        })
        .expect("missing picture")
}

fn encode(bitmap: &image::RgbaImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    bitmap
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn luminance_matches_powerpoint_ramps_and_preserves_alpha() {
    let levels = [0, 32, 64, 96, 160, 192, 224, 255];
    let source = encode(&image::RgbaImage::from_fn(8, 3, |x, y| {
        let level = levels[x as usize];
        image::Rgba([level, level, level, [0, 128, 255][y as usize]])
    }));
    // Native PowerPoint PDF samples from a 0..255 gray ramp. Allow one level
    // for the PDF renderer's resampling/JPEG quantization; these expected
    // values are independent of the importer's transfer function.
    for (bright, contrast, expected) in [
        (50, 0, [128, 159, 191, 223, 255, 255, 255, 255]),
        (-50, 0, [0, 0, 0, 0, 33, 65, 97, 128]),
        (0, 25, [0, 0, 43, 86, 171, 214, 255, 255]),
        (0, -50, [64, 80, 96, 112, 144, 160, 176, 191]),
        (50, 25, [106, 149, 192, 234, 255, 255, 255, 255]),
        (-50, 25, [0, 0, 0, 0, 22, 65, 107, 149]),
        (50, -50, [159, 175, 191, 207, 239, 255, 255, 255]),
        (-50, -50, [0, 0, 0, 16, 48, 64, 80, 96]),
        (0, 100, [0, 0, 0, 0, 255, 255, 255, 255]),
        (0, -100, [128; 8]),
        (100, 0, [255; 8]),
        (-100, 0, [0; 8]),
    ] {
        for as_fill in [false, true] {
            let effects = format!(
                "<a:lum bright=\"{}\" contrast=\"{}\"/>",
                bright * 1000,
                contrast * 1000
            );
            let p = pptx::read(&deck(&picture(&effects, as_fill), "png", &source)).unwrap();
            assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
            let (extension, bytes) = media(&p);
            assert_eq!(extension, "png");
            let bitmap = image::load_from_memory(bytes).unwrap().to_rgba8();
            for (x, y, pixel) in bitmap.enumerate_pixels() {
                for &channel in &pixel.0[..3] {
                    assert!(
                        channel.abs_diff(expected[x as usize]) <= 1,
                        "bright={bright}, contrast={contrast}, level={}: {pixel:?}",
                        levels[x as usize]
                    );
                }
                assert_eq!(pixel[3], [0, 128, 255][y as usize]);
            }
        }
    }
}

#[test]
fn luminance_handles_contrast_endpoints_without_a_finite_gain_cap() {
    let source = encode(&image::RgbaImage::from_fn(4, 1, |x, _| {
        let level = [0, 127, 128, 255][x as usize];
        image::Rgba([level, level, level, 128])
    }));
    for (bright, contrast, expected) in [
        (0, 100000, [0, 0, 255, 255]),
        (0, 99999, [0, 0, 255, 255]),
        (100000, 100000, [255; 4]),
        (-100000, 100000, [0; 4]),
        (50000, -100000, [191; 4]),
        (-50000, -100000, [64; 4]),
    ] {
        let effects = format!("<a:lum bright=\"{bright}\" contrast=\"{contrast}\"/>");
        let p = pptx::read(&deck(&picture(&effects, false), "png", &source)).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let bitmap = image::load_from_memory(media(&p).1).unwrap().to_rgba8();
        for (x, _, pixel) in bitmap.enumerate_pixels() {
            assert_eq!(
                pixel.0,
                [
                    expected[x as usize],
                    expected[x as usize],
                    expected[x as usize],
                    128
                ]
            );
        }
    }
}

#[test]
fn neutral_luminance_keeps_raster_and_vector_media_byte_for_byte() {
    let png = sample_png();
    let mut jpeg = Cursor::new(Vec::new());
    image::RgbImage::new(3, 1)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"><rect width="30" height="10" fill="red"/></svg>"#;
    for (extension, bytes) in [
        ("png", png.as_slice()),
        ("jpg", jpeg.get_ref().as_slice()),
        ("svg", svg.as_slice()),
    ] {
        for effects in [
            "<a:lum/>",
            "<a:lum bright=\"0\"/>",
            "<a:lum contrast=\"0%\"/>",
            "<a:lum bright=\"0\" contrast=\"0\"/><a:alphaModFix amt=\"100000\"/>",
        ] {
            let p = pptx::read(&deck(&picture(effects, false), extension, bytes)).unwrap();
            assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
            let (imported_extension, imported_bytes) = media(&p);
            assert_eq!(imported_extension, extension);
            assert_eq!(imported_bytes, bytes);
        }
    }
}

#[test]
fn luminance_preserves_effect_order_and_opacity() {
    let replace = "<a:clrRepl><a:srgbClr val=\"204080\"/></a:clrRepl>";
    let lum = "<a:lum bright=\"50000\" contrast=\"-50000\"/>";
    for (effects, expected) in [
        (format!("{replace}{lum}"), [175, 191, 223]),
        (format!("{lum}{replace}"), [32, 64, 128]),
    ] {
        let effects = format!("{effects}<a:alphaModFix amt=\"50000\"/>");
        let p = pptx::read(&deck(&picture(&effects, false), "png", &sample_png())).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let bitmap = image::load_from_memory(media(&p).1).unwrap().to_rgba8();
        for (x, _, pixel) in bitmap.enumerate_pixels() {
            assert_eq!(&pixel.0[..3], &expected);
            assert_eq!(pixel[3], [128, 64, 128][x as usize]);
        }
    }
}

#[test]
fn luminance_accepts_fractional_percent_and_strict_namespace() {
    let import = |effects: &str, strict: bool| {
        let mut body = picture(effects, false);
        if strict {
            body = body.replace(
                "<a:lum",
                "<a:lum xmlns:a=\"http://purl.oclc.org/ooxml/drawingml/main\"",
            );
        }
        let p = pptx::read(&deck(&body, "png", &sample_png())).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        media(&p).1.to_vec()
    };
    let integer = import("<a:lum bright=\"12500\" contrast=\"-25000\"/>", false);
    assert_eq!(
        integer,
        import("<a:lum bright=\" 12.5% \" contrast=\" -25% \"/>", true)
    );
}

#[test]
fn invalid_luminance_values_are_diagnosed() {
    for name in ["bright", "contrast"] {
        for value in ["100001", "-100001", "101%", "NaN", "inf", "bad", ""] {
            let effect = format!("<a:lum {name}=\"{value}\"/>");
            let p = pptx::read(&deck(&picture(&effect, false), "png", &sample_png())).unwrap();
            assert!(
                p.diagnostics.iter().any(|d| {
                    d.code.starts_with("unsupported_")
                        && d.message
                            .contains(&format!("invalid picture luminance {name}"))
                }),
                "{effect}: {:?}",
                p.diagnostics
            );
        }
    }
}

#[test]
fn nonzero_vector_luminance_remains_diagnosed() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"><rect width="30" height="10" fill="red"/></svg>"#;
    let p = pptx::read(&deck(
        &picture("<a:lum bright=\"10000\"/>", false),
        "svg",
        svg,
    ))
    .unwrap();
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.code == "pptx_picture_effects")
    );
    assert_eq!(media(&p), ("svg", svg.as_slice()));
}

#[test]
fn luminance_roundtrip_keeps_corrected_pixels_without_applying_twice() {
    let p = pptx::read(&deck(
        &picture("<a:lum bright=\"50000\" contrast=\"-50000\"/>", false),
        "png",
        &sample_png(),
    ))
    .unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let (back, _) = compile_import(&p);
    let back = pptx::read(&pptx::write(&back).unwrap()).unwrap();
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    assert_eq!(
        image::load_from_memory(media(&p).1).unwrap().to_rgba8(),
        image::load_from_memory(media(&back).1).unwrap().to_rgba8()
    );
}
