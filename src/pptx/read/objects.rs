//! Recursive slide object dispatch and group transforms.
use super::*;

pub(super) fn read_elements<'a>(
    ctx: &mut Context<'_>,
    tree: Node<'a, 'a>,
    ancestors: &[Node<'a, 'a>],
    text_roots: &[Node<'a, 'a>],
    templates: bool,
    depth: usize,
    out: &mut Vec<Element>,
) -> Result<()> {
    ensure!(depth < 64, "PPTX group nesting exceeds 64 levels");
    for node in tree.children().filter(|n| n.is_element()) {
        if supported_element(node)
            && matches!(node.tag_name().name(), "nvGrpSpPr" | "grpSpPr" | "extLst")
        {
            continue;
        }
        let properties = node
            .children()
            .filter(|n| n.is_element())
            .find(|n| n.tag_name().name().starts_with("nv"))
            .and_then(|n| child(n, "cNvPr"));
        ctx.source = format!(
            "{}#{}",
            ctx.part,
            diagram::drawing_node(node)
                .then(|| node.attribute("modelId"))
                .flatten()
                .or_else(|| properties.and_then(|n| n.attribute("id")))
                .unwrap_or("unknown")
        );
        if properties.is_some_and(|n| boolean(n, "hidden", false))
            || (templates && inheritance::placeholder(node).is_some())
        {
            if ctx.record_targets
                && let Some(id) = properties.and_then(|n| n.attribute("id"))
            {
                ctx.targets.insert(format!("{}#{id}", ctx.part), Vec::new());
            }
            continue;
        }
        let layers = inheritance::layers(node, ancestors);
        let result = read_element(ctx, node, &layers, text_roots, depth, None);
        match result {
            Ok(mut elements) => {
                if depth == 0
                    && !templates
                    && !elements.is_empty()
                    && occupies_template_slot(&layers)
                {
                    ctx.template_slots += 1;
                    ctx.has_template_picture |= node.tag_name().name() == "pic";
                }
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
                if ctx.record_targets
                    && let Some(id) = properties.and_then(|n| n.attribute("id"))
                {
                    ctx.targets.insert(
                        format!("{}#{id}", ctx.part),
                        (out.len()..out.len() + elements.len()).collect(),
                    );
                    for layer in layers.iter().filter(|layer| **layer != node) {
                        let Some(part) = ctx
                            .parts
                            .iter()
                            .find(|(xml, _)| std::ptr::eq(*xml, layer.document().input_text()))
                            .map(|(_, path)| *path)
                        else {
                            continue;
                        };
                        if let Some(id) = layer
                            .children()
                            .find(|n| n.is_element() && n.tag_name().name().starts_with("nv"))
                            .and_then(|n| child(n, "cNvPr"))
                            .and_then(|n| n.attribute("id"))
                        {
                            let targets = ctx.targets.entry(format!("{part}#{id}")).or_default();
                            if ctx.inherited_animation_parts.contains(part) {
                                targets.extend(out.len()..out.len() + elements.len());
                            }
                        }
                    }
                }
                out.extend(elements);
            }
            Err(error) => ctx.issue("unsupported_pptx_object", format!("{error:#}")),
        }
    }
    Ok(())
}

/// PowerPoint often writes a copy of the layout transform onto the slide.
fn occupies_template_slot(layers: &[Node<'_, '_>]) -> bool {
    let Some((shape, ancestors)) = layers.split_last() else {
        return false;
    };
    let Some(ph) = inheritance::placeholder(*shape) else {
        return false;
    };
    if matches!(ph.attribute("type"), Some("ftr" | "hdr" | "dt" | "sldNum")) {
        return false;
    }
    let Some(slot) = ancestors
        .iter()
        .rev()
        .find_map(|n| object_transform(*n))
        .and_then(|n| geometry::bounds(n).ok())
    else {
        return false;
    };
    let Some(transform) = object_transform(*shape) else {
        return true;
    };
    geometry::bounds(transform).is_ok_and(|frame| {
        // Tables can grow downwards within a layout slot.
        (frame.x - slot.x).abs() < 0.5
            && (frame.y - slot.y).abs() < 0.5
            && (frame.width - slot.width).abs() < 0.5
    })
}

fn object_transform<'a>(node: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    child(node, "spPr")
        .and_then(|p| child(p, "xfrm"))
        .or_else(|| child(node, "xfrm"))
}

pub(super) fn read_element<'a>(
    ctx: &mut Context<'_>,
    node: Node<'a, 'a>,
    layers: &[Node<'a, 'a>],
    text_roots: &[Node<'a, 'a>],
    depth: usize,
    anchor_bounds: Option<Rect>,
) -> Result<Vec<Element>> {
    ensure!(depth < 64, "PPTX object nesting exceeds 64 levels");
    let name = node.tag_name().name();
    ensure!(
        supported_element(node),
        "unsupported slide object namespace: {:?}",
        node.tag_name().namespace()
    );
    ctx.check_effects(layers);
    if name == "grpSp" || (name == "spTree" && diagram::drawing_node(node)) {
        return read_group(ctx, node, text_roots, depth, anchor_bounds);
    }
    ensure!(
        matches!(name, "sp" | "cxnSp" | "pic" | "graphicFrame"),
        "unsupported slide object: {name}"
    );
    let transform = layers.iter().rev().find_map(|n| object_transform(*n));
    // Chart Drawing anchors supply the frame even when spPr omits xfrm.
    // An optional xfrm still supplies rotation and reflection.
    let bounds = match anchor_bounds {
        Some(bounds) => bounds,
        None => geometry::bounds(
            transform.context("shape has no transform, including its layout/master")?,
        )?,
    };
    let mut elements = match name {
        "sp" | "cxnSp" => read_shape(ctx, node, layers, text_roots, bounds, transform)?,
        "pic" => read_picture(ctx, node, layers, bounds, transform)?,
        "graphicFrame" => read_graphic_frame(ctx, node, bounds, depth)?,
        _ => unreachable!(),
    };
    if let Some(transform) = transform {
        elements = transform_elements(elements, transform, bounds);
    }
    if diagram::drawing_node(node)
        && child(node, "txBody").is_some()
        && let Some(text_transform) = child(node, "txXfrm")
    {
        let text_bounds = geometry::bounds(text_transform)?;
        let text = Element::Text(text::block(ctx, layers, text_roots, text_bounds)?);
        elements.extend(transform_elements(vec![text], text_transform, text_bounds));
    }
    Ok(elements)
}

pub(super) fn transform_elements(
    mut elements: Vec<Element>,
    transform: Node<'_, '_>,
    bounds: Rect,
) -> Vec<Element> {
    let rotation = number(transform, "rot", 0.) / 60_000.;
    let flip_x = boolean(transform, "flipH", false);
    let flip_y = boolean(transform, "flipV", false);
    if rotation.abs() > 0.00001 || flip_x || flip_y {
        // A horizontal/vertical connector legitimately has one zero extent.
        // Give only its transform container a nonzero coordinate space,
        // keeping the rotation center and the child path exactly in place.
        let mut container = bounds;
        if container.width == 0. {
            container.x -= 0.005;
            container.width = 0.01;
        }
        if container.height == 0. {
            container.y -= 0.005;
            container.height = 0.01;
        }
        elements = vec![Element::Group(transforms::group(ObjectGroup {
            bounds: container,
            content_bounds: container,
            rotation,
            opacity: 1.,
            effect: None,
            flip_x,
            flip_y,
            elements,
        }))];
    }
    elements
}

fn read_group<'a>(
    ctx: &mut Context<'_>,
    node: Node<'a, 'a>,
    text_roots: &[Node<'a, 'a>],
    depth: usize,
    anchor_bounds: Option<Rect>,
) -> Result<Vec<Element>> {
    let mut elements = Vec::new();
    let record_targets = ctx.record_targets;
    let source = ctx.source.clone();
    ctx.record_targets = false;
    let result = read_elements(ctx, node, &[], text_roots, false, depth + 1, &mut elements);
    ctx.record_targets = record_targets;
    ctx.source = source;
    result?;
    if elements.is_empty() {
        return Ok(Vec::new());
    }
    let props = child(node, "grpSpPr").context("group has no properties")?;
    let transform = child(props, "xfrm").context("group has no transform")?;
    let mut bounds = match anchor_bounds {
        Some(bounds) => bounds,
        None => geometry::bounds(transform)?,
    };
    let off = child(transform, "chOff").context("group has no child offset")?;
    let ext = child(transform, "chExt").context("group has no child extent")?;
    let mut content_bounds = Rect {
        x: coordinate(off, "x", 0.),
        y: coordinate(off, "y", 0.),
        width: number(ext, "cx", 0.) / 12700.,
        height: number(ext, "cy", 0.) / 12700.,
    };
    // A group containing only horizontal/vertical lines has a valid
    // zero extent in that axis. Give its container a tiny coordinate
    // range without moving the children or the rotation center.
    if content_bounds.width == 0. && bounds.width == 0. {
        content_bounds.x -= 0.005;
        bounds.x -= 0.005;
        content_bounds.width = 0.01;
        bounds.width = 0.01;
    }
    if content_bounds.height == 0. && bounds.height == 0. {
        content_bounds.y -= 0.005;
        bounds.y -= 0.005;
        content_bounds.height = 0.01;
        bounds.height = 0.01;
    }
    ensure!(
        content_bounds.width > 0. && content_bounds.height > 0.,
        "group child extent must be positive"
    );
    Ok(vec![Element::Group(transforms::group(ObjectGroup {
        bounds,
        content_bounds,
        rotation: number(transform, "rot", 0.) / 60_000.,
        opacity: 1.,
        effect: None,
        flip_x: boolean(transform, "flipH", false),
        flip_y: boolean(transform, "flipV", false),
        elements,
    }))])
}

fn read_shape<'a>(
    ctx: &mut Context<'_>,
    node: Node<'a, 'a>,
    layers: &[Node<'a, 'a>],
    text_roots: &[Node<'a, 'a>],
    bounds: Rect,
    transform: Option<Node<'a, 'a>>,
) -> Result<Vec<Element>> {
    let props: Vec<_> = layers.iter().filter_map(|n| child(*n, "spPr")).collect();
    let style = layers.iter().rev().find_map(|n| child(*n, "style"));
    let style_fill = style
        .and_then(|n| child(n, "fillRef"))
        .and_then(|n| ctx.theme.style_fill(n));
    let style_doc = style_fill.as_ref().map(|(xml, _)| parse(xml)).transpose()?;
    let style_node = style_doc.as_ref().and_then(|doc| {
        doc.root_element()
            .children()
            .find(|n| supported_element(*n))
    });
    let style_color = style_fill.as_ref().and_then(|(_, color)| *color);
    let mut declared_fill = style_node;
    for local in props.iter().filter_map(|p| inheritance::fill(*p)) {
        // Office merges a missing solid color only through another
        // solidFill; a different fill kind or noFill stops inheritance.
        if local.tag_name().name() == "solidFill"
            && declared_fill.is_some_and(|n| n.tag_name().name() == "solidFill")
            && ctx.theme.color(local, style_color).is_none()
        {
            continue;
        }
        declared_fill = Some(local);
    }
    let fill_node = match declared_fill {
        Some(n) if n.tag_name().name() == "grpFill" => inheritance::group_fill(n)?,
        other => other,
    };
    let fill = if let Some(p) = fill_node {
        ctx.check_gradient(p);
        ctx.theme.brush(p, style_color)
    } else {
        None
    };
    ensure!(
        fill_node.is_none_or(|n| n.tag_name().name() != "pattFill"),
        "pattern shape fills are unsupported"
    );
    let line_reference = style.and_then(|n| child(n, "lnRef"));
    let line_color = line_reference.and_then(|n| ctx.theme.color(n, None));
    let mut stroke = line_reference.and_then(|n| ctx.theme.style_stroke(n));
    for line in props.iter().filter_map(|p| child(*p, "ln")) {
        ctx.check_gradient(line);
        stroke = ctx.theme.stroke_over(line, line_color, stroke);
    }
    let mut ends = style
        .and_then(|n| child(n, "lnRef"))
        .map(|n| ctx.theme.style_line_ends(n))
        .unwrap_or_default();
    for line in props.iter().filter_map(|p| child(*p, "ln")) {
        ends.overlay(line);
    }
    let geom = shape_geometry(layers);
    let mut elements = Vec::new();
    if let Some(image_fill) = fill_node.filter(|n| n.tag_name().name() == "blipFill") {
        let source = (Some(image_fill) == style_node).then(|| ctx.theme.part.clone());
        elements.push(picture(
            ctx,
            node,
            image_fill,
            geom,
            bounds,
            source.as_deref(),
            transform,
        )?);
    }
    if fill.is_some() || stroke.is_some() {
        elements.extend(geometry::shapes(geom, bounds, fill, stroke)?);
        ends.apply(&mut elements)?;
    }
    if child(node, "txBody").is_some()
        && !(diagram::drawing_node(node) && child(node, "txXfrm").is_some())
    {
        elements.push(Element::Text(text::block(ctx, layers, text_roots, bounds)?));
    }
    Ok(elements)
}

fn shape_geometry<'a>(layers: &[Node<'a, 'a>]) -> Option<Node<'a, 'a>> {
    layers
        .iter()
        .rev()
        .filter_map(|layer| child(*layer, "spPr"))
        .find_map(|properties| {
            child(properties, "custGeom").or_else(|| child(properties, "prstGeom"))
        })
}

fn read_picture<'a>(
    ctx: &mut Context<'_>,
    node: Node<'a, 'a>,
    layers: &[Node<'a, 'a>],
    bounds: Rect,
    transform: Option<Node<'a, 'a>>,
) -> Result<Vec<Element>> {
    let fill = child(node, "blipFill").context("picture has no image fill")?;
    let properties = child(node, "spPr");
    let geom = shape_geometry(layers);
    let mut elements = Vec::new();
    if let Some(background) = properties.and_then(inheritance::fill) {
        ensure!(
            background.tag_name().name() != "pattFill",
            "pattern picture fills are unsupported"
        );
        if background.tag_name().name() == "blipFill" {
            elements.push(picture(
                ctx, node, background, geom, bounds, None, transform,
            )?);
        } else {
            ctx.check_gradient(background);
            if let Some(brush) = ctx.theme.brush(background, None) {
                elements.extend(geometry::shapes(geom, bounds, Some(brush), None)?);
            }
        }
    }
    elements.push(picture(ctx, node, fill, geom, bounds, None, transform)?);
    if let Some(line) = properties.and_then(|n| child(n, "ln")) {
        ctx.check_gradient(line);
        if let Some(stroke) = ctx.theme.stroke(line, None) {
            elements.extend(geometry::shapes(geom, bounds, None, Some(stroke))?);
        }
    }
    Ok(elements)
}

fn read_graphic_frame<'a>(
    ctx: &mut Context<'_>,
    node: Node<'a, 'a>,
    bounds: Rect,
    depth: usize,
) -> Result<Vec<Element>> {
    let data = child(node, "graphic")
        .and_then(|n| child(n, "graphicData"))
        .context("graphic frame has no data")?;
    Ok(if let Some(table) = child(data, "tbl") {
        vec![Element::Table(table::read(ctx, table, bounds)?)]
    } else if let Some(chart) = child(data, "chart") {
        chart::read(ctx, chart, bounds, depth + 1)?
    } else if data.attribute("uri").is_some_and(diagram::namespace) {
        diagram::read(ctx, data, bounds, depth)?
    } else {
        bail!(
            "unsupported graphic frame: {}",
            data.attribute("uri").unwrap_or("unknown")
        );
    })
}
