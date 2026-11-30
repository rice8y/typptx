//! Realized fence metrics, associated by Typst source identity, not position.
use crate::ir::MathSize;
use std::collections::HashMap;
use typst::foundations::{Content, SequenceElem, StyledElem};
use typst::{syntax::Span, text::TextItem};

// The native writer uses Cambria Math throughout. These are its ordinary
// parenthesis outline extents (OpenType units / unitsPerEm), not a multiplier
// fitted to a sample matrix. Literal, normal-text runs prevent math stretching.
pub(crate) const STRUT_ASCENT: f64 = 1445.0 / 2048.0;
pub(crate) const STRUT_DESCENT: f64 = 452.0 / 2048.0;

#[derive(Default)]
pub(crate) struct Layout {
    heights: HashMap<(Span, String), Option<MathSize>>,
    axis: Option<f64>,
}

impl Layout {
    pub(crate) fn from_text<'a>(items: impl Iterator<Item = &'a TextItem>) -> Self {
        let mut out = Self::default();
        for text in items {
            if out.axis.is_none() {
                out.axis = text
                    .font
                    .ttf()
                    .tables()
                    .math
                    .and_then(|m| m.constants)
                    .map(|c| {
                        f64::from(c.axis_height().value) / f64::from(text.font.ttf().units_per_em())
                    });
            }
            let Some(first) = text.glyphs.first() else {
                continue;
            };
            if text.text.chars().count() != 1
                || first.span.0.is_detached()
                || text.glyphs.iter().any(|g| g.span.0 != first.span.0)
            {
                continue;
            }
            let bbox = text.bbox();
            let height = (bbox.max.y - bbox.min.y).to_pt().abs() / text.size.to_pt();
            // Assemblies may be positioned from a glyph-part origin rather
            // than the equation baseline. Typst centers matrix fences on the
            // source font's mathematical axis, so recover extents from it.
            let axis = text
                .font
                .ttf()
                .tables()
                .math
                .and_then(|m| m.constants)
                .map(|c| {
                    f64::from(c.axis_height().value) / f64::from(text.font.ttf().units_per_em())
                })
                .or(out.axis)
                .unwrap_or(0.25);
            let size = MathSize {
                ascent: height / 2.0 + axis,
                descent: (height / 2.0 - axis).max(0.0),
            };
            if !height.is_finite() || height <= 0.0 {
                continue;
            }
            out.heights
                .entry((first.span.0, text.text.to_string()))
                .and_modify(|old| {
                    // A macro can reuse a span at different sizes. Only use
                    // metrics when all instances agree in their local em.
                    if old.is_some_and(|old| {
                        (old.ascent - size.ascent).abs() > 1e-6
                            || (old.descent - size.descent).abs() > 1e-6
                    }) {
                        *old = None;
                    }
                })
                .or_insert(Some(size));
        }
        out
    }

    pub(crate) fn size(&self, span: Span, open: &str, close: &str) -> Option<MathSize> {
        [open, close]
            .into_iter()
            .filter_map(|s| self.heights.get(&(span, s.into())).copied().flatten())
            .reduce(|a, b| MathSize {
                ascent: a.ascent.max(b.ascent),
                descent: a.descent.max(b.descent),
            })
    }
    pub(crate) fn axis(&self, content: &Content) -> f64 {
        fn extent(layout: &Layout, c: &Content) -> Option<MathSize> {
            if let Some(s) = c.to_packed::<StyledElem>() {
                return extent(layout, &s.child);
            }
            if let Some(s) = c.to_packed::<SequenceElem>() {
                return s.children.iter().find_map(|c| extent(layout, c));
            }
            let text = super::text(c)?;
            if text.chars().count() != 1
                || typst::math::Delimiter::char(text.chars().next()?).is_err()
            {
                return None;
            }
            layout.size(c.span(), &text, &text)
        }
        extent(self, content)
            .map(|s| (s.ascent - s.descent) / 2.0)
            .or(self.axis)
            .unwrap_or(0.25)
    }
}
