use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const IDS: &str = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
const BARS: &str = "<c:hiLowLines/><c:upDownBars/>";
const LIGHT: Brush = Brush::Solid {
    color: [249, 249, 249, 255],
};
const DARK: Brush = Brush::Solid {
    color: [63, 63, 63, 255],
};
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
fn series(i: usize, values: &[Option<f64>]) -> String {
    format!(
        "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>Series {i}</c:v></c:tx><c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker><c:cat><c:strLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>A</c:v></c:pt><c:pt idx=\"1\"><c:v>B</c:v></c:pt><c:pt idx=\"2\"><c:v>C</c:v></c:pt></c:strLit></c:cat><c:val>{}</c:val></c:ser>",
        numbers(values)
    )
}
fn ohlc() -> String {
    [[4., 6., 3.], [8., 9., 7.], [2., 3., 1.], [6., 4., 3.]]
        .iter()
        .enumerate()
        .map(|(i, v)| series(i, &v.map(Some)))
        .collect()
}
fn axes() -> String {
    "<c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/><c:max val=\"10\"/><c:min val=\"0\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/><c:crossBetween val=\"between\"/></c:valAx>" .into()
}
fn deck(s: &str, options: &str, axes: &str, extra: &str) -> Vec<u8> {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Stock\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"635000\" y=\"508000\"/><a:ext cx=\"7620000\" cy=\"5080000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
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
                    "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\"><c:chart><c:plotArea><c:layout><c:manualLayout><c:x val=\"0.1\"/><c:y val=\"0.1\"/><c:w val=\"0.8\"/><c:h val=\"0.75\"/></c:manualLayout></c:layout>{extra}<c:stockChart>{s}{options}{IDS}</c:stockChart>{axes}</c:plotArea></c:chart></c:chartSpace>"
                ),
            ),
        ],
    )
}
fn read(s: &str, options: &str) -> Presentation {
    let p = pptx::read(&deck(s, options, &axes(), "")).unwrap();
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
fn body(p: &Presentation) -> Vec<&VectorShape> {
    marks(p).into_iter().filter(|s| s.fill.is_some()).collect()
}

#[test]
fn stock_ohlc_matches_native_geometry_and_remains_editable_through_typst() {
    let p = read(&ohlc(), BARS);
    let m = marks(&p);
    assert_eq!(m.len(), 6);
    // Measured on PowerPoint's 600x400pt frame, with the 480x300pt manual plot.
    for (i, (y, h)) in [(140., 180.), (110., 180.), (170., 180.)]
        .into_iter()
        .enumerate()
    {
        near(m[i].bounds.x, 190. + 160. * i as f64);
        near(m[i].bounds.y, y);
        near(m[i].bounds.height, h);
    }
    for (i, (x, y, h, fill)) in [
        (158., 200., 60., LIGHT),
        (318., 200., 60., DARK),
        (478., 290., 0.24, DARK),
    ]
    .into_iter()
    .enumerate()
    {
        let s = m[i + 3];
        near(s.bounds.x, x);
        near(s.bounds.y, y);
        near(s.bounds.width, 64.);
        near(s.bounds.height, h);
        assert_eq!(s.fill, Some(fill));
    }
    let (back, _) = compile_import(&p);
    assert_eq!(marks(&back).len(), 6);
    let again = pptx::read(&pptx::write(&back).unwrap()).unwrap();
    assert_eq!(marks(&again).len(), 6);
    assert!(
        !elements(&again)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
    );
    for (before, after) in marks(&p).iter().zip(marks(&again)) {
        near(before.bounds.x, after.bounds.x);
        near(before.bounds.height, after.bounds.height);
    }
}

#[test]
fn stock_hlc_uses_close_dash_markers_without_inventing_bodies() {
    let s = [[8., 9., 7.], [2., 3., 1.], [6., 4., 3.]]
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let s = series(i, &v.map(Some));
            if i == 2 {
                s.replace(
                    "<c:symbol val=\"none\"/>",
                    "<c:symbol val=\"dash\"/><c:size val=\"8\"/>",
                )
            } else {
                s
            }
        })
        .collect::<String>();
    let p = read(&s, "<c:hiLowLines/>");
    assert_eq!(marks(&p).len(), 6);
    for (s, y) in body(&p).iter().zip([200., 260., 290.]) {
        near(s.bounds.width, 8.);
        near(s.bounds.height, 1.6);
        near(s.bounds.y + 0.8, y);
    }
}

#[test]
fn stock_gap_width_and_styles_preserve_explicit_no_fill() {
    for (gap, width) in [("0", 160.), ("150", 64.), ("150%", 64.), ("500", 160. / 6.)] {
        let p = read(
            &ohlc(),
            &format!("<c:upDownBars><c:gapWidth val=\"{gap}\"/></c:upDownBars>"),
        );
        assert_eq!(body(&p).len(), 3);
        near(body(&p)[0].bounds.width, width);
    }
    let p = read(
        &ohlc(),
        "<c:hiLowLines><c:spPr><a:ln><a:noFill/></a:ln></c:spPr></c:hiLowLines><c:upDownBars><c:upBars><c:spPr><a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill></a:ln></c:spPr></c:upBars><c:downBars><c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr></c:downBars></c:upDownBars>",
    );
    assert_eq!(marks(&p).len(), 1);
    let s = marks(&p)[0];
    assert_eq!(s.fill, Some(GREEN));
    near(s.stroke.as_ref().unwrap().width, 2.);
}

#[test]
fn stock_missing_values_are_zero_and_high_low_uses_every_series() {
    let s = series(0, &[Some(9.), None, Some(3.)])
        + &series(1, &[Some(2.), Some(9.), Some(7.)])
        + &series(2, &[Some(5.), Some(3.), Some(1.)])
        + &series(3, &[Some(6.), Some(4.), Some(3.)]);
    let p = read(&s, BARS);
    let m = marks(&p);
    near(m[0].bounds.y, 110.);
    near(m[0].bounds.height, 210.); // Open is the highest.
    near(m[1].bounds.y, 110.);
    near(m[1].bounds.height, 270.); // Missing open becomes zero.
    near(m[4].bounds.y, 260.);
    near(m[4].bounds.height, 120.);
    assert_eq!(m[4].fill, Some(LIGHT));
}

#[test]
fn stock_reversed_axes_swap_body_styles_and_keep_category_order() {
    let p = pptx::read(&deck(
        &ohlc(),
        BARS,
        &axes().replace("minMax", "maxMin"),
        "",
    ))
    .unwrap();
    let m = marks(&p);
    for (i, s) in m[..3].iter().enumerate() {
        near(s.bounds.x, 510. - 160. * i as f64);
    }
    let b = body(&p);
    assert_eq!(b[0].fill, Some(DARK));
    assert_eq!(b[1].fill, Some(LIGHT));
    near(b[0].bounds.y, 200.);
    near(b[0].bounds.x, 478.);
}

#[test]
fn stock_mid_category_endpoints_keep_whole_bodies_inside_plot() {
    let p = pptx::read(&deck(
        &ohlc(),
        BARS,
        &axes().replace("between", "midCat"),
        "",
    ))
    .unwrap();
    let m = marks(&p);
    for (s, x) in m[..3].iter().zip([110., 350., 590.]) {
        near(s.bounds.x, x);
    }
    for (s, x) in body(&p).iter().zip([110., 302., 494.]) {
        near(s.bounds.x, x);
        near(s.bounds.width, 96.);
    }
}

#[test]
fn stock_drop_lines_and_explicit_series_lines_are_retained() {
    let s = ohlc()
        .replace(
            "<a:noFill/>",
            "<a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill>",
        )
        .replace("</c:ser>", "<c:smooth val=\"0\"/></c:ser>");
    let p = read(&s, "<c:dropLines/>");
    let m = marks(&p);
    assert_eq!(m.len(), 7);
    assert!(
        m[..4]
            .iter()
            .all(|s| s.stroke.as_ref().unwrap().paint == GREEN)
    );
    for (s, (y, h)) in m[4..]
        .iter()
        .zip([(140., 240.), (110., 270.), (170., 210.)])
    {
        near(s.bounds.y, y);
        near(s.bounds.height, h);
    }
    let p = read(&ohlc(), "");
    assert!(marks(&p).is_empty());
}

#[test]
fn stock_defaults_keep_markers_and_editable_smoothed_lines() {
    let s = ohlc()
        .replace("<c:spPr><a:ln><a:noFill/></a:ln></c:spPr>", "")
        .replace("<c:marker><c:symbol val=\"none\"/></c:marker>", "");
    let p = pptx::read(&deck(&s, "", &axes(), "")).unwrap();
    assert!(p.diagnostics.iter().all(|d| d.code == "pptx_chart_layout"));
    let curves = marks(&p)
        .into_iter()
        .filter(|s| {
            s.commands
                .iter()
                .any(|c| matches!(c, PathCommand::Cubic(..)))
        })
        .count();
    assert_eq!(curves, 8);
    assert_eq!(marks(&p).len() - curves, 15); // Three diamonds/squares/triangles and six X strokes.
    assert_eq!(body(&p).len(), 9);
}

#[test]
fn stock_date_labels_and_volume_on_secondary_axis_share_categories() {
    let dates = "<c:numLit><c:formatCode>yyyy-mm-dd</c:formatCode><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>45000</c:v></c:pt><c:pt idx=\"1\"><c:v>45001</c:v></c:pt><c:pt idx=\"2\"><c:v>45004</c:v></c:pt></c:numLit>";
    let old = "<c:strLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>A</c:v></c:pt><c:pt idx=\"1\"><c:v>B</c:v></c:pt><c:pt idx=\"2\"><c:v>C</c:v></c:pt></c:strLit>";
    let stock = ohlc().replace(old, dates);
    let volume = series(4, &[Some(100.), Some(200.), Some(150.)])
        .replace(old, dates)
        .replace(
            "<c:spPr>",
            "<c:spPr><a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill>",
        );
    let extra = format!(
        "<c:barChart><c:barDir val=\"col\"/>{volume}<c:axId val=\"1\"/><c:axId val=\"3\"/></c:barChart>"
    );
    let axes = axes()
        .replace("catAx", "dateAx")
        .replace("<c:delete val=\"1\"/>", "<c:delete val=\"0\"/>")
        + "<c:valAx><c:axId val=\"3\"/><c:scaling><c:min val=\"0\"/><c:max val=\"300\"/></c:scaling><c:delete val=\"1\"/><c:axPos val=\"r\"/><c:crossAx val=\"1\"/></c:valAx>";
    let p = pptx::read(&deck(&stock, BARS, &axes, &extra)).unwrap();
    assert!(text(&p).contains("2023-03-15"));
    assert!(text(&p).contains("2023-03-19"));
    let b = body(&p);
    assert_eq!(b.len(), 6);
    for (s, h) in b[..3].iter().zip([100., 200., 150.]) {
        near(s.bounds.height, h);
    }
    near(b[3].bounds.y, 200.);
    near(b[3].bounds.height, 60.);
}

#[test]
fn stock_clips_value_extents_and_supports_logarithmic_axes() {
    let s = series(0, &[Some(-5.), Some(2.), Some(10.)])
        + &series(1, &[Some(20.), Some(4.), Some(11.)]);
    let p = read(&s, BARS);
    let m = marks(&p);
    near(m[0].bounds.y, 80.);
    near(m[0].bounds.height, 300.);
    near(body(&p)[0].bounds.height, 300.);
    assert!(
        m.iter()
            .all(|s| s.bounds.y >= 80. && s.bounds.bottom() <= 380.)
    );
    let s = series(0, &[Some(1.), Some(10.), Some(100.)])
        + &series(1, &[Some(10.), Some(100.), Some(1000.)]);
    let axes = axes().replace(
        "<c:max val=\"10\"/><c:min val=\"0\"/>",
        "<c:logBase val=\"10\"/><c:max val=\"1000\"/><c:min val=\"1\"/>",
    );
    let p = pptx::read(&deck(&s, BARS, &axes, "")).unwrap();
    assert_eq!(body(&p).len(), 3);
    for s in body(&p) {
        near(s.bounds.height, 100.);
    }
}

#[test]
fn stock_xml_series_order_selects_body_endpoints_and_labels_remain_text() {
    let rows = [[4., 6., 3.], [8., 9., 7.], [2., 3., 1.], [6., 4., 3.]]
        .iter()
        .enumerate()
        .map(|(i, v)| series(i, &v.map(Some)))
        .collect::<Vec<_>>();
    let s = format!("{}{}{}{}", rows[2], rows[3], rows[0], rows[1]);
    let p = read(&s, &format!("<c:dLbls><c:showVal/></c:dLbls>{BARS}"));
    let b = body(&p);
    assert_eq!(b[0].fill, Some(LIGHT));
    assert_eq!(b[1].fill, Some(LIGHT));
    near(b[0].bounds.height, 180.);
    assert_eq!(text(&p), "231643463897");
}

#[test]
fn stock_point_markers_inherit_size_and_fill_and_can_override_symbol() {
    let s=series(0,&[Some(2.),Some(4.),Some(6.)])
        .replace("<c:symbol val=\"none\"/>","<c:symbol val=\"dash\"/><c:size val=\"10\"/><c:spPr><a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr>")
        .replace("<c:cat>","<c:dPt><c:idx val=\"1\"/><c:marker><c:symbol val=\"circle\"/><c:spPr><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill></a:ln></c:spPr></c:marker></c:dPt><c:dPt><c:idx val=\"2\"/><c:marker><c:symbol val=\"none\"/></c:marker></c:dPt><c:cat>");
    let p = read(&s, "");
    let m = marks(&p);
    assert_eq!(m.len(), 2);
    near(m[0].bounds.width, 10.);
    near(m[0].bounds.height, 2.);
    assert_eq!(m[0].fill, Some(GREEN));
    assert!(m[0].stroke.is_none());
    near(m[1].bounds.height, 10.);
    assert_eq!(m[1].fill, Some(GREEN));
    near(m[1].stroke.as_ref().unwrap().width, 2.);
    let (back, _) = compile_import(&p);
    assert_eq!(marks(&back).len(), 2);
}

fn dated_series(dates: &[f64]) -> String {
    let mut s = ohlc();
    while let Some(start) = s.find("<c:strLit>") {
        let end = start + s[start..].find("</c:strLit>").unwrap() + 11;
        s.replace_range(
            start..end,
            &numbers(&dates.iter().map(|&v| Some(v)).collect::<Vec<_>>()).replace(
                "<c:numLit>",
                "<c:numLit><c:formatCode>yyyy-mm-dd</c:formatCode>",
            ),
        );
    }
    s
}

#[test]
fn stock_calendar_axis_leaves_gaps_for_untraded_days_and_reverses() {
    let s = dated_series(&[45000., 45001., 45004.]);
    for reversed in [false, true] {
        let axes = axes()
            .replace("catAx", "dateAx")
            .replace("<c:delete val=\"1\"/>", "<c:delete val=\"0\"/>");
        let axes = if reversed {
            axes.replacen("minMax", "maxMin", 1)
        } else {
            axes
        };
        let p = pptx::read(&deck(&s, BARS, &axes, "")).unwrap();
        for (m, mut x) in body(&p).iter().zip([158., 254., 542.]) {
            if reversed {
                x = 700. - x;
            }
            near(m.bounds.x + m.bounds.width / 2., x);
            near(m.bounds.width, 38.4);
        }
        assert!(text(&p).contains("2023-03-18")); // A label also exists on a missing date.
    }
}

#[test]
fn stock_calendar_month_year_units_and_limits_control_body_width() {
    for (dates, unit, positions, width) in [
        ([45000., 45031., 45122.], "months", [158., 254., 542.], 38.4),
        ([44927., 45292., 46023.], "years", [170., 290., 530.], 48.),
    ] {
        let axes = axes().replace("catAx", "dateAx").replace(
            "</c:dateAx>",
            &format!("<c:baseTimeUnit val=\"{unit}\"/></c:dateAx>"),
        );
        let p = pptx::read(&deck(&dated_series(&dates), BARS, &axes, "")).unwrap();
        for (m, x) in body(&p).iter().zip(positions) {
            near(m.bounds.x + m.bounds.width / 2., x);
            near(m.bounds.width, width);
        }
    }
    let axes = axes().replace("catAx", "dateAx").replacen(
        "</c:scaling>",
        "<c:min val=\"45001\"/><c:max val=\"45004\"/></c:scaling>",
        1,
    );
    let p = pptx::read(&deck(
        &dated_series(&[45000., 45001., 45004.]),
        BARS,
        &axes,
        "",
    ))
    .unwrap();
    assert_eq!(body(&p).len(), 2);
    for (m, x) in body(&p).iter().zip([170., 530.]) {
        near(m.bounds.x + m.bounds.width / 2., x);
    }
}

#[test]
fn stock_clipping_does_not_add_horizontal_edges_at_cut_boundaries() {
    let axes = axes().replace(
        "<c:max val=\"10\"/><c:min val=\"0\"/>",
        "<c:max val=\"5\"/><c:min val=\"4\"/>",
    );
    let p = pptx::read(&deck(&ohlc(), BARS, &axes, "")).unwrap();
    assert_eq!(body(&p).len(), 2);
    for m in body(&p) {
        near(m.bounds.height, 300.);
        assert!(m.stroke.is_none());
    }
    let edges = marks(&p)
        .into_iter()
        .filter(|s| s.stroke.is_some() && s.bounds.height == 0.)
        .collect::<Vec<_>>();
    assert_eq!(edges.len(), 2);
    for e in edges {
        near(e.bounds.y, 380.);
    }
}

#[test]
fn stock_date_tick_limits_do_not_overflow_and_uncached_picture_markers_are_reported() {
    let date_axes=axes().replace("catAx","dateAx").replace("</c:dateAx>","<c:baseTimeUnit val=\"months\"/><c:majorUnit val=\"2958465\"/><c:majorTimeUnit val=\"years\"/></c:dateAx>");
    let p = pptx::read(&deck(
        &dated_series(&[45000., 45031., 45122.]),
        BARS,
        &date_axes,
        "",
    ))
    .unwrap();
    assert_eq!(body(&p).len(), 3);
    let s = ohlc().replacen("<c:symbol val=\"none\"/>", "<c:symbol val=\"picture\"/>", 1);
    let p = pptx::read(&deck(&s, BARS, &axes(), "")).unwrap();
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.message.contains("Picture chart marker"))
    );
    assert_eq!(body(&p).len(), 3);
}

#[test]
fn stock_series_segments_crossing_date_limits_are_clipped_instead_of_omitted() {
    let s = dated_series(&[45000., 45002., 45004.]);
    let s = &s[..s.find("</c:ser>").unwrap() + 8];
    let s = s
        .replace(
            "<a:noFill/>",
            "<a:solidFill><a:srgbClr val=\"00AA00\"/></a:solidFill>",
        )
        .replace("</c:ser>", "<c:smooth val=\"0\"/></c:ser>");
    let axes = axes().replace("catAx", "dateAx").replacen(
        "</c:scaling>",
        "<c:min val=\"45001\"/><c:max val=\"45003\"/></c:scaling>",
        1,
    );
    let p = pptx::read(&deck(&s, "", &axes, "")).unwrap();
    let m = marks(&p);
    assert_eq!(m.len(), 1);
    near(m[0].bounds.x, 110.);
    near(m[0].bounds.width, 480.);
}
