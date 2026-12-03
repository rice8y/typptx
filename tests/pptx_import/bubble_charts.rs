use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const IDS: &str = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
const GREEN: Brush = Brush::Solid {
    color: [0, 170, 0, 255],
};

fn numbers(values: &[Option<f64>]) -> String {
    format!(
        "<c:numLit><c:ptCount val=\"{}\"/>{}</c:numLit>",
        values.len(),
        values
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.map(|v| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>")))
            .collect::<String>()
    )
}

fn series(sizes: &[Option<f64>]) -> String {
    let xs = (0..sizes.len())
        .map(|i| Some(2. + 3. * i as f64))
        .collect::<Vec<_>>();
    format!(
        "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>Bubbles</c:v></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln></c:spPr><c:dLbls><c:showBubbleSize/></c:dLbls><c:xVal>{}</c:xVal><c:yVal>{}</c:yVal><c:bubbleSize>{}</c:bubbleSize></c:ser>",
        numbers(&xs),
        numbers(&vec![Some(5.); sizes.len()]),
        numbers(sizes)
    )
}

fn axes() -> String {
    [(1,2,"b"),(2,1,"l")].into_iter().map(|(id,cross,pos)|format!("<c:valAx><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/><c:max val=\"10\"/><c:min val=\"0\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"{pos}\"/><c:crossAx val=\"{cross}\"/></c:valAx>")).collect()
}

fn deck(series: &str, options: &str, axes: &str) -> Vec<u8> {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Bubbles\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"635000\" y=\"508000\"/><a:ext cx=\"7620000\" cy=\"5080000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
    );
    fixture(
        &frame,
        vec![
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("chart", "chart", "../charts/chart.xml")]),
            ),
            (
                "ppt/charts/chart.xml",
                format!(
                    "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\"><c:chart><c:plotArea><c:layout><c:manualLayout><c:x val=\"0.1\"/><c:y val=\"0.1\"/><c:w val=\"0.8\"/><c:h val=\"0.75\"/></c:manualLayout></c:layout><c:bubbleChart>{series}{options}{IDS}</c:bubbleChart>{axes}</c:plotArea></c:chart></c:chartSpace>"
                ),
            ),
        ],
    )
}

fn read(s: &str, options: &str) -> Presentation {
    let p = pptx::read(&deck(s, options, &axes())).unwrap();
    assert!(
        p.diagnostics.iter().all(|d| d.code == "pptx_chart_layout"),
        "{:?}",
        p.diagnostics
    );
    p
}

fn marks(p: &Presentation) -> Vec<&VectorShape> {
    elements(p)
        .into_iter()
        .filter_map(|e| {
            if let Element::Shape(s) = e {
                Some(s)
            } else {
                None
            }
        })
        .collect()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.01, "{a} != {b}");
}

#[test]
fn bubble_area_and_width_sizes_match_native_powerpoint_and_roundtrip() {
    let s = series(&[Some(1.), Some(4.), Some(9.)]);
    for (mode, diameters) in [("area", [30., 60., 90.]), ("w", [10., 40., 90.])] {
        let p = read(&s, &format!("<c:sizeRepresents val=\"{mode}\"/>"));
        let m = marks(&p);
        assert_eq!(m.len(), 3);
        for (i, (m, d)) in m.iter().zip(diameters).enumerate() {
            near(m.bounds.width, d);
            near(m.bounds.height, d);
            near(m.bounds.x + d / 2., 206. + 144. * i as f64);
            near(m.bounds.y + d / 2., 230.);
            assert_eq!(m.fill, Some(GREEN));
        }
        let (back, _) = compile_import(&p);
        let back_marks = marks(&back);
        assert_eq!(back_marks.len(), 3);
        for (m, d) in back_marks.iter().zip(diameters) {
            near(m.bounds.width, d);
        }
        let native = pptx::write(&back).unwrap();
        let again = pptx::read(&native).unwrap();
        assert!(text(&again).contains('9'));
        assert!(
            !elements(&again)
                .iter()
                .any(|e| matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
        );
    }
}

#[test]
fn bubble_scale_matches_native_measurements_and_zero_keeps_labels() {
    let s = series(&[Some(1.), Some(4.), Some(9.)]);
    // Diameters measured from PowerPoint PDF output for a 600x400pt frame.
    for (factor, expected) in [
        (25, 27.210938),
        (50, 50.867188),
        (75, 71.632812),
        (100, 90.),
        (125, 106.367188),
        (150, 121.03125),
        (200, 146.25),
        (250, 167.140624),
        (300, 184.734376),
    ] {
        for suffix in ["", "%"] {
            let p = read(&s, &format!("<c:bubbleScale val=\"{factor}{suffix}\"/>"));
            near(marks(&p)[2].bounds.width, expected);
        }
    }
    let p = read(&s, "<c:bubbleScale val=\"0\"/>");
    assert!(marks(&p).is_empty());
    assert_eq!(text(&p), "149");
}

#[test]
fn bubble_negative_sizes_have_white_fill_and_share_a_series_wide_scale() {
    let s = series(&[Some(1.), Some(-16.), Some(9.)]);
    let hidden = read(&s, "");
    assert_eq!(marks(&hidden).len(), 2);
    near(marks(&hidden)[1].bounds.width, 90.);
    assert_eq!(text(&hidden), "19");
    let shown = read(&s, "<c:showNegBubbles/>");
    let m = marks(&shown);
    assert_eq!(m.len(), 3);
    for (m, d) in m.iter().zip([22.5, 90., 67.5]) {
        near(m.bounds.width, d);
    }
    assert_eq!(m[1].fill, Some(Brush::Solid { color: [255; 4] }));
    assert!(text(&shown).contains("-16"));
    for invert in [0, 1] {
        let p = read(
            &s.replace(
                "<c:dLbls>",
                &format!("<c:invertIfNegative val=\"{invert}\"/><c:dLbls>"),
            ),
            "<c:showNegBubbles/>",
        );
        assert_eq!(marks(&p)[1].fill, Some(Brush::Solid { color: [255; 4] }));
    }
}

#[test]
fn bubble_missing_and_zero_sizes_keep_indices_without_inventing_marks() {
    for middle in [None, Some(0.)] {
        let p = read(&series(&[Some(1.), middle, Some(9.)]), "");
        let m = marks(&p);
        assert_eq!(m.len(), 2);
        near(m[1].bounds.x + m[1].bounds.width / 2., 494.);
        assert_eq!(text(&p), "19");
    }
    let p = read(&series(&[Some(0.), Some(0.), Some(0.)]), "");
    assert!(marks(&p).is_empty());
}

fn with_data(s: &str, field: &str, values: Option<&[Option<f64>]>) -> String {
    let start = s.find(&format!("<c:{field}>")).unwrap();
    let end = s.find(&format!("</c:{field}>")).unwrap() + field.len() + 5;
    let replacement = values.map_or_else(String::new, |values| {
        format!("<c:{field}>{}</c:{field}>", numbers(values))
    });
    format!("{}{replacement}{}", &s[..start], &s[end..])
}

#[test]
fn bubble_series_share_sizes_and_respect_reversed_numeric_axes() {
    let s = series(&[Some(1.), Some(4.), Some(9.)]);
    let second = series(&[Some(4.), Some(16.), Some(36.)]).replace("val=\"0\"", "val=\"1\"");
    let p = read(&format!("{s}{second}"), "");
    let m = marks(&p);
    assert_eq!(m.len(), 6);
    for (m, size) in m.iter().zip([15., 30., 45., 30., 60., 90.]) {
        near(m.bounds.width, size);
    }
    let p = pptx::read(&deck(&s, "", &axes().replace("minMax", "maxMin"))).unwrap();
    for (i, m) in marks(&p).iter().enumerate() {
        near(m.bounds.x + m.bounds.width / 2., 494. - 144. * i as f64);
    }
}

#[test]
fn bubble_point_styles_and_3d_overrides_remain_editable() {
    let s = series(&[Some(1.), Some(4.), Some(9.)]).replace("<c:dLbls>",
        "<c:dPt><c:idx val=\"1\"/><c:spPr><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr></c:dPt><c:dPt><c:idx val=\"2\"/><c:spPr><a:noFill/></c:spPr></c:dPt><c:dLbls>");
    let p = read(&s, "");
    let m = marks(&p);
    assert_eq!(m[0].fill, Some(GREEN));
    assert_eq!(
        m[1].fill,
        Some(Brush::Solid {
            color: [255, 0, 0, 255]
        })
    );
    assert!(m[1].stroke.is_none());
    assert!(m[2].fill.is_none());
    assert!(m[2].stroke.is_some());
    let s = s.replace("</c:ser>", "<c:bubble3D/></c:ser>");
    let p = pptx::read(&deck(&s, "", &axes())).unwrap();
    assert_eq!(
        p.diagnostics
            .iter()
            .filter(|d| d.code == "pptx_bubble_3d")
            .count(),
        1
    );
    assert_eq!(marks(&p).len(), 3);
    let s = s.replace("<c:bubble3D/>", "<c:bubble3D val=\"0\"/>");
    read(&s, "<c:bubble3D/>"); // Series-level false overrides the plot default.
}

#[test]
fn boundary_bubbles_clip_fill_and_outline_without_a_straight_cut_border() {
    let s = series(&[Some(1.), Some(4.), Some(9.)]);
    let s = with_data(&s, "xVal", Some(&[Some(0.), Some(5.), Some(10.5)]));
    let p = read(&s, "");
    let m = marks(&p);
    assert_eq!(m.iter().filter(|m| m.fill.is_some()).count(), 3);
    for m in &m {
        assert!(m.bounds.x >= 110. - 1e-8 && m.bounds.right() <= 590. + 1e-8);
        assert!(m.bounds.y >= 80. - 1e-8 && m.bounds.bottom() <= 380. + 1e-8);
        if m.stroke.is_some() && m.fill.is_none() {
            // The outline follows the circle; no artificial segment connects
            // the two intersections with the vertical plot boundary.
            assert!(!m.commands.iter().any(|c| matches!(c, PathCommand::Close)));
            let mut previous = None;
            for c in &m.commands {
                if let PathCommand::Move(at) | PathCommand::Line(at) = c {
                    if let Some(before) = previous {
                        let before: [f64; 2] = before;
                        assert!((at[0] - before[0]).hypot(at[1] - before[1]) < 2.);
                    }
                    previous = Some(*at);
                }
            }
        }
    }
    // PowerPoint retains the label while any part of the bubble is visible,
    // even when its center is outside the axis range.
    assert_eq!(text(&p), "149");
    let (back, _) = compile_import(&p);
    for m in marks(&back) {
        assert!(m.bounds.x >= 110. - 0.01 && m.bounds.right() <= 590.01);
    }
}

#[test]
fn bubble_optional_x_and_missing_coordinates_keep_their_data_indices() {
    let s = series(&[Some(1.), Some(4.), Some(9.)]);
    let p = read(&with_data(&s, "xVal", None), "");
    for (i, m) in marks(&p).iter().enumerate() {
        near(m.bounds.x + m.bounds.width / 2., 158. + 48. * i as f64);
    }
    for field in ["xVal", "yVal"] {
        let s = with_data(&s, field, Some(&[Some(5.), None, Some(5.)]));
        let p = read(&s, "");
        let clipped = marks(&p)
            .into_iter()
            .find(|m| m.fill.is_some() && m.stroke.is_none())
            .unwrap();
        if field == "xVal" {
            near(clipped.bounds.x, 110.);
            near(clipped.bounds.width, 30.);
        } else {
            near(clipped.bounds.bottom(), 380.);
            near(clipped.bounds.height, 30.);
        }
        assert_eq!(text(&p), "149");
    }
}

#[test]
fn bubble_labels_follow_radius_positions_and_xy_error_bars() {
    let s = series(&[Some(1.)]);
    for (position, alignment) in [
        ("r", "l"),
        ("l", "r"),
        ("t", "ctr"),
        ("b", "ctr"),
        ("ctr", "ctr"),
    ] {
        let s = s.replace(
            "<c:showBubbleSize/>",
            &format!("<c:dLblPos val=\"{position}\"/><c:showBubbleSize/>"),
        );
        let p = read(&s, "");
        let label = elements(&p)
            .into_iter()
            .find_map(|e| match e {
                Element::Text(t) => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(label.paragraphs[0].alignment, alignment);
        match position {
            "r" => assert!(label.bounds.x > 251.),
            "l" => assert!(label.bounds.right() < 161.),
            "t" => assert!(label.bounds.y < 185.),
            "b" => assert!(label.bounds.y > 275.),
            _ => near(label.bounds.x + label.bounds.width / 2., 206.),
        }
    }
    let errors = ["x", "y"].map(|dir| format!("<c:errBars><c:errDir val=\"{dir}\"/><c:errBarType val=\"both\"/><c:errValType val=\"fixedVal\"/><c:noEndCap val=\"1\"/><c:val val=\"1\"/></c:errBars>")).join("");
    let p = read(&s.replace("<c:xVal>", &format!("{errors}<c:xVal>")), "");
    let m = marks(&p);
    assert_eq!(m.len(), 3);
    near(m[1].bounds.width, 96.);
    near(m[2].bounds.height, 60.);
}

#[test]
fn invalid_bubble_options_and_uncached_sizes_are_diagnosed() {
    let s = series(&[Some(1.)]);
    for (s, options) in [
        (with_data(&s, "bubbleSize", None), String::new()),
        (
            with_data(&s, "bubbleSize", Some(&[Some(f64::NAN)])),
            String::new(),
        ),
        (
            s.replace(
                &numbers(&[Some(1.)]),
                "<c:numRef><c:f>Sheet1!A1</c:f></c:numRef>",
            ),
            String::new(),
        ),
        (s.clone(), "<c:bubbleScale val=\"301\"/>".into()),
        (s.clone(), "<c:bubbleScale val=\"50%%\"/>".into()),
        (s.clone(), "<c:sizeRepresents val=\"volume\"/>".into()),
    ] {
        let p = pptx::read(&deck(&s, &options, &axes())).unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code.starts_with("unsupported_")),
            "{:?}",
            p.diagnostics
        );
        assert!(marks(&p).is_empty());
    }
}
