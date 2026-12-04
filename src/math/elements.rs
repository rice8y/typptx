//! Dispatch evaluated Typst elements into Office Math expressions.
use super::{
    AccentElem, AttachElem, BinomElem, CasesElem, Content, EquationElem, FracElem, FracStyle,
    HElem, M, MatElem, MathStyle, OpElem, Result, SequenceElem, Spacing, StyleChain, StyledElem,
    TextElem, VecElem, anyhow, attachments, bail, convert_inner, convert_sequence, decorations,
    ensure, layout, left_right, matrix, operator, optional, required, styled_text, text,
};

pub(super) fn convert_element(
    layout: &layout::Layout,
    c: &Content,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    if let Some(styled) = c.to_packed::<StyledElem>() {
        let inner = styles.chain(&styled.styles);
        let mut body = convert_inner(layout, &styled.child, inner, block)?;
        if inner.get_ref(TextElem::fill) != styles.get_ref(TextElem::fill) {
            body = M::Styled {
                body: Box::new(body),
                style: MathStyle {
                    fill: Some(crate::graphics::brush(inner.get_ref(TextElem::fill))?),
                    ..Default::default()
                },
            };
        }
        let before = styles.resolve(TextElem::size).to_pt();
        let after = inner.resolve(TextElem::size).to_pt();
        let offset = (styles.resolve(TextElem::baseline).to_pt()
            - inner.resolve(TextElem::baseline).to_pt())
            / before;
        if (before - after).abs() > 1e-6 || offset.abs() > 1e-6 {
            body = M::Sized {
                body: Box::new(body),
                scale: after / before,
                offset,
            };
        }
        return Ok(body);
    }
    if let Some(eq) = c.to_packed::<EquationElem>() {
        return convert_inner(layout, &eq.body, styles, eq.block.get(styles));
    }
    if let Some(sequence) = c.to_packed::<SequenceElem>() {
        return convert_sequence(layout, sequence, styles, block);
    }
    if let Some(matrix) = c.to_packed::<MatElem>() {
        return matrix::matrix(layout, matrix, styles, block);
    }
    if let Some(vector) = c.to_packed::<VecElem>() {
        return matrix::vector(layout, vector, styles, block);
    }
    if let Some(cases) = c.to_packed::<CasesElem>() {
        return matrix::cases(layout, cases, styles, block);
    }
    if let Some(accent) = c.to_packed::<AccentElem>() {
        return Ok(M::Accent {
            character: accent.accent.0.to_string(),
            body: Box::new(convert_inner(layout, &accent.base, styles, block)?),
        });
    }
    if let Some(binom) = c.to_packed::<BinomElem>() {
        let mut lower = Vec::new();
        for item in &binom.lower {
            if !lower.is_empty() {
                lower.push(M::Text(",".into()));
            }
            lower.push(convert_inner(layout, item, styles, block)?);
        }
        return Ok(M::Delimiter {
            min_size: None,
            open: "(".into(),
            close: ")".into(),
            body: Box::new(M::Fraction {
                numerator: Box::new(convert_inner(layout, &binom.upper, styles, block)?),
                denominator: Box::new(M::Sequence(lower)),
                format: "noBar".into(),
            }),
        });
    }
    if let Some(frac) = c.to_packed::<FracElem>() {
        let format = match frac.style.get(styles) {
            FracStyle::Vertical => "bar",
            FracStyle::Skewed => "skw",
            FracStyle::Horizontal => "lin",
        };
        let part = |c: &Content, parentheses: bool| -> Result<Box<M>> {
            let body = convert_inner(layout, c, styles, block)?;
            Ok(Box::new(if format == "lin" && parentheses {
                M::Delimiter {
                    min_size: None,
                    open: "(".into(),
                    close: ")".into(),
                    body: Box::new(body),
                }
            } else {
                body
            }))
        };
        return Ok(M::Fraction {
            numerator: part(&frac.num, frac.num_deparenthesized.get(styles))?,
            denominator: part(&frac.denom, frac.denom_deparenthesized.get(styles))?,
            format: format.into(),
        });
    }
    if let Some((character, limits)) = operator(c, styles, block) {
        return Ok(M::Operator {
            character,
            sub: None,
            sup: None,
            limits,
        });
    }
    Ok(match c.elem().name() {
        "text" | "symbol" => {
            let text = text(c).ok_or_else(|| anyhow!("unresolved math text"))?;
            let normal = text.chars().count() > 1;
            styled_text(text, styles, normal)?
        }
        "space" => M::Text(" ".into()),
        "h" => {
            let spacing = c.to_packed::<HElem>().unwrap();
            let Spacing::Rel(amount) = spacing.amount else {
                bail!("fractional math spacing is not supported")
            };
            ensure!(
                amount.rel.get() == 0.0,
                "relative math spacing is not supported"
            );
            let size = styles.resolve(TextElem::size);
            let em = amount.abs.at(size).to_pt() / size.to_pt();
            ensure!(
                (0.0..=32.0).contains(&em),
                "negative or excessive math spacing is not supported"
            );
            // Office Math has no arbitrary kern. Use standard Unicode math
            // spaces, quantized to one sixth of an em.
            let sixths = (em * 6.0).round() as usize;
            M::Text(format!(
                "{}{}",
                "\u{2003}".repeat(sixths / 6),
                "\u{2006}".repeat(sixths % 6)
            ))
        }
        "align-point" => M::AlignPoint,
        "hide" => M::Phantom {
            body: Box::new(required(layout, c, "body", styles, block)?),
        },
        "tag" | "metadata" | "counter-update" | "linebreak" => M::Sequence(vec![]),
        "class" => required(layout, c, "body", styles, block)?,
        "op" => {
            let op = c.to_packed::<OpElem>().unwrap();
            styled_text(op.text.plain_text().to_string(), styles, true)?
        }
        "limits" | "scripts" => required(layout, c, "body", styles, block)?,
        "attach" => attachments(layout, c.to_packed::<AttachElem>().unwrap(), styles, block)?,
        "underline" | "overline" => M::Bar {
            body: Box::new(required(layout, c, "body", styles, block)?),
            top: c.elem().name() == "overline",
        },
        "underbrace" | "overbrace" | "underbracket" | "overbracket" | "underparen"
        | "overparen" | "overshell" => decorations::group(layout, c, styles, block)?,
        "cancel" => decorations::cancel(layout, c, styles, block)?,
        "root" => M::Root {
            body: Box::new(required(layout, c, "radicand", styles, block)?),
            index: optional(layout, c, "index", styles, block)?,
        },
        "lr" => left_right(layout, c, styles, block)?,
        // Without a surrounding lr(), Typst leaves the glyph at its own size.
        "mid" => required(layout, c, "body", styles, block)?,
        "primes" => {
            let count = c
                .field_by_name("count")
                .ok()
                .and_then(|v| v.cast::<usize>().ok())
                .unwrap_or(1);
            M::Text("′".repeat(count))
        }
        other => bail!("unsupported native math element {other}"),
    })
}
