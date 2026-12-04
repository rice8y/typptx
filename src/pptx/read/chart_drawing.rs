//! Shapes drawn on top of a chart (ECMA-376 21.2.2.220 and 21.3).
use super::{
    Context,
    package::{Relationships, boolean, child, parse, rel_id, scalar},
};
use crate::ir::{Element, Rect};
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;

fn drawing_namespace(ns: &str) -> bool {
    matches!(
        ns,
        "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing"
            | "http://purl.oclc.org/ooxml/drawingml/chartDrawing"
    )
}

fn chart_namespace(ns: &str) -> bool {
    matches!(
        ns,
        "http://schemas.openxmlformats.org/drawingml/2006/chart"
            | "http://purl.oclc.org/ooxml/drawingml/chart"
    )
}

pub(super) fn read(
    ctx: &mut Context<'_>,
    reference: Node<'_, '_>,
    chart_rels: &Relationships,
    bounds: Rect,
    depth: usize,
) -> Result<Vec<Element>> {
    let id = rel_id(reference, "id").context("chart drawing has no relationship ID")?;
    let rel = chart_rels
        .get(id)
        .context("chart drawing relationship is missing")?;
    ensure!(
        !rel.external && rel.is_type("chartUserShapes"),
        "invalid chart drawing relationship"
    );
    let xml = ctx.package.xml(&rel.target)?;
    let doc = parse(&xml)?;
    let root = doc.root_element();
    // The part root belongs to the chart namespace; its anchors and shapes
    // belong to chartDrawing. The reference in chartSpace is a different type.
    ensure!(
        root.tag_name().name() == "userShapes"
            && root.tag_name().namespace().is_some_and(chart_namespace),
        "invalid chart drawing root"
    );
    let drawing_rels = ctx.package.relationships(&rel.target)?;
    let previous_rels = std::mem::replace(&mut ctx.rels, drawing_rels);
    let previous_part = std::mem::replace(&mut ctx.part, rel.target.clone());
    let previous_source = ctx.source.clone();
    let previous_record = std::mem::replace(&mut ctx.record_targets, false);
    let mut elements = Vec::new();
    for (index, anchor) in root.children().filter(|n| n.is_element()).enumerate() {
        ctx.source = format!("{}#anchor-{}", ctx.part, index + 1);
        match read_anchor(ctx, anchor, bounds, depth + 1) {
            Ok(objects) => elements.extend(objects),
            Err(error) => ctx.issue("unsupported_pptx_chart_drawing", format!("{error:#}")),
        }
    }
    ctx.rels = previous_rels;
    ctx.part = previous_part;
    ctx.source = previous_source;
    ctx.record_targets = previous_record;
    Ok(elements)
}

fn read_anchor(
    ctx: &mut Context<'_>,
    anchor: Node<'_, '_>,
    chart_bounds: Rect,
    depth: usize,
) -> Result<Vec<Element>> {
    ensure!(
        anchor.tag_name().namespace().is_some_and(drawing_namespace)
            && matches!(anchor.tag_name().name(), "relSizeAnchor" | "absSizeAnchor"),
        "unsupported chart drawing anchor: {}",
        anchor.tag_name().name()
    );
    let objects: Vec<_> = anchor
        .children()
        .filter(|n| n.is_element() && !matches!(n.tag_name().name(), "from" | "to" | "ext"))
        .collect();
    ensure!(objects.len() == 1, "chart anchor must contain one object");
    let object = objects[0];
    ensure!(
        object.tag_name().namespace().is_some_and(drawing_namespace),
        "unsupported chart drawing object namespace"
    );
    let properties = object
        .children()
        .find(|n| n.is_element() && n.tag_name().name().starts_with("nv"))
        .and_then(|n| child(n, "cNvPr"));
    if let Some(id) = properties.and_then(|n| n.attribute("id")) {
        ctx.source = format!("{}#{id}", ctx.part);
    }
    if properties.is_some_and(|n| boolean(n, "hidden", false)) {
        return Ok(Vec::new());
    }
    let frame = anchor_bounds(anchor, chart_bounds)?;
    let mut elements = super::read_element(ctx, object, &[object], &[], depth, Some(frame))?;
    if let Some(link) = properties
        .and_then(|p| child(p, "hlinkClick"))
        .and_then(|n| ctx.hyperlink(n))
    {
        elements = elements
            .into_iter()
            .map(|e| Element::Linked {
                target: link.clone(),
                element: Box::new(e),
            })
            .collect();
    }
    Ok(elements)
}

fn anchor_bounds(anchor: Node<'_, '_>, chart: Rect) -> Result<Rect> {
    let marker = |name| -> Result<[f64; 2]> {
        let marker = child(anchor, name).with_context(|| format!("chart anchor has no {name}"))?;
        let coordinate = |name| -> Result<f64> {
            let value = child(marker, name)
                .and_then(|n| n.text())
                .and_then(scalar)
                .with_context(|| format!("invalid chart anchor {name}"))?;
            ensure!(
                value.is_finite() && (0. ..=1.).contains(&value),
                "chart anchor coordinate must be between 0 and 1"
            );
            Ok(value)
        };
        Ok([coordinate("x")?, coordinate("y")?])
    };
    let from = marker("from")?;
    let (width, height) = if anchor.tag_name().name() == "relSizeAnchor" {
        let to = marker("to")?;
        (
            (to[0] - from[0]) * chart.width,
            (to[1] - from[1]) * chart.height,
        )
    } else {
        let ext = child(anchor, "ext").context("chart anchor has no extent")?;
        let size = |name| -> Result<f64> {
            let value = ext
                .attribute(name)
                .and_then(scalar)
                .context("invalid chart anchor extent")?
                / 12700.;
            ensure!(
                value.is_finite() && (0. ..=10_000_000.).contains(&value),
                "invalid chart anchor extent"
            );
            Ok(value)
        };
        (size("cx")?, size("cy")?)
    };
    ensure!(width >= 0. && height >= 0., "negative chart anchor size");
    Ok(Rect {
        x: chart.x + from[0] * chart.width,
        y: chart.y + from[1] * chart.height,
        width,
        height,
    })
}
