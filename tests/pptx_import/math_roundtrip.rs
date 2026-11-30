use super::*;
use std::io::Read;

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

fn matrix(m: &MathExpr) -> (&Vec<Vec<MathExpr>>, &Vec<usize>) {
    match m {
        MathExpr::Matrix {
            rows, separators, ..
        } => (rows, separators),
        MathExpr::Delimiter { body, .. } => matrix(body),
        MathExpr::Sequence(items) if items.len() == 1 => matrix(&items[0]),
        _ => panic!("matrix structure was lost: {m:?}"),
    }
}

#[test]
fn augmented_matrices_recover_cells_rules_and_nested_row_heights() {
    let mut p = compile(
        r#"$ mat(mat(a;b),b;c,d, augment: #1) $
        $ mat(frac(a,b),2,sqrt(x);3,mat(1;2),sum_(i=1)^n i;augment:#(vline:(1,2))) $
        $ mat(mat(a,b;c,d;augment:#1),e;f,g;augment:#1) $"#,
    );
    for _ in 0..2 {
        let (imported, back, _) = roundtrip(&p);
        for deck in [&imported, &back] {
            let runs = equations(deck);
            assert_eq!(runs.len(), 3);
            for (run, (columns, rules)) in
                runs.iter()
                    .zip([(2, vec![1]), (3, vec![1, 2]), (2, vec![1])])
            {
                let (rows, separators) = matrix(run.math.as_ref().unwrap());
                assert_eq!(rows.len(), 2);
                assert!(rows.iter().all(|r| r.len() == columns));
                assert_eq!(*separators, rules);
            }
            let (rows, _) = matrix(runs[0].math.as_ref().unwrap());
            let (nested, _) = matrix(&rows[0][0]);
            assert_eq!(nested.len(), 2);
            assert_eq!(typptx::math::plain(&nested[0][0]), "a");
            assert_eq!(typptx::math::plain(&nested[1][0]), "b");
        }
        p = back;
    }
}

fn edit_slide(p: &Presentation, edit: impl FnOnce(String) -> String) -> Presentation {
    let mut input = zip::ZipArchive::new(Cursor::new(pptx::write(p).unwrap())).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut edit = Some(edit);
    for i in 0..input.len() {
        let mut file = input.by_index(i).unwrap();
        let name = file.name().to_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == "ppt/slides/slide1.xml" {
            bytes = edit.take().unwrap()(String::from_utf8(bytes).unwrap()).into_bytes();
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    let imported = pptx::read(&output.finish().unwrap().into_inner()).unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    imported
}

#[test]
fn visible_augmented_matrix_edits_do_not_have_to_update_hidden_row_copies() {
    let p = compile("$ mat(mat(a;b),b;c,d;augment:#1) $");
    let imported = edit_slide(&p, |xml| {
        assert!(xml.contains(">a</m:t>"));
        xml.replacen(">a</m:t>", ">z</m:t>", 1)
    });
    let (back, _) = compile_import(&imported);
    for p in [&imported, &back] {
        let (rows, rules) = matrix(equations(p)[0].math.as_ref().unwrap());
        assert_eq!(rules, &[1]);
        assert_eq!(typptx::math::plain(&rows[0][0]), "(z;b)");
    }
}

#[derive(Debug, Clone, PartialEq)]
struct MathLeaf {
    text: String,
    size: f64,
    baseline: f64,
    color: [u8; 4],
    bold: bool,
    normal: bool,
}

fn leaves(run: &Run) -> Vec<MathLeaf> {
    fn visit(m: &MathExpr, mut style: MathLeaf, out: &mut Vec<MathLeaf>) {
        match m {
            MathExpr::Text(text) => {
                style.text = text.clone();
                out.push(style);
            }
            MathExpr::Sequence(items) | MathExpr::Rows(items) => {
                for m in items {
                    visit(m, style.clone(), out);
                }
            }
            MathExpr::Styled { body, style: local } => {
                if let Some(Brush::Solid { color }) = local.fill {
                    style.color = color;
                }
                if local.fill.is_none() || local.bold || local.normal || local.italic.is_some() {
                    style.bold = local.bold;
                    style.normal = local.normal;
                }
                visit(body, style, out);
            }
            MathExpr::Sized {
                body,
                scale,
                offset,
            } => {
                style.baseline += style.size * offset;
                style.size *= scale;
                visit(body, style, out);
            }
            MathExpr::Delimiter { body, .. } | MathExpr::Group { body, .. } => {
                visit(body, style, out)
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    visit(
        run.math.as_ref().unwrap(),
        MathLeaf {
            text: String::new(),
            size: run.style.size,
            baseline: run.style.baseline,
            color: run.style.color,
            bold: false,
            normal: false,
        },
        &mut out,
    );
    out
}

#[test]
fn underbrace_annotations_stay_inside_their_operand_and_keep_their_size() {
    let p = compile("$ underbrace(a+b,n) + c $");
    let (imported, back, _) = roundtrip(&p);
    for p in [&imported, &back] {
        let run = equations(p)[0];
        assert!(
            !matches!(run.math, Some(MathExpr::Rows(_))),
            "annotation broke its parent equation"
        );
        let ls = leaves(run);
        let n = ls.iter().find(|l| l.text == "n").unwrap();
        let c = ls.iter().find(|l| l.text == "c").unwrap();
        assert!((n.size / c.size - 0.7).abs() < 0.001, "{ls:?}");
        assert!((n.baseline / c.size + 0.16).abs() < 0.001, "{ls:?}");
    }
}

#[test]
fn paren_and_shell_groups_compile_back_to_native_group_characters() {
    let p = compile("$ underparen(a+b) $\n\n$ overparen(c+d) $\n\n$ overshell(x+y) $");
    let (imported, back, _) = roundtrip(&p);
    for p in [&imported, &back] {
        let actual: Vec<_> = equations(p)
            .iter()
            .map(|r| {
                let MathExpr::Group { character, .. } = r.math.as_ref().unwrap() else {
                    panic!("{:?}", r.math);
                };
                character.as_str()
            })
            .collect();
        assert_eq!(actual, ["⏝", "⏜", "⏠"]);
    }
}

#[test]
fn local_equation_size_and_color_survive_in_both_token_orders() {
    let p = compile(
        r#"$ #text(size: 36pt, fill: red)[$a$] + b $
        $ a + #text(size: 36pt, fill: red)[$b$] $"#,
    );
    let (imported, back, _) = roundtrip(&p);
    for p in [&p, &imported, &back] {
        for (r, red) in equations(p).iter().zip(["a", "b"]) {
            for l in leaves(r)
                .iter()
                .filter(|l| ["a", "b", "+"].contains(&l.text.as_str()))
            {
                let colored = l.text == red;
                assert!(
                    (l.size - if colored { 36. } else { 18. }).abs() < 0.01,
                    "{l:?}"
                );
                assert_eq!(
                    l.color,
                    if colored {
                        [255, 65, 54, 255]
                    } else {
                        [0, 0, 0, 255]
                    },
                    "{l:?}"
                );
            }
        }
    }
}

#[test]
fn bold_normal_math_text_keeps_its_word_and_does_not_bolden_neighbors() {
    let p = compile(r#"$ bold("word") + x $"#);
    let (imported, back, _) = roundtrip(&p);
    for p in [&imported, &back] {
        let ls = leaves(equations(p)[0]);
        let word = ls.iter().find(|l| l.text == "word").unwrap();
        assert!(word.bold && word.normal, "{ls:?}");
        assert!(!ls.iter().find(|l| l.text == "x").unwrap().bold);
    }
}

#[test]
fn imported_math_uses_its_declared_font_in_the_compiled_document() {
    use typst::{World, layout::FrameItem};
    use write_fonts::{
        FontBuilder,
        from_obj::ToOwnedTable,
        read::{FontRef, TableProvider},
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deck.typ");
    fs::write(&path, "$x$").unwrap();
    let world = CompilerWorld::new(&path, None, &[], &[]).unwrap();
    let index = world
        .book()
        .select("new computer modern math", Default::default())
        .unwrap();
    let font = world.font(index).unwrap();
    // A unique family distinguishes the requested font from Typst's automatic
    // equation fallback without requiring an Office installation on CI.
    let alias = "Roundtrip Test Math";
    let parsed = FontRef::new(font.data().as_slice()).unwrap();
    let mut names: write_fonts::tables::name::Name = parsed.name().unwrap().to_owned_table();
    for n in &mut names.name_record {
        if [1, 3, 4, 6, 16, 21].contains(&n.name_id.to_u16()) {
            n.string = alias.to_owned().into();
        }
    }
    let mut builder = FontBuilder::new();
    builder.add_table(&names).unwrap();
    builder.copy_missing_tables(parsed);
    let font_dir = dir.path().join("assets/fonts");
    fs::create_dir_all(&font_dir).unwrap();
    fs::write(font_dir.join("custom.otf"), builder.build()).unwrap();

    let mut p = pptx::read(&pptx::write(&compile("$x+y$")).unwrap()).unwrap();
    for e in &mut p.slides[0].elements {
        if let Element::Text(t) = e {
            for r in t.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
                if r.math.is_some() {
                    r.style.font = alias.into();
                }
            }
        }
    }
    let bundle = typst_source::write_with_options(
        &p,
        "assets",
        &typst_source::Options {
            slide_package: typst_source::SlidePackage::Plain,
            layout: typst_source::LayoutMode::Fixed,
        },
    )
    .unwrap();
    for a in &bundle.assets {
        let path = dir.path().join(&a.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &a.bytes).unwrap();
    }
    fs::write(&path, &bundle.source).unwrap();
    let world = CompilerWorld::new(&path, None, &[font_dir], &[]).unwrap();
    let doc = world.compile().unwrap().0;
    fn font_of_x(frame: &typst::layout::Frame) -> Option<String> {
        frame.items().find_map(|(_, item)| match item {
            FrameItem::Text(t) if t.text.contains(['x', '𝑥']) => {
                Some(t.font.info().family.clone())
            }
            FrameItem::Group(g) => font_of_x(&g.frame),
            _ => None,
        })
    }
    assert_eq!(font_of_x(&doc.pages()[0].frame).as_deref(), Some(alias));
}
