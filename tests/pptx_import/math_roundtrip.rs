use super::*;

fn equations(p: &Presentation) -> Vec<&Run> {
    elements(p)
        .into_iter()
        .filter_map(|e| match e {
            Element::Text(t) => Some(t),
            _ => None,
        })
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs)
        .filter(|r| r.math.is_some())
        .collect()
}

#[test]
fn repeated_math_roundtrips_do_not_accumulate_spaces_or_width() {
    let mut p = compile("$ mat(a,b;c,d) $\n\n$ a #h(1em) b #h(1em/6) c $\n\n$ a &= b \\ c &= d $");
    let original: Vec<_> = equations(&p).iter().map(|r| r.text.clone()).collect();
    let mut widths: Option<Vec<f64>> = None;
    for cycle in 1..=4 {
        p = roundtrip(&p).1;
        let runs = equations(&p);
        assert_eq!(
            runs.iter().map(|r| &r.text).collect::<Vec<_>>(),
            original.iter().collect::<Vec<_>>(),
            "cycle {cycle}"
        );
        let actual: Vec<_> = runs
            .iter()
            .map(|r| r.source_width.unwrap() * r.style.size)
            .collect();
        if let Some(widths) = &widths {
            for (expected, actual) in widths.iter().zip(&actual) {
                assert!(
                    (expected - actual).abs() < 0.05,
                    "cycle {cycle}: {expected}pt became {actual}pt"
                );
            }
        } else {
            // The first import selects the native Office math font. Further
            // conversions must not introduce any additional width changes.
            widths = Some(actual);
        }
    }
}

#[test]
fn empty_sized_fences_keep_their_constraints() {
    let p = compile("$ lr(size: #3em, ()) $\n\n$ lr(size: #3em, ( )) $");
    let (imported, back, _) = roundtrip(&p);
    for deck in [&imported, &back] {
        let runs = equations(deck);
        assert_eq!(runs.len(), 2);
        for run in runs {
            let MathExpr::Delimiter {
                open,
                close,
                min_size,
                ..
            } = run.math.as_ref().unwrap()
            else {
                panic!("empty fence was lost: {:?}", run.math);
            };
            assert_eq!((open.as_str(), close.as_str()), ("(", ")"));
            let size = min_size.unwrap();
            assert!((size.ascent + size.descent - 3.).abs() < 0.002);
        }
    }
}

#[test]
fn colored_inline_matrices_keep_their_own_paint() {
    let p = compile(
        r#"Black #text(fill: blue)[$mat(a,b;c,d)$] black.
        Black #text(fill: red)[$mat(frac(a,b),c;d,e)$] black."#,
    );
    let colors: Vec<_> = equations(&p).iter().map(|r| r.style.color).collect();
    assert_eq!(colors.len(), 2);
    assert!(colors.iter().all(|c| *c != [0, 0, 0, 255]));
    let (imported, back, _) = roundtrip(&p);
    for deck in [&imported, &back] {
        assert_eq!(
            equations(deck)
                .iter()
                .map(|r| r.style.color)
                .collect::<Vec<_>>(),
            colors
        );
    }
}

#[test]
fn legacy_dimension_controls_do_not_hide_the_equations_color() {
    let math = r#"<a14:m xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
        <m:oMath><m:d><m:dPr><m:ctrlPr><a:rPr sz="1800"><a:latin typeface="Cambria Math"/></a:rPr></m:ctrlPr></m:dPr>
        <m:e><m:r><m:rPr><m:sty m:val="i"/></m:rPr><a:rPr sz="1800"><a:solidFill><a:srgbClr val="0074D9"/></a:solidFill></a:rPr><m:t>x</m:t></m:r></m:e></m:d></m:oMath></a14:m>"#;
    let xml = shape("replace").replace("<a:r><a:t>replace</a:t></a:r>", math);
    let p = pptx::read(&fixture(&xml, vec![])).unwrap();
    let runs = equations(&p);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].style.size, 18.);
    assert_eq!(runs[0].style.color, [0, 116, 217, 255]);
}

#[test]
fn middle_delimiters_do_not_consume_ordinary_edge_text() {
    let p = compile(
        r#"$ lr("hello" mid(|) "world") $
        $ lr(a mid(|) b) $
        $ lr(#symbol("(") a mid(|) b) $
        $ lr(a mid(|) b #symbol(")")) $"#,
    );
    let expected = [
        ("", "", "hello", "world"),
        ("", "", "a", "b"),
        ("(", "", "a", "b"),
        ("", ")", "a", "b"),
    ];
    let (imported, back, _) = roundtrip(&p);
    for deck in [&p, &imported, &back] {
        let runs = equations(deck);
        assert_eq!(runs.len(), expected.len());
        for (run, (left, right, first, second)) in runs.iter().zip(expected) {
            let MathExpr::DelimitedParts {
                open,
                close,
                separator,
                parts,
            } = run.math.as_ref().unwrap()
            else {
                panic!("middle delimiter was lost: {:?}", run.math);
            };
            assert_eq!(
                (open.as_str(), close.as_str(), separator.as_str()),
                (left, right, "|")
            );
            assert_eq!(parts.len(), 2);
            assert_eq!(typptx::math::plain(&parts[0]).trim(), first);
            assert_eq!(typptx::math::plain(&parts[1]).trim(), second);
        }
    }
}
