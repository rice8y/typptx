//! Grouping glyphs, annotations, and equation cancellations.
use super::{Content, M, Result, StyleChain, bail, convert_inner, ensure, layout, required};

pub(super) fn group(
    layout: &layout::Layout,
    c: &Content,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    let name = c.elem().name();
    macro_rules! annotation {
        ($element:ident) => {
            c.to_packed::<typst::math::$element>()
                .unwrap()
                .annotation
                .get_cloned(styles)
        };
    }
    let (character, annotation) = match name {
        "underbrace" => ('⏟', annotation!(UnderbraceElem)),
        "overbrace" => ('⏞', annotation!(OverbraceElem)),
        "underbracket" => ('⎵', annotation!(UnderbracketElem)),
        "overbracket" => ('⎴', annotation!(OverbracketElem)),
        "underparen" => ('⏝', annotation!(UnderparenElem)),
        "overparen" => ('⏜', annotation!(OverparenElem)),
        "overshell" => ('⏠', annotation!(OvershellElem)),
        _ => unreachable!(),
    };
    let top = name.starts_with("over");
    let body = M::Group {
        body: Box::new(required(layout, c, "body", styles, block)?),
        character: character.into(),
        top,
    };
    Ok(if let Some(annotation) = annotation {
        let annotation = Box::new(convert_inner(layout, &annotation, styles, block)?);
        if top {
            M::Limits {
                base: Box::new(body),
                sub: None,
                sup: Some(annotation),
            }
        } else {
            // Equation-array rows measure their own height. This avoids
            // PowerPoint's overlapping limit below a grouping glyph.
            M::Rows(vec![
                body,
                M::Sized {
                    body: annotation,
                    scale: 0.7,
                    offset: -0.16,
                },
            ])
        }
    } else {
        body
    })
}

pub(super) fn cancel(
    layout: &layout::Layout,
    c: &Content,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    use typst::foundations::Smart;
    use typst::math::{CancelAngle, CancelElem};
    let cancel = c.to_packed::<CancelElem>().unwrap();
    let default_length = typst::layout::Rel::new(
        typst::layout::Ratio::one(),
        typst::layout::Em::new(0.3).into(),
    );
    let default_stroke = typst::visualize::Stroke {
        thickness: Smart::Custom(typst::layout::Em::new(0.05).into()),
        ..Default::default()
    };
    let custom_style = cancel.length.get(styles) != default_length
        || cancel.stroke.get_cloned(styles) != default_stroke;
    let angle = cancel.angle.get_cloned(styles);
    let (horizontal, vertical) = match angle {
        Smart::Auto => (false, false),
        Smart::Custom(CancelAngle::Angle(a)) if a.to_deg().rem_euclid(180.).abs() < 0.001 => {
            (false, true)
        }
        Smart::Custom(CancelAngle::Angle(a))
            if (a.to_deg().rem_euclid(180.) - 90.).abs() < 0.001 =>
        {
            (true, false)
        }
        _ => bail!(
            "custom cancellation angles need layout information from Office; use --math-format svg"
        ),
    };
    ensure!(
        !custom_style,
        "custom cancellation stroke or length needs layout information from Office; source-positioned lines can miss the reflowed equation; use --math-format svg"
    );
    let cross = cancel.cross.get(styles);
    let inverted = cancel.inverted.get(styles);
    Ok(M::Cancel {
        body: Box::new(convert_inner(layout, &cancel.body, styles, block)?),
        rising: !horizontal && !vertical && (!inverted || cross),
        falling: !horizontal && !vertical && (inverted || cross),
        horizontal,
        vertical,
    })
}
