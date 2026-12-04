//! Import the last saved SmartArt drawing as editable shapes and text.
//! The layout algorithm is not executed. Text font references are resolved
//! through the data model and layout, as required by MS-ODRAWXML 1.3.4.
use super::{
    Context, geometry, inheritance,
    package::{parse, rel_id, supported_element},
    transforms,
};
use crate::ir::{Element, ObjectGroup, Rect};
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;

pub(super) const DRAWING: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";
const DRAWING_REL: &str = "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing";

pub(super) fn namespace(ns: &str) -> bool {
    matches!(
        ns,
        "http://schemas.openxmlformats.org/drawingml/2006/diagram"
            | "http://purl.oclc.org/ooxml/drawingml/diagram"
    )
}

fn is(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element()
        && node.tag_name().name() == name
        && node.tag_name().namespace().is_some_and(namespace)
}

pub(super) fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| is(*n, name))
}

pub(super) fn drawing_node(node: Node<'_, '_>) -> bool {
    node.is_element() && node.tag_name().namespace() == Some(DRAWING)
}

fn part(ctx: &Context<'_>, refs: Node<'_, '_>, name: &str, kind: &str) -> Result<String> {
    let id = rel_id(refs, name).with_context(|| format!("SmartArt has no {kind} reference"))?;
    let rel = ctx
        .rels
        .get(id)
        .with_context(|| format!("SmartArt {kind} relationship is missing"))?;
    ensure!(
        !rel.external && rel.is_type(kind),
        "invalid SmartArt {kind} relationship"
    );
    Ok(rel.target.clone())
}

pub(super) fn read(
    ctx: &mut Context<'_>,
    data: Node<'_, '_>,
    bounds: Rect,
    depth: usize,
) -> Result<Vec<Element>> {
    ensure!(
        bounds.width > 0. && bounds.height > 0.,
        "SmartArt frame must have positive dimensions"
    );
    let refs = child(data, "relIds").context("SmartArt has no relationship references")?;
    let model_path = part(ctx, refs, "dm", "diagramData")?;
    let model_xml = ctx.package.xml(&model_path)?;
    let model = parse(&model_xml)?;
    ensure!(
        is(model.root_element(), "dataModel"),
        "invalid SmartArt data model"
    );
    let extension = child(model.root_element(), "extLst")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(|n| supported_element(*n) && n.tag_name().name() == "ext")
        .flat_map(|n| n.children())
        .find(|n| n.has_tag_name((DRAWING, "dataModelExt")))
        .context(
            "SmartArt has no saved drawing; generating a layout from its data model is unsupported",
        )?;
    let id = extension
        .attribute("relId")
        .filter(|s| !s.is_empty())
        .context("SmartArt saved drawing has no relationship ID")?;
    // Office's drawing relationship belongs to the containing slide, not data.xml.
    let rel = ctx
        .rels
        .get(id)
        .context("SmartArt saved drawing relationship is missing")?;
    ensure!(
        !rel.external && rel.kind == DRAWING_REL,
        "invalid SmartArt saved drawing relationship"
    );
    let path = rel.target.clone();
    let xml = ctx.package.xml(&path)?;
    let doc = parse(&xml)?;
    ensure!(
        doc.root_element().has_tag_name((DRAWING, "drawing")),
        "invalid SmartArt saved drawing root"
    );
    let tree = super::package::child(doc.root_element(), "spTree")
        .context("SmartArt saved drawing has no shape tree")?;
    let layout_xml = ctx.package.xml(&part(ctx, refs, "lo", "diagramLayout")?)?;
    let style_xml = ctx
        .package
        .xml(&part(ctx, refs, "qs", "diagramQuickStyle")?)?;
    let layout = parse(&layout_xml)?;
    let style = parse(&style_xml)?;
    ensure!(
        is(layout.root_element(), "layoutDef") && is(style.root_element(), "styleDef"),
        "invalid SmartArt layout or style root"
    );
    let roots = [
        model.root_element(),
        layout.root_element(),
        style.root_element(),
    ];
    let rels = ctx.package.relationships(&path)?;
    let previous_rels = std::mem::replace(&mut ctx.rels, rels);
    let previous_part = std::mem::replace(&mut ctx.part, path);
    let previous_source = ctx.source.clone();
    let previous_record = std::mem::replace(&mut ctx.record_targets, false);
    let previous_theme = ctx.theme.clone();
    let result = (|| {
        ctx.theme.apply_override(ctx.package, &ctx.rels)?;
        let local = Rect {
            x: 0.,
            y: 0.,
            ..bounds
        };
        let mut background = Vec::new();
        if let Some(bg) = child(model.root_element(), "bg") {
            ctx.check_property_effects(&[bg]);
            if let Some(fill) = inheritance::fill(bg) {
                match fill.tag_name().name() {
                    "blipFill" => background.push(super::picture(
                        ctx,
                        bg,
                        fill,
                        None,
                        local,
                        Some(&model_path),
                        None,
                    )?),
                    "pattFill" | "grpFill" => ctx.issue(
                        "unsupported_pptx_smartart",
                        "SmartArt pattern/group background fills are unsupported.",
                    ),
                    _ => {
                        ctx.check_gradient(fill);
                        if let Some(brush) = ctx.theme.brush(fill, None) {
                            background.extend(geometry::shapes(None, local, Some(brush), None)?);
                        }
                    }
                }
            }
        }
        if let Some(whole) = child(model.root_element(), "whole") {
            ctx.check_property_effects(&[whole]);
            if super::package::child(whole, "ln").is_some() {
                ctx.issue(
                    "unsupported_pptx_smartart",
                    "SmartArt whole-diagram outlines are unsupported.",
                );
            }
        }
        let mut elements = Vec::new();
        if super::package::child(tree, "grpSpPr")
            .and_then(|n| super::package::child(n, "xfrm"))
            .is_some()
        {
            elements = super::read_element(ctx, tree, &[tree], &roots, depth + 1, None)?;
        } else {
            ctx.check_effects(&[tree]);
            super::read_elements(ctx, tree, &[], &roots, false, depth + 1, &mut elements)?;
        }
        ensure!(
            !elements.is_empty(),
            "SmartArt saved drawing has no supported visible objects"
        );
        background.extend(elements);
        // With no root group transform, coordinates are local to the frame.
        // Do not fit the union of shapes: empty margins are part of the layout.
        Ok(vec![Element::Group(transforms::group(ObjectGroup {
            bounds,
            content_bounds: local,
            rotation: 0.,
            opacity: 1.,
            effect: None,
            flip_x: false,
            flip_y: false,
            elements: background,
        }))])
    })();
    ctx.rels = previous_rels;
    ctx.part = previous_part;
    ctx.source = previous_source;
    ctx.record_targets = previous_record;
    ctx.theme = previous_theme;
    result
}

pub(super) fn text_style<'a>(
    shape: Node<'a, 'a>,
    roots: &[Node<'a, 'a>],
) -> Result<Option<Node<'a, 'a>>> {
    if !drawing_node(shape) {
        return Ok(None);
    }
    let model = roots
        .iter()
        .find(|n| is(**n, "dataModel"))
        .context("SmartArt text has no data model")?;
    let layout = roots
        .iter()
        .find(|n| is(**n, "layoutDef"))
        .context("SmartArt text has no layout definition")?;
    let styles = roots
        .iter()
        .find(|n| is(**n, "styleDef"))
        .context("SmartArt text has no style definition")?;
    let id = shape
        .attribute("modelId")
        .context("SmartArt text shape has no model ID")?;
    let points: Vec<_> = child(*model, "ptLst")
        .into_iter()
        .flat_map(|n| n.children())
        .filter(|n| is(*n, "pt"))
        .collect();
    let properties = points
        .iter()
        .find(|n| n.attribute("modelId") == Some(id))
        .and_then(|n| child(*n, "prSet"));
    let association = properties
        .and_then(|n| n.attribute("presAssocID"))
        .unwrap_or(id);
    let mut label = None;
    for point in points {
        let Some(props) = child(point, "prSet") else {
            continue;
        };
        if props.attribute("presAssocID") != Some(association) {
            continue;
        }
        let Some(name) = props.attribute("presName") else {
            continue;
        };
        for node in layout
            .descendants()
            .filter(|n| is(*n, "layoutNode") && n.attribute("name") == Some(name))
        {
            if child(node, "alg").is_none_or(|n| n.attribute("type") != Some("tx")) {
                continue;
            }
            if let Some(next) = props
                .attribute("presStyleLbl")
                .or_else(|| node.attribute("styleLbl"))
            {
                ensure!(
                    label.is_none_or(|old| old == next),
                    "ambiguous SmartArt text style"
                );
                label = Some(next);
            }
        }
    }
    let Some(label) = label else {
        return Ok(None);
    };
    Ok(Some(
        styles
            .children()
            .find(|n| is(*n, "styleLbl") && n.attribute("name") == Some(label))
            .with_context(|| format!("missing SmartArt text style: {label}"))?,
    ))
}
