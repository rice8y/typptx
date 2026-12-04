//! Translate evaluated Typst math content to a typed Office Math tree.

use delimiters::{delimited, left_right};
use elements::convert_element;
pub(crate) use plain::uniform_matrix_cell;
pub use plain::{empty, plain};
use scripts::{attachments, operator};
use sequence::convert_sequence;
use style::styled_text;

use crate::ir::{MathExpr as M, MathStyle};
use anyhow::{Result, anyhow, bail, ensure};
use codex::styling::MathVariant;
use typst::foundations::{Content, SequenceElem, StyleChain, StyledElem, Value};
use typst::layout::{HAlignment, HElem, Spacing};
use typst::math::{
    AccentElem, AttachElem, BinomElem, CasesElem, DelimiterPair, EquationElem, FracElem, FracStyle,
    LimitsElem, MatElem, OpElem, VecElem,
};
use typst::text::TextElem;

mod decorations;
mod delimiters;
mod elements;
pub(crate) mod layout;
mod matrix;
pub(crate) mod metadata;
mod plain;
mod scripts;
mod sequence;
mod style;
pub(crate) mod svg;

fn field(c: &Content, name: &str) -> Option<Content> {
    match c.field_by_name(name).ok()? {
        Value::Content(c) => Some(c),
        _ => None,
    }
}

fn required(
    layout: &layout::Layout,
    c: &Content,
    name: &str,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    convert_inner(
        layout,
        &field(c, name).ok_or_else(|| anyhow!("missing math field {name}"))?,
        styles,
        block,
    )
}
fn optional(
    layout: &layout::Layout,
    c: &Content,
    name: &str,
    styles: StyleChain,
    block: bool,
) -> Result<Option<Box<M>>> {
    field(c, name)
        .as_ref()
        .map(|c| convert_inner(layout, c, styles, block))
        .transpose()
        .map(|v| v.map(Box::new))
}
fn text(c: &Content) -> Option<String> {
    match c.field_by_name("text").ok()? {
        Value::Str(t) => Some(t.to_string()),
        _ => None,
    }
}

pub fn convert(c: &Content) -> Result<M> {
    convert_root(&layout::Layout::default(), c, StyleChain::default())
}

pub(crate) fn convert_with_layout(c: &Content, layout: &layout::Layout) -> Result<M> {
    convert_root(layout, c, StyleChain::default())
}

fn convert_root(layout: &layout::Layout, c: &Content, styles: StyleChain) -> Result<M> {
    if let Some(s) = c.to_packed::<StyledElem>() {
        return convert_root(layout, &s.child, styles.chain(&s.styles));
    }
    if let Some(eq) = c.to_packed::<EquationElem>() {
        return convert_inner(layout, &eq.body, styles, eq.block.get(styles));
    }
    convert_inner(layout, c, styles, false)
}

pub(crate) fn base_style(c: &Content) -> Result<Option<(f64, crate::ir::Brush)>> {
    fn resolve(c: &Content, styles: StyleChain) -> Result<Option<(f64, crate::ir::Brush)>> {
        if let Some(s) = c.to_packed::<StyledElem>() {
            resolve(&s.child, styles.chain(&s.styles))
        } else if c.is::<EquationElem>() {
            Ok(Some((
                styles.resolve(TextElem::size).to_pt(),
                crate::graphics::brush(styles.get_ref(TextElem::fill))?,
            )))
        } else {
            Ok(None)
        }
    }
    resolve(c, StyleChain::default())
}

pub(crate) fn inline(c: &Content) -> bool {
    fn resolve(c: &Content, styles: StyleChain) -> bool {
        if let Some(styled) = c.to_packed::<StyledElem>() {
            resolve(&styled.child, styles.chain(&styled.styles))
        } else {
            c.to_packed::<EquationElem>()
                .is_some_and(|eq| !eq.block.get(styles))
        }
    }
    resolve(c, StyleChain::default())
}

pub(crate) fn single_fraction(c: &Content) -> bool {
    if let Some(styled) = c.to_packed::<StyledElem>() {
        single_fraction(&styled.child)
    } else if let Some(eq) = c.to_packed::<EquationElem>() {
        single_fraction(&eq.body)
    } else if let Some(seq) = c.to_packed::<SequenceElem>() {
        let mut children = seq.children.iter().filter(|c| c.elem().name() != "space");
        children.next().is_some_and(single_fraction) && children.next().is_none()
    } else {
        c.is::<FracElem>()
    }
}

fn convert_inner(
    layout: &layout::Layout,
    c: &Content,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    let mut result = convert_element(layout, c, styles, block).map_err(|error| {
        crate::compiler::diagnostics::at(error, crate::compiler::diagnostics::Origin::content(c))
    })?;
    if (c.is::<MatElem>() || c.is::<VecElem>() || c.is::<CasesElem>())
        && let M::Delimiter {
            open,
            close,
            min_size,
            ..
        } = &mut result
    {
        *min_size = layout.size(c.span(), open, close);
    }
    if let Some(lr) = c.to_packed::<typst::math::LrElem>()
        && let M::Delimiter { min_size, .. } = &mut result
    {
        let size = lr.size.get(styles);
        if size.rel.get() == 0.0 {
            let font_size = styles.resolve(TextElem::size);
            let height = size.abs.at(font_size).to_pt() / font_size.to_pt();
            if height.is_finite() && height > 0.0 {
                let axis = layout.axis(&lr.body);
                *min_size = Some(crate::ir::MathSize {
                    ascent: height / 2.0 + axis,
                    descent: (height / 2.0 - axis).max(0.0),
                });
            }
        }
    }
    Ok(result)
}

fn alignment(a: HAlignment) -> &'static str {
    match a {
        HAlignment::Left | HAlignment::Start => "left",
        HAlignment::Center => "center",
        HAlignment::Right | HAlignment::End => "right",
    }
}
