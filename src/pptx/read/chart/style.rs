//! Theme resolution and text styles shared by chart renderers.
use super::{
    Brush, Context, Node, Result, Series, Stroke, TextStyle, child, children, text, value,
};

pub(super) fn fill(ctx: &Context<'_>, n: Node<'_, '_>) -> Option<Brush> {
    child(n, "spPr").and_then(|n| ctx.theme.brush(n, None))
}
pub(super) fn shape_stroke(ctx: &Context<'_>, n: Node<'_, '_>) -> Option<Stroke> {
    child(n, "spPr")
        .and_then(|n| child(n, "ln"))
        .and_then(|n| ctx.theme.stroke(n, None))
}
pub(super) fn grid_stroke(ctx: &Context<'_>, axis: Node<'_, '_>) -> Option<Stroke> {
    child(axis, "majorGridlines").map(|n| shape_stroke(ctx, n).unwrap_or_else(default_grid_stroke))
}
pub(super) fn default_grid_stroke() -> Stroke {
    line_style(
        Brush::Solid {
            color: [217, 217, 217, 255],
        },
        0.75,
    )
}
pub(super) fn palette(ctx: &Context<'_>, index: usize) -> Brush {
    Brush::Solid {
        color: *ctx
            .theme
            .colors
            .get(&format!("accent{}", index % 6 + 1))
            .unwrap_or(&[68, 114, 196, 255]),
    }
}
pub(super) fn point_fill(ctx: &Context<'_>, s: &Series<'_>, i: usize, vary: bool) -> Brush {
    children(s.node, "dPt")
        .find(|n| value(*n, "idx", -1.) == i as f64)
        .and_then(|n| fill(ctx, n))
        .unwrap_or_else(|| {
            if vary {
                palette(ctx, i)
            } else {
                s.fill.clone()
            }
        })
}
pub(super) fn line_style(paint: Brush, width: f64) -> Stroke {
    Stroke {
        paint,
        width,
        cap: "round".into(),
        join: "round".into(),
        dash: Vec::new(),
        miter_limit: 4.,
    }
}
pub(super) fn text_style(
    ctx: &mut Context<'_>,
    n: Node<'_, '_>,
    base: &TextStyle,
) -> Result<TextStyle> {
    if let Some(tx) = child(n, "tx")
        .and_then(|tx| child(tx, "rich"))
        .or_else(|| child(n, "txPr"))
    {
        // Keep inherited run properties available until the label's final
        // size is known, including explicit kerning thresholds from the chart.
        let mut defaults: Vec<_> = n
            .ancestors()
            .skip(1)
            .filter_map(|n| child(n, "txPr"))
            .filter_map(|tx| child(tx, "p"))
            .filter_map(|p| child(p, "pPr"))
            .collect();
        defaults.reverse();
        Ok(text::paragraphs(ctx, tx, &defaults, Some(base.clone()))?
            .into_iter()
            .flat_map(|p| p.runs)
            .next()
            .map(|r| r.style)
            .unwrap_or(base.clone()))
    } else {
        Ok(base.clone())
    }
}
