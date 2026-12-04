//! Structured Office Math. SDK types enforce element ordering and choices.
use super::drawing::enumeration;
use super::{
    Brush, MathBreakTarget, MathExpr, MathJustification, MathSettings, MathSize, MathStyle, Result,
    Run, a, centipt, p,
};
use ooxmlsdk::schemas::m;
type Node = m::OfficeMathChoice;

pub(super) const SETTINGS_URI: &str = "{4599F94E-CEE6-441E-89CC-EB005ECD8F06}";

pub(super) fn document_properties(settings: MathSettings) -> Result<p::PresentationProperties> {
    use ooxmlsdk::sdk::SdkType;

    let properties = m::MathProperties {
        xmlns: vec![ooxmlsdk::common::XmlNamespace::known(
            ooxmlsdk::namespaces::XmlKnownNamespace::M,
        )],
        break_binary: Some(m::BreakBinary {
            val: Some(enumeration(settings.break_binary.as_str())),
        }),
        break_binary_subtraction: Some(m::BreakBinarySubtraction {
            val: enumeration(settings.break_subtraction.as_str()),
        }),
        ..Default::default()
    };
    // The SDK models a14:m only in paragraphs. MS-PPTX 2.2.8 also allows
    // mathPr here, so only this outer wrapper uses the extension's XML slot.
    let xml = format!(
        "<a14:m xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\">{}</a14:m>",
        properties.to_xml()?
    );
    let extension = p::PresentationPropertiesExtension {
        uri: SETTINGS_URI.into(),
        presentation_properties_extension_choice: Some(
            p::PresentationPropertiesExtensionChoice::XmlAny(xml.into_bytes().into_boxed_slice()),
        ),
    };
    let extensions = p::PresentationPropertiesExtensionList {
        presentation_properties_extension: vec![extension],
    };
    Ok(p::PresentationProperties {
        xmlns: super::namespaces(),
        presentation_properties_extension_list: Some(extensions),
        ..Default::default()
    })
}

pub(super) fn paragraph(
    expression: &MathExpr,
    run: &Run,
    justification: MathJustification,
) -> m::Paragraph {
    let equations = match expression {
        MathExpr::Equations(equations) => equations.as_slice(),
        expression => std::slice::from_ref(expression),
    };
    m::Paragraph {
        xmlns: vec![ooxmlsdk::common::XmlNamespace::known(
            ooxmlsdk::namespaces::XmlKnownNamespace::M,
        )],
        paragraph_properties: Some(Box::new(m::ParagraphProperties {
            justification: Some(m::Justification {
                val: enumeration(justification.as_str()),
            }),
        })),
        paragraph_choice: equations
            .iter()
            .map(|expression| m::ParagraphChoice::OfficeMath(equation(expression, run)))
            .collect(),
    }
}

// OMML gives each argument position its own (identical) choice enum.
macro_rules! argument {
    ($fn:ident,$ty:ident,$field:ident,$choice:ident) => {
        fn $fn(nodes: Vec<Node>) -> Box<m::$ty> {
            Box::new(m::$ty {
                $field: nodes
                    .into_iter()
                    .map(|n| match n {
                        Node::Accent(v) => m::$choice::Accent(v),
                        Node::Bar(v) => m::$choice::Bar(v),
                        Node::Box(v) => m::$choice::Box(v),
                        Node::BorderBox(v) => m::$choice::BorderBox(v),
                        Node::Delimiter(v) => m::$choice::Delimiter(v),
                        Node::EquationArray(v) => m::$choice::EquationArray(v),
                        Node::Fraction(v) => m::$choice::Fraction(v),
                        Node::MathFunction(v) => m::$choice::MathFunction(v),
                        Node::GroupChar(v) => m::$choice::GroupChar(v),
                        Node::LimitLower(v) => m::$choice::LimitLower(v),
                        Node::LimitUpper(v) => m::$choice::LimitUpper(v),
                        Node::Matrix(v) => m::$choice::Matrix(v),
                        Node::Nary(v) => m::$choice::Nary(v),
                        Node::Phantom(v) => m::$choice::Phantom(v),
                        Node::Radical(v) => m::$choice::Radical(v),
                        Node::PreSubSuper(v) => m::$choice::PreSubSuper(v),
                        Node::Subscript(v) => m::$choice::Subscript(v),
                        Node::SubSuperscript(v) => m::$choice::SubSuperscript(v),
                        Node::Superscript(v) => m::$choice::Superscript(v),
                        Node::Run(v) => m::$choice::Run(v),
                        _ => unreachable!("typptx only constructs math nodes"),
                    })
                    .collect(),
                ..Default::default()
            })
        }
    };
}
argument!(base, Base, base_choice, BaseChoice);
argument!(numerator, Numerator, numerator_choice, NumeratorChoice);
argument!(
    denominator,
    Denominator,
    denominator_choice,
    DenominatorChoice
);
argument!(sub, SubArgument, sub_argument_choice, SubArgumentChoice);
argument!(
    sup,
    SuperArgument,
    super_argument_choice,
    SuperArgumentChoice
);
argument!(degree, Degree, degree_choice, DegreeChoice);
argument!(limit, Limit, limit_choice, LimitChoice);

pub(super) fn equation(expr: &MathExpr, run: &Run) -> m::OfficeMath {
    m::OfficeMath {
        xmlns: vec![ooxmlsdk::common::XmlNamespace::known(
            ooxmlsdk::namespaces::XmlKnownNamespace::M,
        )],
        office_math_choice: expression(expr, run, &MathStyle::default(), false),
    }
}

fn with_break(
    mut nodes: Vec<Node>,
    align_at: Option<std::num::NonZeroU8>,
    target: MathBreakTarget,
) -> Vec<Node> {
    let manual_break = m::Break {
        align_at: align_at.map(|index| i64::from(index.get())),
        ..Default::default()
    };
    if target == MathBreakTarget::Run
        && let Some(Node::Run(run)) = nodes.first_mut()
    {
        run.math_run_properties
            .get_or_insert_with(Default::default)
            .r#break = Some(manual_break);
        return nodes;
    }
    vec![Node::Box(Box::new(m::Box {
        box_properties: Some(Box::new(m::BoxProperties {
            operator_emulator: Some(m::OperatorEmulator {
                val: Some(enumeration(match target {
                    MathBreakTarget::Box {
                        operator_emulator: false,
                    } => "0",
                    _ => "1",
                })),
            }),
            r#break: Some(manual_break),
            ..Default::default()
        })),
        base: base(nodes),
    }))]
}
fn math_run(run: &Run) -> Run {
    let mut r = run.clone();
    r.style.font = "Cambria Math".into();
    r.style.pitch_family = 0x12;
    r.style.bold = false;
    r.style.italic = false;
    r
}
fn control(run: &Run) -> Box<m::ControlProperties> {
    Box::new(m::ControlProperties {
        control_properties_choice: Some(m::ControlPropertiesChoice::DrawingRunProperties(
            Box::new(super::text::run_properties(&math_run(run), None)),
        )),
    })
}

fn fence_struts(size: MathSize, run: &Run) -> Vec<Node> {
    use crate::math::layout::{STRUT_ASCENT, STRUT_DESCENT};
    // PowerPoint's DrawingML math forbids matrix rSp/rSpRule and has no
    // delimiter height property (MS-ODRAWXML 2.2.5). Preserve a minimum extent
    // with native phantoms; the matrix itself remains freely editable.
    let mut out: Vec<_> = [
        (size.ascent, STRUT_ASCENT, true),
        (size.descent, STRUT_DESCENT, false),
    ]
    .into_iter()
    .map(|(extent, glyph_extent, ascent)| {
        // A sizing run needs only a font and size. In particular, paragraph
        // baseline/script formatting must not alter its mathematical metrics.
        let nodes = vec![Node::Run(Box::new(m::Run {
            math_run_properties: Some(Box::new(m::RunProperties {
                literal: Some(m::Literal {
                    val: Some(enumeration("1")),
                }),
                run_properties_choice: Some(m::RunPropertiesChoice::NormalText(m::NormalText {
                    val: Some(enumeration("1")),
                })),
                ..Default::default()
            })),
            run_choice: vec![
                m::RunChoice::DrawingRunProperties(Box::new(fence_run_properties(
                    run.style.size * extent / glyph_extent,
                ))),
                m::RunChoice::MText(m::Text {
                    xml_content: Some("(".into()),
                    ..Default::default()
                }),
            ],
            ..Default::default()
        }))];
        Node::Phantom(Box::new(m::Phantom {
            phantom_properties: Some(Box::new(m::PhantomProperties {
                show_phantom: Some(m::ShowPhantom {
                    val: Some(enumeration("0")),
                }),
                zero_width: Some(m::ZeroWidth {
                    val: Some(enumeration("1")),
                }),
                zero_ascent: (!ascent).then(|| m::ZeroAscent {
                    val: Some(enumeration("1")),
                }),
                zero_descent: ascent.then(|| m::ZeroDescent {
                    val: Some(enumeration("1")),
                }),
                control_properties: Some(fence_control(run)),
                ..Default::default()
            })),
            base: base(nodes),
        }))
    })
    .collect();
    // Office uses the trailing math run to establish the surrounding font
    // context. Restore it after the larger metric runs, without adding width.
    out.push(Node::Run(Box::new(m::Run {
        math_run_properties: Some(Box::new(m::RunProperties {
            run_properties_choice: Some(m::RunPropertiesChoice::NormalText(m::NormalText {
                val: Some(enumeration("1")),
            })),
            ..Default::default()
        })),
        run_choice: vec![
            m::RunChoice::DrawingRunProperties(Box::new(fence_run_properties(run.style.size))),
            m::RunChoice::MText(m::Text {
                xml_content: Some("\u{200b}".into()),
                ..Default::default()
            }),
        ],
        ..Default::default()
    })));
    out
}

fn fence_run_properties(size: f64) -> a::RunProperties {
    a::RunProperties {
        font_size: Some(centipt(size) as i32),
        latin_font: Some(a::LatinFont {
            typeface: Some("Cambria Math".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn fence_control(run: &Run) -> Box<m::ControlProperties> {
    let mut properties = fence_run_properties(run.style.size);
    // Delimiter controls carry the visible fence color as well as its base
    // size. Keep script/baseline formatting out of the metric helpers.
    properties.run_properties_choice1 =
        super::text::run_properties(&math_run(run), None).run_properties_choice1;
    Box::new(m::ControlProperties {
        control_properties_choice: Some(m::ControlPropertiesChoice::DrawingRunProperties(
            Box::new(properties),
        )),
    })
}
fn expression(expr: &MathExpr, run: &Run, style: &MathStyle, in_array: bool) -> Vec<Node> {
    use MathExpr as M;
    let child = |m: &M| expression(m, run, style, false);
    let invisible = || child(&M::Text("\u{200b}".into()));
    vec![match expr {
        M::Phantom { body } => Node::Phantom(Box::new(m::Phantom {
            phantom_properties: Some(Box::new(m::PhantomProperties {
                show_phantom: Some(m::ShowPhantom {
                    val: Some(enumeration("0")),
                }),
                // Typst hide is a paint modifier: its contents keep their
                // spacing class and metrics in the surrounding equation.
                transparent: Some(m::Transparent {
                    val: Some(enumeration("1")),
                }),
                control_properties: Some(control(run)),
                ..Default::default()
            })),
            base: base(child(body)),
        })),
        M::AlignPoint => {
            if !in_array {
                return vec![];
            }
            // Equation arrays use alternating ampersands for alignment and
            // spacing points. Literal ampersands have m:lit instead.
            let mut nodes = child(&M::Text("&".into()));
            if let Node::Run(r) = &mut nodes[0] {
                r.math_run_properties.as_mut().unwrap().literal = None;
            }
            return nodes;
        }
        M::Styled { body, style } => {
            let mut run = run.clone();
            if let Some(fill) = &style.fill {
                match fill {
                    Brush::Solid { color } => {
                        run.style.color = *color;
                        run.style.fill = None;
                    }
                    fill => run.style.fill = Some(fill.clone()),
                }
            }
            return expression(body, &run, style, in_array);
        }
        M::Sized {
            body,
            scale,
            offset,
        } => {
            let mut r = run.clone();
            r.style.size *= scale;
            r.style.baseline += run.style.size * offset;
            return expression(body, &r, style, in_array);
        }
        M::Cancel {
            body,
            rising,
            falling,
            horizontal,
            vertical,
        } => Node::BorderBox(Box::new(m::BorderBox {
            border_box_properties: Some(Box::new(m::BorderBoxProperties {
                hide_top: Some(m::HideTop {
                    val: Some(enumeration("1")),
                }),
                hide_bottom: Some(m::HideBottom {
                    val: Some(enumeration("1")),
                }),
                hide_left: Some(m::HideLeft {
                    val: Some(enumeration("1")),
                }),
                hide_right: Some(m::HideRight {
                    val: Some(enumeration("1")),
                }),
                strike_bottom_left_to_top_right: rising.then(|| m::StrikeBottomLeftToTopRight {
                    val: Some(enumeration("1")),
                }),
                strike_top_left_to_bottom_right: falling.then(|| m::StrikeTopLeftToBottomRight {
                    val: Some(enumeration("1")),
                }),
                strike_horizontal: horizontal.then(|| m::StrikeHorizontal {
                    val: Some(enumeration("1")),
                }),
                strike_vertical: vertical.then(|| m::StrikeVertical {
                    val: Some(enumeration("1")),
                }),
                control_properties: Some(control(run)),
            })),
            base: base(child(body)),
        })),
        M::Text(t) => {
            let mut r = math_run(run);
            let mut properties = if style.normal {
                r.style.bold = style.bold;
                r.style.italic = style.italic.unwrap_or(false);
                Some(Box::new(m::RunProperties {
                    run_properties_choice: Some(m::RunPropertiesChoice::NormalText(
                        Default::default(),
                    )),
                    ..Default::default()
                }))
            } else if style.variant.is_some() || style.bold || style.italic.is_some() {
                Some(Box::new(m::RunProperties {
                    run_properties_choice: Some(m::RunPropertiesChoice::Sequence(Box::new(
                        m::RunPropertiesChoiceSequence {
                            script: style.variant.as_ref().map(|v| m::Script {
                                val: enumeration(v),
                            }),
                            style: (style.bold || style.italic.is_some()).then(|| {
                                let italic = style
                                    .italic
                                    .unwrap_or_else(|| t.chars().any(char::is_alphabetic));
                                m::Style {
                                    val: enumeration(match (style.bold, italic) {
                                        (true, true) => "bi",
                                        (true, false) => "b",
                                        (false, true) => "i",
                                        _ => "p",
                                    }),
                                }
                            }),
                        },
                    ))),
                    ..Default::default()
                }))
            } else {
                None
            };
            if t.contains('&') {
                properties.get_or_insert_with(Default::default).literal = Some(m::Literal {
                    val: Some(enumeration("1")),
                });
            }
            Node::Run(Box::new(m::Run {
                math_run_properties: properties,
                run_choice: vec![
                    m::RunChoice::DrawingRunProperties(Box::new(super::text::run_properties(
                        &r, None,
                    ))),
                    m::RunChoice::MText(m::Text {
                        space: Some(enumeration("preserve")),
                        xml_content: Some(t.clone()),
                    }),
                ],
                ..Default::default()
            }))
        }
        M::Sequence(seq) => {
            return seq
                .iter()
                .flat_map(|m| expression(m, run, style, in_array))
                .collect();
        }
        M::Break {
            body,
            align_at,
            target,
        } => return with_break(child(body), *align_at, *target),
        M::Rows(rows) | M::Equations(rows) => Node::EquationArray(Box::new(m::EquationArray {
            equation_array_properties: rows
                .last()
                .is_some_and(|r| matches!(r, M::Sized { .. }))
                .then(|| {
                    Box::new(m::EquationArrayProperties {
                        base_justification: Some(m::BaseJustification {
                            val: enumeration("top"),
                        }),
                        ..Default::default()
                    })
                }),
            base: rows
                .iter()
                .map(|r| *base(expression(r, run, style, true)))
                .collect(),
        })),
        M::Fraction {
            numerator: n,
            denominator: d,
            format,
        } => Node::Fraction(Box::new(m::Fraction {
            fraction_properties: Some(Box::new(m::FractionProperties {
                fraction_type: Some(m::FractionType {
                    val: enumeration(format),
                }),
                ..Default::default()
            })),
            numerator: numerator(child(n)),
            denominator: denominator(child(d)),
        })),
        M::PreScripts {
            base: b,
            sub: s,
            sup: t,
        } => Node::PreSubSuper(Box::new(m::PreSubSuper {
            base: base(child(b)),
            sub_argument: sub(s.as_ref().map(|m| child(m)).unwrap_or_else(invisible)),
            super_argument: sup(t.as_ref().map(|m| child(m)).unwrap_or_else(invisible)),
            ..Default::default()
        })),
        M::Scripts {
            base: b,
            sub: s,
            sup: t,
        } => match (s, t) {
            (Some(s), Some(t)) => Node::SubSuperscript(Box::new(m::SubSuperscript {
                base: base(child(b)),
                sub_argument: sub(child(s)),
                super_argument: sup(child(t)),
                ..Default::default()
            })),
            (Some(s), None) => Node::Subscript(Box::new(m::Subscript {
                base: base(child(b)),
                sub_argument: sub(child(s)),
                ..Default::default()
            })),
            (None, Some(t)) => Node::Superscript(Box::new(m::Superscript {
                base: base(child(b)),
                super_argument: sup(child(t)),
                ..Default::default()
            })),
            _ => return child(b),
        },
        M::Bar { body, top } => Node::Bar(Box::new(m::Bar {
            bar_properties: Some(Box::new(m::BarProperties {
                position: Some(m::Position {
                    val: enumeration(if *top { "top" } else { "bot" }),
                }),
                ..Default::default()
            })),
            base: base(child(body)),
        })),
        M::Group {
            body,
            character,
            top,
        } => Node::GroupChar(Box::new(m::GroupChar {
            group_char_properties: Some(Box::new(m::GroupCharProperties {
                accent_char: Some(m::AccentChar {
                    val: character.clone(),
                }),
                position: Some(m::Position {
                    val: enumeration(if *top { "top" } else { "bot" }),
                }),
                vertical_justification: Some(m::VerticalJustification {
                    val: enumeration(if *top { "bot" } else { "top" }),
                }),
                control_properties: Some(control(run)),
            })),
            base: base(child(body)),
        })),
        M::Root { body, index } => Node::Radical(Box::new(m::Radical {
            radical_properties: Some(Box::new(m::RadicalProperties {
                hide_degree: Some(m::HideDegree {
                    val: Some(enumeration(if index.is_none() { "1" } else { "0" })),
                }),
                ..Default::default()
            })),
            degree: degree(index.as_ref().map(|i| child(i)).unwrap_or_default()),
            base: base(child(body)),
        })),
        M::Delimiter {
            open,
            close,
            body,
            min_size,
        } => Node::Delimiter(Box::new(m::Delimiter {
            delimiter_properties: Some(Box::new(m::DelimiterProperties {
                begin_char: Some(m::BeginChar { val: open.clone() }),
                end_char: Some(m::EndChar { val: close.clone() }),
                control_properties: min_size.map(|_| fence_control(run)),
                ..Default::default()
            })),
            base: vec![*base({
                let mut nodes = child(body);
                if let Some(height) = min_size.filter(|s| {
                    s.ascent.is_finite()
                        && s.descent.is_finite()
                        && s.ascent > 0.0
                        && s.descent > 0.0
                }) {
                    nodes.extend(fence_struts(height, run));
                }
                nodes
            })],
        })),
        M::DelimitedParts {
            open,
            close,
            separator,
            parts,
        } => Node::Delimiter(Box::new(m::Delimiter {
            delimiter_properties: Some(Box::new(m::DelimiterProperties {
                begin_char: Some(m::BeginChar { val: open.clone() }),
                end_char: Some(m::EndChar { val: close.clone() }),
                separator_char: Some(m::SeparatorChar {
                    val: separator.clone(),
                }),
                ..Default::default()
            })),
            base: parts.iter().map(|part| *base(child(part))).collect(),
        })),
        M::Matrix {
            rows,
            alignment,
            separators,
        } if !separators.is_empty() => {
            let mut start = 0;
            let mut parts = Vec::new();
            for end in separators
                .iter()
                .copied()
                .chain(std::iter::once(rows[0].len()))
            {
                let mut nodes = child(&M::Matrix {
                    rows: rows.iter().map(|r| r[start..end].to_vec()).collect(),
                    alignment: alignment.clone(),
                    separators: vec![],
                });
                if let Node::Matrix(matrix) = &mut nodes[0] {
                    for (source, row) in rows.iter().zip(&mut matrix.matrix_row) {
                        if source.iter().all(crate::math::uniform_matrix_cell) {
                            continue;
                        }
                        // Every segment receives the same ascent/descent, but
                        // the hidden row contributes no width to any column.
                        row.base[0]
                            .base_choice
                            .push(m::BaseChoice::Phantom(Box::new(m::Phantom {
                                phantom_properties: Some(Box::new(m::PhantomProperties {
                                    show_phantom: Some(m::ShowPhantom {
                                        val: Some(enumeration("0")),
                                    }),
                                    zero_width: Some(m::ZeroWidth {
                                        val: Some(enumeration("1")),
                                    }),
                                    ..Default::default()
                                })),
                                base: base(source.iter().flat_map(child).collect()),
                            })));
                    }
                }
                parts.push(*base(nodes));
                start = end;
            }
            Node::Delimiter(Box::new(m::Delimiter {
                delimiter_properties: Some(Box::new(m::DelimiterProperties {
                    begin_char: Some(m::BeginChar { val: String::new() }),
                    end_char: Some(m::EndChar { val: String::new() }),
                    separator_char: Some(m::SeparatorChar { val: "|".into() }),
                    grow_operators: Some(m::GrowOperators {
                        val: Some(enumeration("1")),
                    }),
                    ..Default::default()
                })),
                base: parts,
            }))
        }
        M::Matrix { rows, .. } => Node::Matrix(Box::new(m::Matrix {
            matrix_properties: Some(Box::new(m::MatrixProperties {
                matrix_columns: Some(m::MatrixColumns {
                    matrix_column: vec![m::MatrixColumn {
                        matrix_column_properties: Some(Box::new(m::MatrixColumnProperties {
                            matrix_column_count: Some(m::MatrixColumnCount {
                                val: rows.iter().map(Vec::len).max().unwrap_or(1) as i64,
                            }),
                            // MS-ODRAWXML 2.2.5 forbids mcJc in DrawingML math.
                            matrix_column_justification: None,
                        })),
                    }],
                }),
                ..Default::default()
            })),
            matrix_row: rows
                .iter()
                .map(|r| m::MatrixRow {
                    base: r.iter().map(|e| *base(child(e))).collect(),
                })
                .collect(),
        })),
        M::Limits {
            base: b,
            sub: s,
            sup: t,
        } => {
            let mut out = child(b);
            if let Some(s) = s {
                out = vec![Node::LimitLower(Box::new(m::LimitLower {
                    base: base(out),
                    limit: limit(child(s)),
                    ..Default::default()
                }))];
            }
            if let Some(t) = t {
                out = vec![Node::LimitUpper(Box::new(m::LimitUpper {
                    base: base(out),
                    limit: limit(child(t)),
                    ..Default::default()
                }))];
            }
            return out;
        }
        M::Operator {
            character,
            sub: s,
            sup: t,
            limits,
        } => Node::Nary(Box::new(m::Nary {
            nary_properties: Some(Box::new(m::NaryProperties {
                accent_char: Some(m::AccentChar {
                    val: character.clone(),
                }),
                limit_location: Some(m::LimitLocation {
                    val: enumeration(if *limits { "undOvr" } else { "subSup" }),
                }),
                hide_sub_argument: Some(m::HideSubArgument {
                    val: Some(enumeration(if s.is_none() { "1" } else { "0" })),
                }),
                hide_super_argument: Some(m::HideSuperArgument {
                    val: Some(enumeration(if t.is_none() { "1" } else { "0" })),
                }),
                control_properties: Some(control(run)),
                ..Default::default()
            })),
            sub_argument: sub(s.as_ref().map(|s| child(s)).unwrap_or_default()),
            super_argument: sup(t.as_ref().map(|s| child(s)).unwrap_or_default()),
            base: base(invisible()),
        })),
        M::Accent { character, body } => Node::Accent(Box::new(m::Accent {
            accent_properties: Some(Box::new(m::AccentProperties {
                accent_char: Some(m::AccentChar {
                    val: character.clone(),
                }),
                ..Default::default()
            })),
            base: base(child(body)),
        })),
    }]
}
