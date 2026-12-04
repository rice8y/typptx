//! Operator limits and corner attachments.
use super::{
    AttachElem, Content, EquationElem, LimitsElem, M, OpElem, Result, StyleChain, StyledElem,
    convert_inner, field, layout, text,
};

pub(super) fn uses_limits(c: &Content, styles: StyleChain, block: bool) -> bool {
    if let Some(styled) = c.to_packed::<StyledElem>() {
        return uses_limits(&styled.child, styles.chain(&styled.styles), block);
    }
    if let Some(eq) = c.to_packed::<EquationElem>() {
        return uses_limits(&eq.body, styles, block);
    }
    if let Some(limits) = c.to_packed::<LimitsElem>() {
        return block || limits.inline.get(styles);
    }
    if c.elem().name() == "scripts" {
        return false;
    }
    if let Some(op) = c.to_packed::<OpElem>() {
        return block && op.limits.get(styles);
    }
    if let Some((_, limits)) = operator(c, styles, block) {
        return limits;
    }
    text(c).is_some_and(|t| {
        t.chars().count() == 1
            && typst::math::Limits::for_char(t.chars().next().unwrap()).active(styles)
    })
}

pub(super) fn attachments(
    layout: &layout::Layout,
    c: &typst::foundations::Packed<AttachElem>,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    let convert = |c: Option<Content>| {
        c.as_ref()
            .map(|c| convert_inner(layout, c, styles, block).map(Box::new))
            .transpose()
    };
    let mut top = convert(c.t.get_cloned(styles))?;
    let mut bottom = convert(c.b.get_cloned(styles))?;
    let left_top = convert(c.tl.get_cloned(styles))?;
    let left_bottom = convert(c.bl.get_cloned(styles))?;
    let mut right_top = convert(c.tr.get_cloned(styles))?;
    let mut right_bottom = convert(c.br.get_cloned(styles))?;
    let limits = uses_limits(&c.base, styles, block);
    if !limits {
        if right_top.is_none() {
            right_top = top.take();
        }
        if right_bottom.is_none() {
            right_bottom = bottom.take();
        }
    }
    // Explicit corner attachments coexist with centered top/bottom limits.
    let mut base = if let Some((character, _)) = operator(&c.base, styles, block) {
        M::Operator {
            character,
            sub: bottom,
            sup: top,
            limits: true,
        }
    } else {
        let base = convert_inner(layout, &c.base, styles, block)?;
        if top.is_some() || bottom.is_some() {
            M::Limits {
                base: Box::new(base),
                sub: bottom,
                sup: top,
            }
        } else {
            base
        }
    };
    if left_top.is_some() || left_bottom.is_some() {
        base = M::PreScripts {
            base: Box::new(base),
            sub: left_bottom,
            sup: left_top,
        };
    }
    if right_top.is_some() || right_bottom.is_some() {
        // Keep native n-ary side limits when no other attachments intervene.
        if let M::Operator {
            sub: None,
            sup: None,
            ..
        } = &base
            && let M::Operator { character, .. } = base
        {
            base = M::Operator {
                character,
                sub: right_bottom,
                sup: right_top,
                limits: false,
            };
        } else {
            base = M::Scripts {
                base: Box::new(base),
                sub: right_bottom,
                sup: right_top,
            };
        }
    }
    Ok(base)
}

pub(super) fn operator(c: &Content, styles: StyleChain, block: bool) -> Option<(String, bool)> {
    if let Some(s) = c.to_packed::<StyledElem>() {
        return operator(&s.child, styles.chain(&s.styles), block);
    }
    if let Some(limits) = c.to_packed::<LimitsElem>() {
        return operator(&limits.body, styles, block)
            .map(|(c, _)| (c, block || limits.inline.get(styles)));
    }
    if c.elem().name() == "scripts" {
        return operator(&field(c, "body")?, styles, block).map(|(c, _)| (c, false));
    }
    let text = text(c)?;
    let character = text.chars().next()?;
    if text.chars().count() != 1
        || !matches!(
            character,
            '∑' | '∏'
                | '∐'
                | '∫'
                | '∬'
                | '∭'
                | '∮'
                | '∯'
                | '∰'
                | '⋀'
                | '⋁'
                | '⋂'
                | '⋃'
                | '⨀'
                | '⨁'
                | '⨂'
        )
    {
        return None;
    }
    Some((
        text,
        block && !matches!(character, '∫' | '∬' | '∭' | '∮' | '∯' | '∰'),
    ))
}
