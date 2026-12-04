use super::*;

fn text_block(body: String) -> TextBlock {
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let Element::Text(t) = &p.slides[0].elements[0] else {
        panic!("expected text")
    };
    t.clone()
}

#[test]
fn coordinates_and_insets_accept_explicit_units() {
    for value in [
        "914400", "1in", "2.54cm", "25.4mm", "72pt", "6pc", "6pi", " 914400 ",
    ] {
        let t = text_block(
            shape("Units")
                .replace("x=\"127000\"", &format!("x=\"{value}\""))
                .replace("lIns=\"0\"", &format!("lIns=\"{value}\"")),
        );
        assert!((t.bounds.x - 72.).abs() < 1e-8, "{value}: {:?}", t.bounds);
        assert!((t.inset[3] - 72.).abs() < 1e-8, "{value}: {:?}", t.inset);
    }
    let t = text_block(shape("Negative").replace("x=\"127000\"", "x=\"-1in\""));
    assert_eq!(t.bounds.x, -72.);
}

#[test]
fn custom_path_coordinates_and_radii_accept_explicit_units() {
    let read = |value: &str| {
        let geometry = format!(
            "<a:custGeom><a:pathLst><a:path w=\"914400\" h=\"914400\"><a:moveTo><a:pt x=\"{value}\" y=\"0\"/></a:moveTo><a:arcTo wR=\"{value}\" hR=\"{value}\" stAng=\"0\" swAng=\"5400000\"/><a:lnTo><a:pt x=\"0\" y=\"{value}\"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>"
        );
        let body = shape("")
            .replace("<a:prstGeom prst=\"rect\"/>", &geometry)
            .replace(
                "<a:noFill/>",
                "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>",
            );
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        serde_json::to_value(p).unwrap()
    };
    assert_eq!(read("914400"), read("1in"));
}

#[test]
fn scalar_whitespace_preserves_text_and_paint_values() {
    for space in ["", " &#x9; "] {
        let t = text_block(shape("Whitespace").replace("sz=\"1800\"", &format!(
            "sz=\"{space}2400{space}\" b=\"{space}true{space}\" i=\"{space}1{space}\" baseline=\"{space}25000{space}\""))
            .replace("<a:latin", &format!("<a:solidFill><a:srgbClr val=\"FF0000\"><a:alpha val=\"{space}50000{space}\"/></a:srgbClr></a:solidFill><a:latin")));
        let s = &t.paragraphs[0].runs[0].style;
        assert_eq!(
            (s.size, s.bold, s.italic, s.baseline, s.color),
            (16., true, true, 6., [255, 0, 0, 128])
        );
    }
}

#[test]
fn character_spacing_uses_hundredths_of_a_point_or_explicit_units() {
    for value in ["200", "2pt", " 200 "] {
        let t = text_block(
            shape("Spacing").replace("sz=\"1800\"", &format!("sz=\"1800\" spc=\"{value}\"")),
        );
        assert_eq!(t.paragraphs[0].runs[0].style.letter_spacing, 2., "{value}");
    }
}

#[test]
fn chart_percent_forms_match_integer_percent_forms() {
    for (kind, setting, value) in [
        ("barChart", "gapWidth", 0),
        ("barChart", "gapWidth", 500),
        ("doughnutChart", "holeSize", 10),
        ("doughnutChart", "holeSize", 90),
    ] {
        let import = |suffix: &str| {
            let chart = format!(
                "<c:{kind}>{}<c:{setting} val=\"{value}{suffix}\"/></c:{kind}>",
                chart_series(&[2., 5.])
            );
            serde_json::to_value(preview_elements(
                &pptx::read(&chart_fixture(&chart)).unwrap(),
            ))
            .unwrap()
        };
        assert_eq!(import(""), import("%"), "{kind} {setting}={value}");
    }
}
