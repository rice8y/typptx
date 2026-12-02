use super::{brush, number, quote};
use crate::ir::{MathBreakTarget, MathExpr as M, MathJustification, Run};

pub(super) fn equation(expr: &M, run: &Run) -> String {
    let mut expression = expression(expr);
    if let Some(justification) = run.math_justification {
        expression = format!(
            "#metadata((typptx: \"math-justification\", value: {}))/**/{expression}",
            quote(justification.as_str())
        );
    }
    let equation = if run.math_inline {
        format!("${expression}$")
    } else {
        format!("$ {expression} $")
    };
    let alignment = run
        .math_justification
        .filter(|_| !run.math_inline)
        .map_or_else(String::new, |justification| {
            let alignment = match justification {
                MathJustification::Left => "left",
                MathJustification::Right => "right",
                MathJustification::Center | MathJustification::CenterGroup => "center",
            };
            format!("#show math.equation: set align({alignment});")
        });
    // Equation show rules override ordinary text and alignment wrappers.
    format!(
        "#context [#show math.equation: set text(font: ({}, \"New Computer Modern Math\"));{alignment}{equation}]",
        quote(&run.style.font)
    )
}

fn expression(m: &M) -> String {
    match m {
        M::Rows(rows) => rows_expression(rows),
        M::Equations(rows) => format!(
            "#metadata((typptx: \"math-equations\"))/**/{}",
            rows_expression(rows)
        ),
        _ => nested(m),
    }
}

fn rows_expression(rows: &[M]) -> String {
    rows.iter()
        .map(nested)
        .collect::<Vec<_>>()
        .join("/**/std.linebreak()/**/")
}

fn nested(m: &M) -> String {
    match m {
        M::Text(s) => text(s),
        M::AlignPoint => "&".into(),
        // Separate tokens without inserting SpaceElem content. A generated
        // syntactic space would become a real Office Math space on export.
        M::Sequence(seq) => seq.iter().map(nested).collect::<Vec<_>>().join("/**/"),
        // An inner equation array is one operand, not a break in its parent.
        M::Rows(rows) => format!("lr({})", rows_expression(rows)),
        M::Equations(rows) => rows_expression(rows),
        // Paired markers retain the entire operand after edits. Box breaks stay
        // box properties instead of becoming active run breaks in PowerPoint.
        M::Break {
            body,
            align_at,
            target,
        } => format!(
            "#metadata((typptx: \"math-break\", align-at: {}, box-operator: {}))/**/{}{}/**/#metadata((typptx: \"math-break-end\"))",
            align_at.map_or_else(|| "none".into(), |n| n.to_string()),
            match target {
                MathBreakTarget::Run => "none".into(),
                MathBreakTarget::Box { operator_emulator } => operator_emulator.to_string(),
            },
            if *target == MathBreakTarget::Run {
                "std.linebreak()/**/"
            } else {
                ""
            },
            nested(body)
        ),
        M::Fraction {
            numerator,
            denominator,
            format,
        } => {
            let a = nested(numerator);
            let b = nested(denominator);
            match format.as_str() {
                "noBar" => format!("mat(delim: #none, row-gap: #(0em), {a}; {b})"),
                "lin" => format!("frac({a}, {b}, style: \"horizontal\")"),
                "skw" => format!("frac({a}, {b}, style: \"skewed\")"),
                _ => format!("frac({a}, {b})"),
            }
        }
        M::Scripts { base, sub, sup } => scripts(nested(base), sub, sup),
        M::PreScripts { base, sub, sup } => {
            let mut args = vec![nested(base)];
            if let Some(v) = sub {
                args.push(format!("bl: {}", nested(v)));
            }
            if let Some(v) = sup {
                args.push(format!("tl: {}", nested(v)));
            }
            format!("attach({})", args.join(", "))
        }
        M::Limits { base, sub, sup } => scripts(format!("limits({})", nested(base)), sub, sup),
        M::Root { body, index } => {
            if let Some(i) = index {
                format!("root({}, {})", nested(i), nested(body))
            } else {
                format!("sqrt({})", nested(body))
            }
        }
        M::Bar { body, top } => format!(
            "{}({})",
            if *top { "overline" } else { "underline" },
            nested(body)
        ),
        M::Group {
            body,
            character,
            top,
        } => {
            let name = match (character.as_str(), top) {
                ("⏞" | "⏟", true) => "overbrace",
                ("⏞" | "⏟", false) => "underbrace",
                ("⎴" | "⎵", true) => "overbracket",
                ("⎴" | "⎵", false) => "underbracket",
                ("⏜" | "⏝", true) => "overparen",
                ("⏜" | "⏝", false) => "underparen",
                ("⏠", true) => "overshell",
                _ => "attach",
            };
            if name == "attach" {
                format!(
                    "attach({}, {}: {})",
                    nested(body),
                    if *top { "t" } else { "b" },
                    quote(character)
                )
            } else {
                format!("{name}({})", nested(body))
            }
        }
        M::Delimiter {
            open,
            close,
            body,
            min_size,
        } => {
            if let Some(size) = min_size {
                return format!(
                    "lr(size: #({}em), {}/**/{}/**/{})",
                    number(size.ascent + size.descent),
                    delimiter(open),
                    nested(body),
                    delimiter(close)
                );
            }
            if open == "("
                && close == ")"
                && let M::Fraction {
                    numerator,
                    denominator,
                    format,
                } = body.as_ref()
                && format == "noBar"
            {
                return format!("binom({}, {})", nested(numerator), nested(denominator));
            }
            if let M::Matrix { .. } = body.as_ref() {
                // mat() applies Typst's matrix-specific fence sizing rule;
                // wrapping a delimiter-free matrix in ordinary lr() loses it.
                let pair = [open, close].map(|s| {
                    if s.is_empty() {
                        "none".into()
                    } else {
                        quote(s)
                    }
                });
                return nested(body).replacen(
                    "delim: #none",
                    &format!("delim: #({}, {})", pair[0], pair[1]),
                    1,
                );
            }
            format!(
                "lr({}/**/{}/**/{})",
                delimiter(open),
                nested(body),
                delimiter(close)
            )
        }
        M::DelimitedParts {
            open,
            close,
            separator,
            parts,
        } => format!(
            "lr({}/**/{}/**/{})",
            delimiter(open),
            parts
                .iter()
                .map(nested)
                .collect::<Vec<_>>()
                .join(&format!("/**/mid({})/**/", delimiter(separator))),
            delimiter(close)
        ),
        M::Matrix {
            rows,
            alignment,
            separators,
        } => {
            let align = match alignment.as_str() {
                "left" | "l" => "left",
                "right" | "r" => "right",
                _ => "center",
            };
            let augment = if separators.is_empty() {
                String::new()
            } else {
                format!(
                    "augment: #(vline: ({})), ",
                    separators
                        .iter()
                        .map(|n| format!("{n},"))
                        .collect::<String>()
                )
            };
            format!(
                "mat(delim: #none, align: #{align}, {augment}{})",
                rows.iter()
                    .map(|r| r.iter().map(nested).collect::<Vec<_>>().join(", "))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        }
        M::Styled { body, style } => {
            let mut out = if style.normal {
                if let M::Text(text) = body.as_ref() {
                    quote(text)
                } else {
                    nested(body)
                }
            } else {
                nested(body)
            };
            if style.normal || style.italic == Some(false) {
                out = format!("upright({out})");
            }
            if style.italic == Some(true) {
                out = format!("italic({out})");
            }
            if style.bold {
                out = format!("bold({out})");
            }
            if let Some(v) = &style.variant {
                let func = match v.as_str() {
                    "double-struck" => "bb",
                    "script" => "cal",
                    "fraktur" => "frak",
                    "sans-serif" => "sans",
                    "monospace" => "mono",
                    _ => "serif",
                };
                out = format!("{func}({out})");
            }
            if let Some(fill) = &style.fill {
                out = format!("std.text(fill: #({}), {out})", brush(fill));
            }
            out
        }
        M::Operator {
            character,
            sub,
            sup,
            limits,
        } => scripts(
            if *limits {
                format!("limits({}, inline: #true)", delimiter(character))
            } else {
                format!("scripts({})", delimiter(character))
            },
            sub,
            sup,
        ),
        M::Accent { body, character } => {
            format!("accent({}, {})", nested(body), quote(character))
        }
        // Stay in math syntax. A code-mode call before `;` consumes the
        // matrix row separator as its statement terminator.
        M::Phantom { body } => format!("std.hide({})", nested(body)),
        M::Sized {
            body,
            scale,
            offset,
        } => format!(
            "std.text(size: #({}em), baseline: #({}em), {})",
            number(*scale),
            // Text baseline em units resolve at the new font size, while the
            // IR offset is measured in the enclosing equation's em.
            number(-offset / scale),
            nested(body)
        ),
        M::Cancel {
            body,
            rising,
            falling,
            horizontal,
            vertical,
        } => {
            let mut out = nested(body);
            if *rising || *falling {
                out = format!(
                    "cancel({out}, inverted: #{}, cross: #{})",
                    *falling && !*rising,
                    *rising && *falling
                );
            }
            if *horizontal {
                out = format!("cancel({out}, angle: #(90deg))");
            }
            if *vertical {
                out = format!("cancel({out}, angle: #(0deg))");
            }
            out
        }
    }
}
fn scripts(base: String, sub: &Option<Box<M>>, sup: &Option<Box<M>>) -> String {
    let mut args = vec![base];
    if let Some(v) = sub {
        args.push(format!("b: {}", nested(v)));
    }
    if let Some(v) = sup {
        args.push(format!("t: {}", nested(v)));
    }
    format!("attach({})", args.join(", "))
}
fn text(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric()
                || matches!(
                    c,
                    '+' | '-' | '=' | '<' | '>' | '∑' | '∏' | '∫' | '∞' | '∂' | '∇'
                )
            {
                c.to_string()
            } else {
                // Quoted whitespace keeps its Unicode width, including the
                // em/sixth-em spaces used for explicit Typst h() spacing.
                quote(&c.to_string())
            }
        })
        .collect::<Vec<_>>()
        .join("/**/")
}

// A string literal is a text box in math mode and cannot stretch. Interpolate
// a symbol so lr/mid can size the glyph, while keeping arbitrary input escaped.
fn delimiter(value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    format!("#symbol({})", quote(value))
}
