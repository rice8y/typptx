//! Slide inheritance, backgrounds, notes, and animations.
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn read_slide(
    package: &Package,
    path: &str,
    page: usize,
    slide_number: i64,
    size: (f64, f64),
    indices: &BTreeMap<String, usize>,
    default_theme: &Theme,
    default_text: Option<Node<'_, '_>>,
    table_styles: &str,
    show_animations: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Slide> {
    let slide_xml = package.xml(path)?;
    let slide_doc = parse(&slide_xml)?;
    let root = slide_doc.root_element();
    let slide_rels = package.relationships(path)?;
    let layout_path = related(&slide_rels, "slideLayout");
    let layout_xml = layout_path.as_ref().map(|p| package.xml(p)).transpose()?;
    let layout_doc = layout_xml.as_deref().map(parse).transpose()?;
    let layout_rels = layout_path
        .as_ref()
        .map(|p| package.relationships(p))
        .transpose()?
        .unwrap_or_default();
    let master_path = related(&layout_rels, "slideMaster");
    let master_xml = master_path.as_ref().map(|p| package.xml(p)).transpose()?;
    let master_doc = master_xml.as_deref().map(parse).transpose()?;
    let master_rels = master_path
        .as_ref()
        .map(|p| package.relationships(p))
        .transpose()?
        .unwrap_or_default();
    let mut theme = related(&master_rels, "theme")
        .map(|p| Theme::read(package, &p))
        .transpose()?
        .unwrap_or_else(|| default_theme.clone());
    let master = master_doc.as_ref().map(|d| d.root_element());
    let layout = layout_doc.as_ref().map(|d| d.root_element());
    theme.apply_override(package, &layout_rels)?;
    theme.apply_override(package, &slide_rels)?;
    theme.apply_map(master.and_then(|m| child(m, "clrMap")));
    let master_map = theme.map.clone();
    for node in [layout, Some(root)].into_iter().flatten() {
        if let Some(overrides) = child(node, "clrMapOvr") {
            if child(overrides, "masterClrMapping").is_some() {
                theme.map = master_map.clone();
            } else {
                theme.apply_map(child(overrides, "overrideClrMapping"));
            }
        }
    }
    let mut ctx = Context {
        package,
        rels: slide_rels.clone(),
        theme,
        indices,
        table_styles,
        parts: [
            Some((slide_xml.as_str(), path)),
            layout_xml.as_deref().zip(layout_path.as_deref()),
            master_xml.as_deref().zip(master_path.as_deref()),
        ]
        .into_iter()
        .flatten()
        .collect(),
        page,
        slide_number,
        part: path.into(),
        source: path.into(),
        targets: BTreeMap::new(),
        record_targets: true,
        template_slots: 0,
        has_template_picture: false,
        inherited_animation_parts: if boolean(root, "showMasterPhAnim", true) {
            layout_path
                .iter()
                .cloned()
                .chain(
                    master_path
                        .iter()
                        .filter(|_| layout.is_none_or(|l| boolean(l, "showMasterPhAnim", true)))
                        .cloned(),
                )
                .collect()
        } else {
            BTreeSet::new()
        },
        diagnostics,
    };
    let mut slide = Slide {
        width: size.0,
        height: size.1,
        background: None,
        elements: Vec::new(),
        notes: None,
        links: Vec::new(),
        animation: None,
        page_style: None,
    };
    for part in [Some(root), layout, master].into_iter().flatten() {
        if let Some(background) = child(part, "cSld").and_then(|n| child(n, "bg")) {
            if let Some(properties) = child(background, "bgPr") {
                ctx.check_property_effects(&[properties]);
            }
            if let Some(fill) = child(background, "bgPr").and_then(|n| child(n, "blipFill")) {
                let bounds = Rect {
                    x: 0.,
                    y: 0.,
                    width: size.0,
                    height: size.1,
                };
                match picture(&mut ctx, background, fill, None, bounds, None, None) {
                    Ok(image) => slide.elements.push(image),
                    Err(error) => ctx.issue("unsupported_pptx_background", error.to_string()),
                }
                break;
            }
            if let Some(properties) = child(background, "bgPr") {
                ctx.check_gradient(properties);
            }
            let brush = child(background, "bgPr")
                .and_then(|n| ctx.theme.brush(n, None))
                .or_else(|| child(background, "bgRef").and_then(|n| ctx.style_brush(n)));
            match brush {
                Some(Brush::Solid { color }) => slide.background = Some(color),
                Some(brush) => slide.elements.push(Element::Shape(VectorShape {
                    bounds: Rect {
                        x: 0.,
                        y: 0.,
                        width: size.0,
                        height: size.1,
                    },
                    commands: geometry::rect_commands(size.0, size.1),
                    fill: Some(brush),
                    stroke: None,
                })),
                None => ctx.issue("unsupported_pptx_background", "Unsupported background fill"),
            }
            break;
        }
    }
    let text_roots: Vec<_> = default_text
        .into_iter()
        .chain(master.and_then(|m| child(m, "txStyles")))
        .collect();
    // Placeholder shapes are templates. Only their instantiated slide shapes are drawn.
    if boolean(root, "showMasterSp", true) {
        for (part, part_path, rels) in [
            (master, master_path.as_deref(), &master_rels),
            (layout, layout_path.as_deref(), &layout_rels),
        ] {
            if let (Some(part), Some(part_path)) = (part, part_path) {
                if part.tag_name().name() == "sldMaster"
                    && layout.is_some_and(|l| !boolean(l, "showMasterSp", true))
                {
                    continue;
                }
                ctx.part = part_path.into();
                ctx.rels = rels.clone();
                if let Some(tree) = child(part, "cSld").and_then(|n| child(n, "spTree")) {
                    read_elements(
                        &mut ctx,
                        tree,
                        &[],
                        &text_roots,
                        true,
                        0,
                        &mut slide.elements,
                    )?;
                }
            }
        }
    }
    let decoration_count = slide.elements.len();
    ctx.part = path.into();
    ctx.rels = slide_rels.clone();
    ctx.record_targets = true;
    let ancestors: Vec<_> = [master, layout]
        .into_iter()
        .flatten()
        .filter_map(|n| child(n, "cSld").and_then(|n| child(n, "spTree")))
        .collect();
    let tree = child(root, "cSld")
        .and_then(|n| child(n, "spTree"))
        .context("slide has no shape tree")?;
    read_elements(
        &mut ctx,
        tree,
        &ancestors,
        &text_roots,
        false,
        0,
        &mut slide.elements,
    )?;
    slide.page_style = Some(PageStyle {
        layout_type: layout.and_then(|n| n.attribute("type")).map(str::to_owned),
        layout_name: layout.and_then(|layout| {
            child(layout, "cSld")
                .and_then(|n| n.attribute("name"))
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    layout
                        .attribute("matchingName")
                        .filter(|s| !s.trim().is_empty())
                })
                .map(str::to_owned)
        }),
        // A picture placeholder anchors a layout even when the master has no
        // decoration. Its frame can span the slide beside the text and footer.
        template_positioned: ctx.template_slots >= 2
            && (decoration_count > 0 || ctx.has_template_picture),
        source_slide: page,
        decorations: (0..decoration_count).collect(),
    });
    if let Some(notes_path) = related(&slide_rels, "notesSlide") {
        let notes_xml = package.xml(&notes_path)?;
        let notes = parse(&notes_xml)?;
        let texts: Vec<_> = notes
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "sp")
            .filter(|n| descendant(*n, "ph").is_some_and(|n| n.attribute("type") == Some("body")))
            .filter_map(|n| child(n, "txBody"))
            .flat_map(|n| children(n, "p"))
            .map(|p| {
                p.descendants()
                    .filter(|n| n.is_element() && n.tag_name().name() == "t")
                    .filter_map(|n| n.text())
                    .collect::<String>()
            })
            .collect();
        let notes = texts.join("\n");
        if !notes.is_empty() {
            slide.notes = Some(notes);
        }
    }
    ctx.source = path.into();
    let timings: Vec<_> = [
        (Some(root), Some(path)),
        (layout, layout_path.as_deref()),
        (master, master_path.as_deref()),
    ]
    .into_iter()
    .filter_map(|(root, path)| Some((child(root?, "timing")?, path?)))
    .collect();
    if !timings.is_empty() && show_animations {
        match animation::read(&ctx, &timings, slide.elements.len()) {
            Ok(animation) => slide.animation = animation,
            Err(error) => ctx.issue(
                "pptx_animation",
                format!("{error:#}; objects are emitted as a static slide."),
            ),
        }
    } else if !timings.is_empty() {
        ctx.issue("pptx_animation_disabled", "Slide-show animations are disabled; objects are imported as a static slide without their stored timing.");
    }
    if let (Some(animation), Some(style)) = (&slide.animation, &mut slide.page_style) {
        // Animated master decorations must participate in overlay visibility,
        // along with later decorations to preserve their paint order.
        if let Some(first) = style
            .decorations
            .iter()
            .position(|i| animation.steps.iter().any(|step| !step.visible.contains(i)))
        {
            style.decorations.truncate(first);
        }
    }
    if child(root, "transition").is_some() {
        ctx.issue(
            "pptx_transition",
            "Slide transitions have no static Typst equivalent.",
        );
    }
    if !boolean(root, "show", true) {
        ctx.issue(
            "pptx_hidden_slide",
            "A hidden PowerPoint slide is included as a Typst page.",
        );
    }
    Ok(slide)
}
