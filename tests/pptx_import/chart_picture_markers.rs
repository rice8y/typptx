use super::*;
use image::ImageEncoder;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const FILL: &str =
    "<a:blipFill><a:blip r:embed=\"picture\"/><a:stretch><a:fillRect/></a:stretch></a:blipFill>";
const MANUAL: &str = "<c:layout><c:manualLayout><c:x val=\"0.2\"/><c:y val=\"0.2\"/><c:w val=\"0.7\"/><c:h val=\"0.55\"/></c:manualLayout></c:layout>";

fn bitmap(width: u32, height: u32) -> Vec<u8> {
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|i| {
            if i % width < width / 2 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        })
        .collect();
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .unwrap();
    out
}

fn marker(fill: &str) -> String {
    format!(
        "<c:marker><c:symbol val=\"picture\"/><c:size val=\"24\"/><c:spPr>{fill}</c:spPr></c:marker>"
    )
}

fn chart(kind: &str, marks: &str, extra: &str, legend: bool) -> String {
    let series = format!(
        "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>Picture</c:v></c:tx><c:spPr><a:ln><a:solidFill><a:srgbClr val=\"008000\"/></a:solidFill></a:ln></c:spPr>{marks}{extra}<c:cat><c:numLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>1</c:v></c:pt><c:pt idx=\"1\"><c:v>2</c:v></c:pt><c:pt idx=\"2\"><c:v>3</c:v></c:pt></c:numLit></c:cat><c:val><c:numLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>3</c:v></c:pt><c:pt idx=\"1\"><c:v>5</c:v></c:pt><c:pt idx=\"2\"><c:v>7</c:v></c:pt></c:numLit></c:val><c:smooth val=\"0\"/></c:ser>"
    );
    let series = if kind == "scatterChart" {
        series
            .replace("c:cat>", "c:xVal>")
            .replace("c:val>", "c:yVal>")
    } else {
        series
    };
    let options = match kind {
        "scatterChart" => "<c:scatterStyle val=\"lineMarker\"/>",
        "radarChart" => "<c:radarStyle val=\"marker\"/>",
        "stockChart" => "",
        _ => "<c:grouping val=\"standard\"/>",
    };
    let cat = if kind == "scatterChart" {
        "valAx"
    } else {
        "catAx"
    };
    let legend = if legend {
        "<c:legend><c:legendPos val=\"b\"/></c:legend>"
    } else {
        ""
    };
    format!(
        "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"><c:chart><c:plotArea>{MANUAL}<c:{kind}>{options}{series}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:{kind}><c:{cat}><c:axId val=\"1\"/><c:scaling><c:max val=\"4\"/><c:min val=\"0\"/></c:scaling><c:axPos val=\"b\"/><c:tickLblPos val=\"none\"/><c:crossAx val=\"2\"/></c:{cat}><c:valAx><c:axId val=\"2\"/><c:scaling><c:max val=\"10\"/><c:min val=\"0\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx></c:plotArea>{legend}</c:chart></c:chartSpace>"
    )
}

fn deck(source: &str, bytes: &[u8], trailing: &str, image_rels: &str) -> Vec<u8> {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"635000\" y=\"508000\"/><a:ext cx=\"7620000\" cy=\"5080000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>{trailing}"
    );
    let data = fixture(
        &frame,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[
                    ("chart", "chart", "../charts/chart.xml"),
                    ("picture", "image", "../media/slide.png"),
                ]),
            ),
            ("ppt/charts/chart.xml", source.into()),
            ("ppt/charts/_rels/chart.xml.rels", image_rels.into()),
        ],
    );
    let data = with_image(data, "ppt/media/marker.png", bytes);
    let data = with_image(data, "ppt/media/other.png", &bitmap(16, 32));
    with_image(data, "ppt/media/slide.png", &sample_png())
}

fn image_rels() -> String {
    rels(&[
        ("picture", "image", "../media/marker.png"),
        ("other", "image", "../media/other.png"),
    ])
}
fn read(source: &str) -> Presentation {
    pptx::read(&deck(source, &bitmap(64, 32), "", &image_rels())).unwrap()
}
fn supported(p: &Presentation) {
    assert!(
        p.diagnostics.iter().all(|d| d.code == "pptx_chart_layout"),
        "{:?}",
        p.diagnostics
    );
}
fn groups(p: &Presentation) -> Vec<&ObjectGroup> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Group(g)
                if g.elements
                    .iter()
                    .any(|e| matches!(e, Element::Picture { .. })) =>
            {
                Some(g)
            }
            _ => None,
        })
        .collect()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.002, "{a} != {b}");
}

#[test]
fn picture_markers_use_intrinsic_dimensions_and_resolve_chart_relationships() {
    let p = read(&chart("lineChart", &marker(FILL), "", false));
    supported(&p);
    let marks = groups(&p);
    assert_eq!(marks.len(), 3);
    for (i, m) in marks.iter().enumerate() {
        near(m.bounds.width, 64.);
        near(m.bounds.height, 32.);
        near(m.bounds.x + 32., 240. + 140. * i as f64);
        near(m.bounds.y + 16., 274. - 44. * i as f64);
        assert!(
            matches!(&m.elements[0],Element::Picture{bytes,clip:None,..} if *bytes==bitmap(64,32))
        );
    }
    let original = &p.slides[0].elements;
    for size in ["<c:size val=\"2\"/>", "<c:size val=\"72\"/>", ""] {
        let changed = read(&chart(
            "lineChart",
            &marker(FILL).replace("<c:size val=\"24\"/>", size),
            "",
            false,
        ));
        assert_eq!(&changed.slides[0].elements, original);
    }
}

#[test]
fn image_dpi_controls_physical_marker_size_before_effects() {
    use image::codecs::jpeg::{JpegEncoder, PixelDensity};
    for dpi in [72, 96, 144] {
        let mut bytes = Vec::new();
        let mut encoder = JpegEncoder::new(&mut bytes);
        encoder.set_pixel_density(PixelDensity::dpi(dpi));
        encoder
            .encode(&[255; 64 * 32 * 3], 64, 32, image::ExtendedColorType::Rgb8)
            .unwrap();
        for opacity in [false, true] {
            let fill = if opacity {
                FILL.replace(
                    "<a:blip r:embed=\"picture\"/>",
                    "<a:blip r:embed=\"picture\"><a:alphaModFix amt=\"50000\"/></a:blip>",
                )
            } else {
                FILL.into()
            };
            let p = pptx::read(&deck(
                &chart("lineChart", &marker(&fill), "", false),
                &bytes,
                "",
                &image_rels(),
            ))
            .unwrap();
            supported(&p);
            near(groups(&p)[0].bounds.width, 64. * 72. / f64::from(dpi));
            near(groups(&p)[0].bounds.height, 32. * 72. / f64::from(dpi));
        }
    }
}

#[test]
fn picture_marker_overrides_inherit_or_clear_the_series_image() {
    for (point, count, width) in [
        ("<c:size val=\"8\"/>".to_owned(), 3, 64.),
        ("<c:spPr><a:noFill/></c:spPr>".into(), 2, 64.),
        ("<c:symbol val=\"none\"/>".into(), 2, 64.),
        ("<c:symbol val=\"circle\"/>".into(), 2, 64.),
        (
            format!("<c:spPr>{}</c:spPr>", FILL.replace("picture", "other")),
            3,
            16.,
        ),
    ] {
        let extra = format!("<c:dPt><c:idx val=\"1\"/><c:marker>{point}</c:marker></c:dPt>");
        let p = read(&chart("lineChart", &marker(FILL), &extra, false));
        supported(&p);
        let marks = groups(&p);
        assert_eq!(marks.len(), count);
        if count == 3 {
            near(marks[1].bounds.width, width);
            near(marks[1].bounds.x + width / 2., 380.);
        }
    }
}

#[test]
fn individual_picture_markers_do_not_turn_other_points_into_images() {
    let extra = format!("<c:dPt><c:idx val=\"1\"/>{}</c:dPt>", marker(FILL));
    let p = read(&chart(
        "lineChart",
        "<c:marker><c:symbol val=\"none\"/></c:marker>",
        &extra,
        false,
    ));
    supported(&p);
    assert_eq!(groups(&p).len(), 1);
    near(groups(&p)[0].bounds.x, 348.);
}

#[test]
fn picture_markers_support_xy_radar_and_stock_series() {
    for kind in ["scatterChart", "radarChart", "stockChart"] {
        let p = read(&chart(kind, &marker(FILL), "", false));
        supported(&p);
        let marks = groups(&p);
        assert_eq!(marks.len(), 3, "{kind}");
        for m in &marks {
            near(m.bounds.width, 64.);
            near(m.bounds.height, 32.);
        }
        if kind == "scatterChart" {
            near(marks[0].bounds.x + 32., 275.);
            near(marks[2].bounds.x + 32., 485.);
        }
    }
}

#[test]
fn picture_marker_legends_scale_proportionally_and_respect_deletion() {
    let source = chart("lineChart", &marker(FILL), "", true);
    let p = read(&source);
    supported(&p);
    let marks = groups(&p);
    assert_eq!(marks.len(), 4);
    near(marks[3].bounds.width, 5.);
    near(marks[3].bounds.height, 2.5);
    let p = read(&source.replace(
        "</c:legend>",
        "<c:legendEntry><c:idx val=\"0\"/><c:delete/></c:legendEntry></c:legend>",
    ));
    supported(&p);
    assert_eq!(groups(&p).len(), 3);
}

#[test]
fn crop_opacity_and_outline_keep_editable_images() {
    let fill = FILL
        .replace("<a:stretch>", "<a:srcRect l=\"25000\"/><a:stretch>")
        .replace(
            "<a:blip r:embed=\"picture\"/>",
            "<a:blip r:embed=\"picture\"><a:alphaModFix amt=\"50000\"/></a:blip>",
        );
    let p = read(&chart(
        "lineChart",
        &marker(&format!(
            "{fill}<a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:ln>"
        )),
        "",
        false,
    ));
    supported(&p);
    let m = groups(&p)[0];
    let Element::Picture {
        bounds,
        clip,
        bytes,
        ..
    } = &m.elements[0]
    else {
        panic!()
    };
    near(bounds.x, -64. / 3.);
    near(bounds.width, 64. / 0.75);
    assert!(clip.is_some());
    assert_eq!(
        image::load_from_memory(bytes)
            .unwrap()
            .to_rgba8()
            .get_pixel(0, 0)
            .0,
        [255, 0, 0, 128]
    );
    assert!(
        matches!(&m.elements[1],Element::Shape(s) if s.fill.is_none() && s.stroke.as_ref().unwrap().width==2.)
    );
    let (back, _) = compile_import(&p);
    let again = pptx::read(&pptx::write(&back).unwrap()).unwrap();
    assert_eq!(
        elements(&again)
            .iter()
            .filter(|e| matches!(e, Element::Picture { .. }))
            .count(),
        3
    );
    assert!(
        !elements(&again)
            .iter()
            .any(|e| matches!(e, Element::Drawing { .. }))
    );
}

#[test]
fn tile_and_fill_dpi_do_not_resize_picture_markers() {
    let expected = read(&chart("lineChart", &marker(FILL), "", false));
    for fill in [
        FILL.replace("<a:blipFill>", "<a:blipFill dpi=\"144\">"),
        FILL.replace(
            "<a:stretch><a:fillRect/></a:stretch>",
            "<a:tile sx=\"50000\" sy=\"50000\"/>",
        ),
    ] {
        let p = read(&chart("lineChart", &marker(&fill), "", false));
        supported(&p);
        assert_eq!(p.slides[0].elements, expected.slides[0].elements);
    }
}

#[test]
fn missing_external_or_invalid_marker_images_leave_the_series_line() {
    for (fill, bytes, rels) in [
        ("".to_owned(), bitmap(64, 32), image_rels()),
        (
            FILL.replace("picture", "missing"),
            bitmap(64, 32),
            image_rels(),
        ),
        (FILL.into(), b"invalid PNG".to_vec(), image_rels()),
        (
            FILL.into(),
            bitmap(64, 32),
            image_rels().replace(
                "Target=\"../media/marker.png\"",
                "TargetMode=\"External\" Target=\"https://example.invalid/marker.png\"",
            ),
        ),
        (
            FILL.into(),
            bitmap(64, 32),
            image_rels().replace("/image\"", "/hyperlink\""),
        ),
        (
            FILL.replace("<a:stretch>", "<a:srcRect l=\"100000\"/><a:stretch>"),
            bitmap(64, 32),
            image_rels(),
        ),
    ] {
        let p = pptx::read(&deck(
            &chart("lineChart", &marker(&fill), "", false),
            &bytes,
            "",
            &rels,
        ))
        .unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_chart"
                    && d.message.contains("Picture chart marker")),
            "{:?}",
            p.diagnostics
        );
        assert!(groups(&p).is_empty());
        assert!(elements(&p).iter().any(|e| matches!(e,Element::Shape(s) if s.stroke.as_ref().is_some_and(|s| s.paint==Brush::Solid{color:[0,128,0,255]}))));
    }
}

#[test]
fn chart_relationship_scope_is_restored_for_following_slide_images() {
    let trailing = "<p:pic><p:nvPicPr><p:cNvPr id=\"99\" name=\"Slide picture\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"picture\"/><a:stretch/></p:blipFill><p:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"127000\" cy=\"127000\"/></a:xfrm></p:spPr></p:pic>";
    for source in [
        chart("lineChart", &marker(FILL), "", false),
        chart("surfaceChart", "", "", false),
    ] {
        let p = pptx::read(&deck(&source, &bitmap(64, 32), trailing, &image_rels())).unwrap();
        assert!(
            matches!(p.slides[0].elements.last(),Some(Element::Picture{bytes,..}) if *bytes==sample_png())
        );
    }
}

#[test]
fn svg_marker_dimensions_come_from_the_vector_not_the_raster_preview() {
    let blip = "<a:blip r:embed=\"picture\"><a:extLst><a:ext uri=\"{96DAC541-7B7A-43D3-8B79-37D633B846F1}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"vector\"/></a:ext></a:extLst></a:blip>";
    let fill = FILL.replace("<a:blip r:embed=\"picture\"/>", blip);
    let rels = image_rels().replace("</Relationships>", &format!("<Relationship Id=\"vector\" Type=\"{R}/image\" Target=\"../media/marker.svg\"/></Relationships>"));
    for (width, height, expected) in [("64px", "32px", [48., 24.]), ("12pt", "6pt", [12., 6.])] {
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 64 32\"><path d=\"M0 0H64V32H0Z\" fill=\"blue\"/></svg>"
        );
        let data = deck(
            &chart("lineChart", &marker(&fill), "", false),
            &bitmap(64, 32),
            "",
            &rels,
        );
        let p = pptx::read(&with_image(data, "ppt/media/marker.svg", svg.as_bytes())).unwrap();
        supported(&p);
        let marks = groups(&p);
        near(marks[0].bounds.width, expected[0]);
        near(marks[0].bounds.height, expected[1]);
        assert!(matches!(&marks[0].elements[0], Element::Picture{svg:Some(s), ..} if *s==svg));
        let (back, _) = compile_import(&p);
        // SVG pictures retain a vector payload and an Office preview instead
        // of being decomposed into shapes during the return conversion.
        assert_eq!(
            elements(&back)
                .iter()
                .filter(|e| matches!(e, Element::Picture { svg: Some(_), .. }))
                .count(),
            3
        );
    }
}

#[test]
fn missing_and_out_of_range_points_do_not_leave_floating_picture_markers() {
    let source = chart("scatterChart", &marker(FILL), "", false)
        .replace("<c:pt idx=\"1\"><c:v>5</c:v></c:pt>", "")
        .replace("<c:v>7</c:v>", "<c:v>20</c:v>");
    let p = read(&source);
    supported(&p);
    assert_eq!(groups(&p).len(), 1);
    near(groups(&p)[0].bounds.x + 32., 275.);
}
