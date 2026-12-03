use super::*;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const IDS: &str = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
const MAGENTA: Brush = Brush::Solid {
    color: [255, 0, 255, 255],
};
const Y: [Option<f64>; 5] = [Some(2.), Some(5.), Some(4.), Some(8.), Some(10.)];

fn numbers(values: &[Option<f64>]) -> String {
    format!(
        "<c:numLit><c:ptCount val=\"{}\"/>{}</c:numLit>",
        values.len(),
        values
            .iter()
            .enumerate()
            .filter_map(|(i, y)| y.map(|y| format!("<c:pt idx=\"{i}\"><c:v>{y}</c:v></c:pt>")))
            .collect::<String>()
    )
}
fn trend(kind: &str, options: &str) -> String {
    format!(
        "<c:trendline><c:spPr><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"FF00FF\"/></a:solidFill></a:ln></c:spPr><c:trendlineType val=\"{kind}\"/>{options}</c:trendline>"
    )
}
fn series(xs: &[Option<f64>], ys: &[Option<f64>], trends: &str, xy: bool) -> String {
    let (x, y) = if xy { ("xVal", "yVal") } else { ("cat", "val") };
    format!(
        "<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:tx><c:v>Data</c:v></c:tx><c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:marker><c:symbol val=\"none\"/></c:marker>{trends}<c:{x}>{}</c:{x}><c:{y}>{}</c:{y}></c:ser>",
        numbers(xs),
        numbers(ys)
    )
}
fn axes(xy: bool) -> String {
    let x = if xy { "valAx" } else { "catAx" };
    format!(
        "<c:{x}><c:axId val=\"1\"/><c:scaling><c:min val=\"0\"/><c:max val=\"7\"/></c:scaling><c:delete/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:{x}><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"14\"/></c:scaling><c:delete/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>"
    )
}
fn deck(plot: &str, axes: &str, settings: &str) -> Vec<u8> {
    let frame = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"8\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"635000\" y=\"508000\"/><a:ext cx=\"7620000\" cy=\"5080000\"/></p:xfrm><a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" r:id=\"chart\"/></a:graphicData></a:graphic></p:graphicFrame>"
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
                    "<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\"><c:chart><c:plotArea><c:layout><c:manualLayout><c:x val=\"0.1\"/><c:y val=\"0.1\"/><c:w val=\"0.8\"/><c:h val=\"0.75\"/></c:manualLayout></c:layout>{plot}{axes}</c:plotArea>{settings}</c:chart></c:chartSpace>"
                ),
            ),
        ],
    )
}
fn read_xy(
    xs: &[Option<f64>],
    ys: &[Option<f64>],
    trends: &str,
    axis: &str,
    settings: &str,
) -> Presentation {
    pptx::read(&deck(
        &format!(
            "<c:scatterChart><c:scatterStyle val=\"marker\"/>{}{IDS}</c:scatterChart>",
            series(xs, ys, trends, true)
        ),
        axis,
        settings,
    ))
    .unwrap()
}
fn read(trends: &str) -> Presentation {
    let p = read_xy(
        &[Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)],
        &Y,
        trends,
        &axes(true),
        "",
    );
    supported(&p);
    p
}
fn supported(p: &Presentation) {
    assert!(
        p.diagnostics.iter().all(|d| d.code == "pptx_chart_layout"),
        "{:?}",
        p.diagnostics
    );
}
fn marks(p: &Presentation) -> Vec<&VectorShape> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Shape(s) if s.stroke.as_ref().is_some_and(|s| s.paint == MAGENTA) => Some(s),
            _ => None,
        })
        .collect()
}
fn points(s: &VectorShape) -> Vec<[f64; 2]> {
    s.commands
        .iter()
        .filter_map(|c| match c {
            PathCommand::Move(p) | PathCommand::Line(p) => {
                Some([p[0] + s.bounds.x, p[1] + s.bounds.y])
            }
            _ => None,
        })
        .collect()
}
fn data(s: &VectorShape) -> Vec<[f64; 2]> {
    points(s)
        .into_iter()
        .map(|[x, y]| [(x - 110.) / 480. * 7., (380. - y) / 300. * 14.])
        .collect()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-7, "{a} != {b}");
}
fn label_text(p: &Presentation) -> String {
    elements(p)
        .into_iter()
        .filter_map(|e| {
            if let Element::Text(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .flat_map(|t| &t.paragraphs)
        .map(|p| p.runs.iter().map(|r| r.text.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn six_trendline_types_match_powerpoint_coefficients_and_scores() {
    // These equations/R² values were independently displayed by PowerPoint
    // for Mac, from the same five cached points. Exponential/power R² uses
    // original-space correlation, not log-space R² or 1-SSE/SST.
    for (kind, option, equation, score, start, end) in [
        ("linear", "", "y = 1.9x + 0.1", "0.8848", 2., 9.6),
        (
            "poly",
            "<c:order val=\"2\"/>",
            "y = 0.2143x2 + 0.6143x + 1.6",
            "0.9006",
            2.428571428571,
            10.028571428571,
        ),
        (
            "exp",
            "",
            "y = 1.6612e0.3689x",
            "0.8985",
            2.40224886796,
            10.50762281761,
        ),
        (
            "log",
            "",
            "y = 4.5048ln(x) + 1.4867",
            "0.8035",
            1.4866551307,
            8.7367761029,
        ),
        (
            "power",
            "",
            "y = 2.0659x0.9281",
            "0.8814",
            2.065873255,
            9.200763078,
        ),
    ] {
        let p = read(&trend(kind, &format!("{option}<c:dispEq/><c:dispRSqr/>")));
        let t = label_text(&p);
        assert!(
            t.contains(equation) && t.contains(&format!("R² = {score}")),
            "{kind}: {t}"
        );
        let m = marks(&p);
        assert_eq!(m.len(), 1);
        let d = data(m[0]);
        near(d[0][0], 1.);
        near(d.last().unwrap()[0], 5.);
        assert!((d[0][1] - start).abs() < 0.002, "{kind} start: {:?}", d[0]);
        assert!(
            (d.last().unwrap()[1] - end).abs() < 0.002,
            "{kind} end: {:?}",
            d.last()
        );
    }
    let p = read(&trend(
        "movingAvg",
        "<c:period val=\"2\"/><c:dispEq/><c:dispRSqr/>",
    ));
    assert!(label_text(&p).is_empty());
    assert_eq!(data(marks(&p)[0]).len(), 4);
    for (actual, expected) in
        data(marks(&p)[0])
            .iter()
            .zip([[2., 3.5], [3., 4.5], [4., 6.], [5., 9.]])
    {
        near(actual[0], expected[0]);
        near(actual[1], expected[1]);
    }
}

#[test]
fn fixed_intercepts_match_native_regression_and_r_squared_rules() {
    for (kind, option, equation, score) in [
        (
            "linear",
            "<c:intercept val=\"0\"/>",
            "y = 1.9273x",
            "0.9775",
        ),
        (
            "linear",
            "<c:intercept val=\"3\"/>",
            "y = 1.1091x + 3",
            "0.8848",
        ),
        (
            "poly",
            "<c:order val=\"2\"/><c:intercept val=\"3\"/>",
            "y = 0.3665x2 - 0.3901x + 3",
            "0.8911",
        ),
        ("exp", "<c:intercept val=\"2\"/>", "y = 2e0.3183x", "0.901"),
    ] {
        let p = read(&trend(kind, &format!("{option}<c:dispEq/><c:dispRSqr/>")));
        let t = label_text(&p);
        assert!(
            t.contains(equation) && t.contains(&format!("R² = {score}")),
            "{kind}: {t}"
        );
    }
}

#[test]
fn missing_points_preserve_window_positions_and_blank_policy() {
    let xs = [Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)];
    let ys = [Some(2.), None, Some(4.), Some(8.), Some(10.)];
    for (settings, equation) in [
        ("", "y = 2.0571x - 0.6857"),
        ("<c:dispBlanksAs val=\"zero\"/>", "y = 2.4x - 2.4"),
    ] {
        let p = read_xy(
            &xs,
            &ys,
            &trend("linear", "<c:dispEq/>"),
            &axes(true),
            settings,
        );
        supported(&p);
        assert_eq!(label_text(&p), equation);
    }
    let p = read_xy(
        &xs,
        &ys,
        &trend("movingAvg", "<c:period val=\"2\"/>"),
        &axes(true),
        "",
    );
    supported(&p);
    for (actual, expected) in
        data(marks(&p)[0])
            .iter()
            .zip([[2., 2.], [3., 4.], [4., 6.], [5., 9.]])
    {
        near(actual[0], expected[0]);
        near(actual[1], expected[1]);
    }
    let p = read_xy(
        &[Some(4.), Some(1.), Some(5.), Some(2.), Some(3.)],
        &[Some(8.), Some(2.), Some(10.), Some(5.), Some(4.)],
        &trend("movingAvg", "<c:period val=\"2\"/>"),
        &axes(true),
        "",
    );
    for (actual, expected) in
        data(marks(&p)[0])
            .iter()
            .zip([[1., 5.], [5., 6.], [2., 7.5], [3., 4.5]])
    {
        near(actual[0], expected[0]);
        near(actual[1], expected[1]);
    }
}

#[test]
fn forecasts_extend_category_space_and_rotate_with_horizontal_bars() {
    for horizontal in [false, true] {
        for reversed in [false, true] {
            let kind = if horizontal { "barChart" } else { "lineChart" };
            let options = if horizontal {
                "<c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>"
            } else {
                ""
            };
            let t = trend(
                "linear",
                "<c:forward val=\"1.5\"/><c:backward val=\"0.5\"/>",
            );
            let ax = axes(false).replacen(
                "<c:scaling>",
                &format!(
                    "<c:scaling><c:orientation val=\"{}\"/>",
                    if reversed { "maxMin" } else { "minMax" }
                ),
                1,
            );
            let p = pptx::read(&deck(
                &format!(
                    "<c:{kind}>{options}{}{IDS}</c:{kind}>",
                    series(&[], &Y, &t, false)
                ),
                &ax,
                "",
            ))
            .unwrap();
            supported(&p);
            let pts = points(marks(&p)[0]);
            let [a, b] = [pts[0], *pts.last().unwrap()];
            let index = usize::from(horizontal);
            near(
                a[index],
                if horizontal {
                    if reversed { 380. } else { 80. }
                } else if reversed {
                    590.
                } else {
                    110.
                },
            );
            near(
                b[index],
                if horizontal {
                    if reversed { 80. } else { 380. }
                } else if reversed {
                    110.
                } else {
                    590.
                },
            );
        }
    }
}

#[test]
fn forecasts_expand_shared_auto_axes_and_respect_explicit_limits() {
    let t = trend("linear", "<c:forward val=\"2\"/><c:backward val=\"1\"/>");
    let p = read(&t);
    let d = data(marks(&p)[0]);
    near(d[0][0], 0.);
    near(d.last().unwrap()[0], 7.);
    let cropped = axes(true).replace("<c:max val=\"14\"/>", "<c:max val=\"6\"/>");
    let p = read_xy(
        &[Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)],
        &Y,
        &t,
        &cropped,
        "",
    );
    let m = marks(&p);
    near(m[0].bounds.y, 80.);
    let auto = axes(true)
        .replace("<c:min val=\"0\"/>", "")
        .replace("<c:max val=\"7\"/>", "")
        .replace("<c:max val=\"14\"/>", "")
        .replace("<c:delete/>", "");
    let p = read_xy(
        &[Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)],
        &Y,
        &t,
        &auto,
        "",
    );
    supported(&p);
    let values = label_text(&p);
    assert!(values.contains("15"), "{values}");
}

#[test]
fn log_axes_and_reversed_axes_transform_predictions_before_clipping() {
    let mut axis = axes(true).replace(
        "<c:min val=\"0\"/>",
        "<c:min val=\"1\"/><c:logBase val=\"10\"/>",
    );
    axis = axis.replace("<c:scaling>", "<c:scaling><c:orientation val=\"maxMin\"/>");
    let p = read_xy(
        &[Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)],
        &Y,
        &trend("linear", "<c:backward val=\"2\"/>"),
        &axis,
        "",
    );
    supported(&p);
    for s in marks(&p) {
        for [x, y] in points(s) {
            assert!((110. - 1e-8..=590. + 1e-8).contains(&x));
            assert!((80. - 1e-8..=380. + 1e-8).contains(&y));
        }
    }
    assert!(!marks(&p).is_empty());
}

#[test]
fn equations_use_superscript_runs_and_survive_editable_roundtrip() {
    let p = read(&trend(
        "poly",
        "<c:order val=\"2\"/><c:dispEq/><c:dispRSqr/>",
    ));
    let run = elements(&p)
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
        .find(|r| r.text == "2")
        .unwrap();
    assert!(run.style.baseline > 0.);
    assert!(run.style.size < 10.);
    let (back, _) = compile_import(&p);
    let again = pptx::read(&pptx::write(&back).unwrap()).unwrap();
    assert_eq!(marks(&again).len(), 1);
    assert!(text(&again).contains("0.9006"));
    assert!(
        !elements(&again)
            .iter()
            .any(|e| matches!(e, Element::Picture { .. } | Element::Drawing { .. }))
    );
}

#[test]
fn custom_text_styling_label_box_and_manual_position_are_editable() {
    let label = "<c:trendlineLbl><c:layout><c:manualLayout><c:xMode val=\"edge\"/><c:yMode val=\"edge\"/><c:x val=\"0.2\"/><c:y val=\"0.1\"/></c:manualLayout></c:layout><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz=\"1600\" b=\"1\"/><a:t>Custom trend</a:t></a:r></a:p></c:rich></c:tx><c:spPr><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln></c:spPr></c:trendlineLbl>";
    let p = read(&trend(
        "linear",
        &format!("<c:dispEq/><c:dispRSqr/>{label}"),
    ));
    assert_eq!(label_text(&p), "Custom trend");
    let t = elements(&p)
        .into_iter()
        .find_map(|e| {
            if let Element::Text(t) = e {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    near(t.bounds.x, 170.);
    near(t.bounds.y, 80.);
    near(t.paragraphs[0].runs[0].style.size, 16.);
    assert!(t.paragraphs[0].runs[0].style.bold);
    assert!(
        elements(&p).iter().any(
            |e| matches!(e,Element::Shape(s) if s.fill==Some(Brush::Solid{color:[0,255,0,255]}))
        )
    );
}

#[test]
fn no_fill_keeps_label_and_number_format_does_not_change_the_curve() {
    let options = "<c:dispEq/><c:dispRSqr/><c:trendlineLbl><c:numFmt formatCode=\"0.00\" sourceLinked=\"0\"/></c:trendlineLbl>";
    let t = trend("linear", options);
    let p = read(&t);
    assert_eq!(label_text(&p), "y = 1.90x + 0.10\nR² = 0.88");
    let scientific = read(&t.replace("0.00", "0.00E+00"));
    assert_eq!(
        label_text(&scientific),
        "y = 1.90E+00x + 1.00E-01\nR² = 8.85E-01"
    );
    let p = read(&t.replace(
        "<a:solidFill><a:srgbClr val=\"FF00FF\"/></a:solidFill>",
        "<a:noFill/>",
    ));
    assert!(marks(&p).is_empty());
    assert_eq!(label_text(&p), "y = 1.90x + 0.10\nR² = 0.88");
    assert!(
        label_text(&read(&trend(
            "linear",
            "<c:dispEq val=\"0\"/><c:dispRSqr val=\"false\"/>"
        )))
        .is_empty()
    );
}

#[test]
fn multiple_trendlines_add_named_legend_keys_and_respect_deleted_entries() {
    let t = trend("linear", "").replace(
        "<c:trendline>",
        "<c:trendline><c:name>Forecast_x0020_A</c:name>",
    );
    let trends = format!("{t}{}", trend("poly", "<c:order val=\"2\"/>"));
    let p = read_xy(
        &[Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)],
        &Y,
        &trends,
        &axes(true),
        "<c:legend><c:legendPos val=\"b\"/><c:legendEntry><c:idx val=\"1\"/><c:delete/></c:legendEntry></c:legend>",
    );
    supported(&p);
    let t = label_text(&p);
    assert!(t.contains("Polynomial (Data)"));
    assert!(!t.contains("Forecast A"));
    assert_eq!(marks(&p).len(), 3); // Two curves and one surviving line key.
}

#[test]
fn invalid_regression_is_diagnosed_without_dropping_the_chart_or_other_trends() {
    for bad in [
        trend("poly", "<c:order val=\"7\"/>"),
        trend("poly", "<c:order val=\"6\"/>"),
        trend("movingAvg", "<c:period val=\"5\"/>"),
        trend("linear", "<c:forward val=\"-1\"/>"),
        trend("linear", "<c:forward val=\"INF\"/>"),
        trend("exp", "<c:intercept val=\"0\"/>"),
        trend("exp", "<c:forward val=\"2000\"/>"),
        trend("unknown", ""),
    ] {
        let p = read_xy(
            &[Some(1.), Some(2.), Some(3.), Some(4.), Some(5.)],
            &Y,
            &format!("{bad}{}", trend("linear", "")),
            &axes(true),
            "",
        );
        assert_eq!(marks(&p).len(), 1);
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_chart" && d.message.contains("Trendline:")),
            "{:?}",
            p.diagnostics
        );
    }
    for (kind, xs, ys) in [
        ("linear", vec![Some(1.), Some(1.)], vec![Some(2.), Some(3.)]),
        ("linear", vec![Some(1.)], vec![Some(2.)]),
        ("exp", vec![Some(1.), Some(2.)], vec![Some(2.), Some(0.)]),
        ("log", vec![Some(-1.), Some(2.)], vec![Some(2.), Some(3.)]),
    ] {
        let p = read_xy(&xs, &ys, &trend(kind, "<c:dispEq/>"), &axes(true), "");
        assert!(marks(&p).is_empty());
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_chart")
        );
    }
}

#[test]
fn centered_sixth_order_regression_handles_large_offsets() {
    let xs: Vec<_> = (0..9).map(|i| Some(1e8 + i as f64)).collect();
    let ys: Vec<_> = (0..9)
        .map(|i| {
            let x = i as f64 / 8.;
            Some(2. + 8. * x.powi(6))
        })
        .collect();
    let axis = axes(true)
        .replace("<c:min val=\"0\"/>", "<c:min val=\"100000000\"/>")
        .replacen("<c:max val=\"7\"/>", "<c:max val=\"100000008\"/>", 1)
        .replace(
            "<c:min val=\"100000000\"/><c:max val=\"14\"/>",
            "<c:min val=\"0\"/><c:max val=\"14\"/>",
        );
    let p = read_xy(&xs, &ys, &trend("poly", "<c:order val=\"6\"/>"), &axis, "");
    supported(&p);
    let m = marks(&p);
    assert_eq!(m.len(), 1);
    for [x, y] in points(m[0]) {
        let t = (x - 110.) / 480.;
        near((380. - y) / 300. * 14., 2. + 8. * t.powi(6));
    }
}

#[test]
fn custom_rich_text_has_office_defaults_and_independent_run_styles() {
    let p = read(&trend(
        "linear",
        "<c:dispEq/><c:trendlineLbl><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr b=\"1\"/><a:t>Bold</a:t></a:r><a:r><a:t> normal</a:t></a:r></a:p></c:rich></c:tx></c:trendlineLbl>",
    ));
    let runs: Vec<_> = elements(&p)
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
        .collect();
    assert_eq!(runs.len(), 2);
    near(runs[0].style.size, 18.);
    near(runs[1].style.size, 18.);
    assert!(runs[0].style.bold);
    assert!(!runs[1].style.bold);
    assert_eq!(runs[1].style.color, [0, 0, 0, 255]);
}

#[test]
fn forecast_label_offsets_stay_inside_the_chart() {
    for (mode, x, y) in [
        ("factor", 0.15, 0.05),
        ("edge", 0.99, 1.),
        ("factor", -1., -1.),
        ("edge", 2., 2.),
    ] {
        let p = read(&trend(
            "linear",
            &format!(
                "<c:forward val=\"1.5\"/><c:dispEq/><c:dispRSqr/><c:trendlineLbl><c:layout><c:manualLayout><c:xMode val=\"{mode}\"/><c:yMode val=\"{mode}\"/><c:x val=\"{x}\"/><c:y val=\"{y}\"/></c:manualLayout></c:layout></c:trendlineLbl>"
            ),
        ));
        for e in elements(&p) {
            if let Element::Text(t) = e {
                assert!(
                    t.bounds.x >= 50.
                        && t.bounds.right() <= 650.
                        && t.bounds.y >= 40.
                        && t.bounds.bottom() <= 440.,
                    "{:?}",
                    t.bounds
                );
            }
        }
    }
}

#[test]
fn trendline_style_and_unsupported_domains_keep_explicit_diagnostics() {
    let p = read(&trend("linear", "").replace("</a:ln>", "<a:prstDash val=\"dash\"/></a:ln>"));
    let line = marks(&p)[0].stroke.as_ref().unwrap();
    near(line.width, 2.);
    assert!(!line.dash.is_empty());
    let p=read(&trend("linear","").replace("<c:spPr><a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"FF00FF\"/></a:solidFill></a:ln></c:spPr>",""));
    assert!(elements(&p).iter().any(
        |e| matches!(e,Element::Shape(s) if s.stroke.as_ref().is_some_and(|s|!s.dash.is_empty()))
    ));
    let series = series(
        &[
            Some(45000.),
            Some(45001.),
            Some(45002.),
            Some(45003.),
            Some(45004.),
        ],
        &Y,
        &trend("linear", ""),
        false,
    );
    for group in ["stacked", "percentStacked"] {
        let p = pptx::read(&deck(
            &format!("<c:lineChart><c:grouping val=\"{group}\"/>{series}{IDS}</c:lineChart>"),
            &axes(false),
            "",
        ))
        .unwrap();
        assert!(
            p.diagnostics
                .iter()
                .any(|d| d.code == "unsupported_pptx_chart" && d.message.contains("Trendline:"))
        );
    }
}

#[path = "trendlines/dates.rs"]
mod dates;
