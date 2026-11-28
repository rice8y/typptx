//! Read package relationships and resolve slide inheritance into the shared IR.
mod animation;
mod geometry;
mod math;
mod package;
mod table;
mod text;
mod theme;

use crate::ir::*;
use anyhow::{Context as _, Result, bail, ensure};
use package::*;
use roxmltree::Node;
use std::collections::BTreeMap;
use theme::Theme;

/// Import an OOXML presentation without invoking Office or fetching linked media.
/// Unsupported content is recorded in diagnostics; callers decide whether to stop.
pub fn read(bytes: &[u8]) -> Result<Presentation> {
    let package = Package::new(bytes)?;
    let root_rels = package.relationships("")?;
    let path = related(&root_rels, "officeDocument")
        .context("package has no presentation relationship")?;
    let xml = package.xml(&path)?;
    let doc = parse(&xml)?;
    ensure!(
        doc.root_element().tag_name().name() == "presentation",
        "package is not a PowerPoint presentation"
    );
    let rels = package.relationships(&path)?;
    let size = child(doc.root_element(), "sldSz").context("presentation has no slide size")?;
    let width = number(size, "cx", 0.) / 12700.;
    let height = number(size, "cy", 0.) / 12700.;
    ensure!(
        width > 0. && height > 0. && width < 100_000. && height < 100_000.,
        "invalid slide dimensions"
    );
    let ids = child(doc.root_element(), "sldIdLst").context("presentation has no slides")?;
    let mut slides = Vec::new();
    for slide in children(ids, "sldId") {
        let id = rel_id(slide, "id").context("slide has no relationship ID")?;
        let rel = rels.get(id).context("slide relationship is missing")?;
        ensure!(
            !rel.external && rel.kind.ends_with("/slide"),
            "invalid slide relationship {id}"
        );
        slides.push(rel.target.clone());
    }
    ensure!(
        !slides.is_empty() && slides.len() <= 10_000,
        "invalid slide count"
    );
    let indices: BTreeMap<_, _> = slides
        .iter()
        .enumerate()
        .map(|(i, p)| (p.clone(), i + 1))
        .collect();
    ensure!(
        indices.len() == slides.len(),
        "presentation references the same slide twice"
    );
    let table_styles = related(&rels, "tableStyles")
        .map(|p| package.xml(&p))
        .transpose()?
        .unwrap_or_default();
    let default_theme = related(&rels, "theme")
        .map(|p| package.xml(&p).and_then(Theme::read))
        .transpose()?
        .unwrap_or_default();
    let mut presentation = Presentation {
        schema_version: 1,
        slides: Vec::new(),
        diagnostics: Vec::new(),
        fonts: Vec::new(),
    };
    for (page, path) in slides.iter().enumerate() {
        let slide = read_slide(
            &package,
            path,
            page + 1,
            (width, height),
            &indices,
            &default_theme,
            child(doc.root_element(), "defaultTextStyle"),
            &table_styles,
            &mut presentation.diagnostics,
        )?;
        presentation.slides.push(slide);
    }
    if let Some(fonts) = child(doc.root_element(), "embeddedFontLst") {
        for embedded in children(fonts, "embeddedFont") {
            let family = child(embedded, "font")
                .and_then(|n| n.attribute("typeface"))
                .unwrap_or("Unknown");
            for (name, bold, italic) in [
                ("regular", false, false),
                ("bold", true, false),
                ("italic", false, true),
                ("boldItalic", true, true),
            ] {
                let Some(id) = child(embedded, name).and_then(|n| rel_id(n, "id")) else {
                    continue;
                };
                let relationship = rels
                    .get(id)
                    .context("embedded font relationship is missing")?;
                ensure!(
                    !relationship.external,
                    "external embedded font relationship"
                );
                let data = package.data(&relationship.target)?.to_vec();
                if crate::assets::fonts::embedded_sfnt(&data).is_some() {
                    presentation.fonts.push(EmbeddedFont {
                        family: family.into(),
                        bold,
                        italic,
                        data,
                    });
                } else {
                    presentation.diagnostics.push(Diagnostic {page:1,source_id:relationship.target.clone(),code:"pptx_embedded_font".into(),
                        message:format!("Embedded font {family} cannot be extracted for editing (unsupported encoding or embedding permissions). Install this font when compiling the generated Typst."),
                        element:None,source:None,span:None});
                }
            }
        }
    }
    Ok(presentation)
}

pub(super) struct Context<'a> {
    package: &'a Package,
    rels: Relationships,
    theme: Theme,
    indices: &'a BTreeMap<String, usize>,
    table_styles: &'a str,
    page: usize,
    part: String,
    source: String,
    targets: BTreeMap<String, Vec<usize>>,
    record_targets: bool,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl Context<'_> {
    fn issue(&mut self, code: &str, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            page: self.page,
            source_id: self.source.clone(),
            code: code.into(),
            message: message.into(),
            element: Some(self.part.clone()),
            source: None,
            span: None,
        });
    }
    fn hyperlink(&mut self, node: Node<'_, '_>) -> Option<LinkTarget> {
        if let Some(id) = rel_id(node, "id").filter(|id| !id.is_empty()) {
            if let Some(rel) = self.rels.get(id) {
                if rel.external {
                    return Some(LinkTarget::Url(rel.target.clone()));
                }
                if let Some(index) = self.indices.get(&rel.target) {
                    return Some(LinkTarget::Slide(*index));
                }
            }
            self.issue(
                "unsupported_pptx_link",
                format!("Unresolved hyperlink relationship {id}"),
            );
            return None;
        }
        let action = node.attribute("action").unwrap_or("");
        let slide = match action {
            "ppaction://hlinkshowjump?jump=firstslide" => Some(1),
            "ppaction://hlinkshowjump?jump=lastslide" => Some(self.indices.len()),
            "ppaction://hlinkshowjump?jump=nextslide" => {
                Some((self.page + 1).min(self.indices.len()))
            }
            "ppaction://hlinkshowjump?jump=previousslide" => {
                Some(self.page.saturating_sub(1).max(1))
            }
            "" => return None,
            _ => None,
        };
        if slide.is_none() {
            self.issue(
                "unsupported_pptx_link",
                format!("Unsupported slide action: {action}"),
            );
        }
        slide.map(LinkTarget::Slide)
    }
    fn image(&self, blip: Node<'_, '_>) -> Result<(String, Vec<u8>, Option<String>)> {
        let load = |node: Node<'_, '_>| -> Result<(String, Vec<u8>)> {
            let id = rel_id(node, "embed")
                .or_else(|| rel_id(node, "link"))
                .context("picture has no image relationship")?;
            let rel = self.rels.get(id).context("image relationship is missing")?;
            ensure!(!rel.external, "linked external pictures are not downloaded");
            let data = self.package.data(&rel.target)?.to_vec();
            let ext = rel
                .target
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            ensure!(
                matches!(
                    ext.as_str(),
                    "png" | "jpg" | "jpeg" | "svg" | "gif" | "webp"
                ),
                "unsupported picture format: {ext}"
            );
            Ok((ext, data))
        };
        let svg = descendant(blip, "svgBlip")
            .map(load)
            .transpose()?
            .map(|(_, bytes)| String::from_utf8(bytes))
            .transpose()?;
        let (ext, data) = load(blip)?;
        let svg = if ext == "svg" {
            Some(String::from_utf8(data.clone())?)
        } else {
            svg
        };
        Ok((ext, data, svg))
    }
}

#[allow(clippy::too_many_arguments)]
fn read_slide(
    package: &Package,
    path: &str,
    page: usize,
    size: (f64, f64),
    indices: &BTreeMap<String, usize>,
    default_theme: &Theme,
    default_text: Option<Node<'_, '_>>,
    table_styles: &str,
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
        .map(|p| package.xml(&p).and_then(Theme::read))
        .transpose()?
        .unwrap_or_else(|| default_theme.clone());
    let master = master_doc.as_ref().map(|d| d.root_element());
    let layout = layout_doc.as_ref().map(|d| d.root_element());
    theme.apply_map(master.and_then(|m| child(m, "clrMap")));
    for node in [layout, Some(root)].into_iter().flatten() {
        theme.apply_map(child(node, "clrMapOvr").and_then(|n| child(n, "overrideClrMapping")));
    }
    let mut ctx = Context {
        package,
        rels: slide_rels.clone(),
        theme,
        indices,
        table_styles,
        page,
        part: path.into(),
        source: path.into(),
        targets: BTreeMap::new(),
        record_targets: false,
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
            let brush = child(background, "bgPr")
                .and_then(|n| ctx.theme.brush(n, None))
                .or_else(|| child(background, "bgRef").and_then(|n| ctx.theme.style_brush(n)));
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
    if let Some(timing) = child(root, "timing") {
        match animation::read(&ctx, timing, slide.elements.len()) {
            Ok(animation) => slide.animation = Some(animation),
            Err(error) => ctx.issue(
                "pptx_animation",
                format!("{error:#}; objects are emitted as a static slide."),
            ),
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

fn read_elements<'a>(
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
        if matches!(node.tag_name().name(), "nvGrpSpPr" | "grpSpPr" | "extLst") {
            continue;
        }
        if node.tag_name().name() == "AlternateContent" {
            let branch = children(node, "Choice")
                .find(|n| {
                    n.children().any(|c| {
                        matches!(c.tag_name().name(), "sp" | "pic" | "grpSp" | "graphicFrame")
                    })
                })
                .or_else(|| child(node, "Fallback"));
            if let Some(branch) = branch {
                read_elements(
                    ctx,
                    branch,
                    ancestors,
                    text_roots,
                    templates,
                    depth + 1,
                    out,
                )?;
            } else {
                ctx.issue(
                    "unsupported_pptx_object",
                    "Unsupported alternate content without a usable fallback",
                );
            }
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
            properties
                .and_then(|n| n.attribute("id"))
                .unwrap_or("unknown")
        );
        if properties.is_some_and(|n| boolean(n, "hidden", false)) {
            continue;
        }
        let placeholder = descendant(node, "ph");
        if templates && placeholder.is_some() {
            continue;
        }
        let mut layers = Vec::new();
        if let Some(ph) = placeholder {
            for ancestor in ancestors {
                let candidate = ancestor
                    .children()
                    .filter(|n| n.is_element() && n.tag_name().name() == "sp")
                    .find(|n| {
                        descendant(*n, "ph").is_some_and(|other| {
                            if let Some(index) = ph.attribute("idx") {
                                other.attribute("idx").unwrap_or("0") == index
                            } else {
                                other.attribute("type").unwrap_or("body")
                                    == ph.attribute("type").unwrap_or("body")
                            }
                        })
                    });
                if let Some(candidate) = candidate {
                    layers.push(candidate);
                }
            }
        }
        layers.push(node);
        let result = read_element(ctx, node, &layers, text_roots, depth);
        match result {
            Ok(mut elements) => {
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
                    ctx.targets
                        .insert(id.into(), (out.len()..out.len() + elements.len()).collect());
                }
                out.extend(elements);
            }
            Err(error) => ctx.issue("unsupported_pptx_object", format!("{error:#}")),
        }
    }
    Ok(())
}

fn read_element<'a>(
    ctx: &mut Context<'_>,
    node: Node<'a, 'a>,
    layers: &[Node<'a, 'a>],
    text_roots: &[Node<'a, 'a>],
    depth: usize,
) -> Result<Vec<Element>> {
    let name = node.tag_name().name();
    if name == "grpSp" {
        let props = child(node, "grpSpPr").context("group has no properties")?;
        let transform = child(props, "xfrm").context("group has no transform")?;
        let bounds = geometry::bounds(transform)?;
        let off = child(transform, "chOff").context("group has no child offset")?;
        let ext = child(transform, "chExt").context("group has no child extent")?;
        let content_bounds = Rect {
            x: number(off, "x", 0.) / 12700.,
            y: number(off, "y", 0.) / 12700.,
            width: number(ext, "cx", 0.) / 12700.,
            height: number(ext, "cy", 0.) / 12700.,
        };
        ensure!(
            content_bounds.width > 0. && content_bounds.height > 0.,
            "group child extent must be positive"
        );
        let mut elements = Vec::new();
        let record_targets = ctx.record_targets;
        ctx.record_targets = false;
        let result = read_elements(ctx, node, &[], text_roots, false, depth + 1, &mut elements);
        ctx.record_targets = record_targets;
        result?;
        return Ok(vec![Element::Group(ObjectGroup {
            bounds,
            content_bounds,
            rotation: number(transform, "rot", 0.) / 60_000.,
            opacity: 1.,
            effect: None,
            flip_x: boolean(transform, "flipH", false),
            flip_y: boolean(transform, "flipV", false),
            elements,
        })]);
    }
    ensure!(
        matches!(name, "sp" | "cxnSp" | "pic" | "graphicFrame"),
        "unsupported slide object: {name}"
    );
    let transform = layers
        .iter()
        .rev()
        .find_map(|n| {
            child(*n, "spPr")
                .and_then(|p| child(p, "xfrm"))
                .or_else(|| child(*n, "xfrm"))
        })
        .context("shape has no transform, including its layout/master")?;
    let bounds = geometry::bounds(transform)?;
    let mut elements = match name {
        "sp" | "cxnSp" => {
            let props: Vec<_> = layers.iter().filter_map(|n| child(*n, "spPr")).collect();
            let style = layers.iter().rev().find_map(|n| child(*n, "style"));
            let fill_node = props.iter().rev().find(|n| {
                n.children().any(|c| {
                    matches!(
                        c.tag_name().name(),
                        "solidFill" | "gradFill" | "noFill" | "blipFill" | "pattFill" | "grpFill"
                    )
                })
            });
            let fill = if let Some(p) = fill_node {
                ctx.theme.brush(*p, None)
            } else {
                style
                    .and_then(|n| child(n, "fillRef"))
                    .and_then(|n| ctx.theme.style_brush(n))
            };
            if let Some(p) = fill_node
                && p.children()
                    .any(|n| matches!(n.tag_name().name(), "blipFill" | "pattFill" | "grpFill"))
            {
                bail!("unsupported shape fill (picture, pattern, or group fill)");
            }
            let line = props.iter().rev().find_map(|n| child(*n, "ln"));
            let stroke = if let Some(line) = line {
                ctx.theme.stroke(line, None)
            } else {
                style
                    .and_then(|n| child(n, "lnRef"))
                    .and_then(|n| ctx.theme.style_stroke(n))
            };
            if let Some(line) = line
                && ["headEnd", "tailEnd"].iter().any(|name| {
                    child(line, name)
                        .is_some_and(|n| n.attribute("type").is_some_and(|v| v != "none"))
                })
            {
                ctx.issue(
                    "pptx_line_ends",
                    "Arrowhead decorations are not yet imported; the connector path is retained.",
                );
            }
            let geom = props
                .iter()
                .rev()
                .find_map(|p| child(*p, "custGeom").or_else(|| child(*p, "prstGeom")));
            let mut elements = if fill.is_some() || stroke.is_some() {
                geometry::shapes(geom, bounds, fill, stroke)?
            } else {
                Vec::new()
            };
            if child(node, "txBody").is_some() {
                elements.push(Element::Text(text::block(ctx, layers, text_roots, bounds)?));
            }
            if props.iter().any(|p| {
                child(*p, "effectLst").is_some_and(|e| e.children().any(|n| n.is_element()))
                    || child(*p, "scene3d").is_some()
                    || child(*p, "sp3d").is_some()
            }) {
                ctx.issue(
                    "pptx_effects",
                    "Shape shadows, glow, and 3D effects are not imported.",
                );
            }
            elements
        }
        "pic" => vec![picture(ctx, node, bounds)?],
        "graphicFrame" => {
            let data = child(node, "graphic")
                .and_then(|n| child(n, "graphicData"))
                .context("graphic frame has no data")?;
            if let Some(table) = child(data, "tbl") {
                vec![Element::Table(table::read(ctx, table, bounds)?)]
            } else {
                bail!(
                    "unsupported graphic frame: {}",
                    data.attribute("uri").unwrap_or("unknown")
                );
            }
        }
        _ => unreachable!(),
    };
    let rotation = number(transform, "rot", 0.) / 60_000.;
    let flip_x = boolean(transform, "flipH", false);
    let flip_y = boolean(transform, "flipV", false);
    if rotation.abs() > 0.00001 || flip_x || flip_y {
        elements = vec![Element::Group(ObjectGroup {
            bounds,
            content_bounds: bounds,
            rotation,
            opacity: 1.,
            effect: None,
            flip_x,
            flip_y,
            elements,
        })];
    }
    Ok(elements)
}

fn picture(ctx: &mut Context<'_>, node: Node<'_, '_>, bounds: Rect) -> Result<Element> {
    let fill = child(node, "blipFill").context("picture has no image fill")?;
    ensure!(
        child(fill, "tile").is_none(),
        "tiled pictures are unsupported"
    );
    let blip = child(fill, "blip").context("picture has no image reference")?;
    let (extension, bytes, svg) = ctx.image(blip)?;
    let crop = child(fill, "srcRect");
    let [l, t, r, b] = crop.map_or([0.; 4], |n| {
        [
            percent(n, "l", 0.),
            percent(n, "t", 0.),
            percent(n, "r", 0.),
            percent(n, "b", 0.),
        ]
    });
    ensure!(
        1. - l - r > 0. && 1. - t - b > 0.,
        "picture crop has no visible area"
    );
    let width = bounds.width / (1. - l - r);
    let height = bounds.height / (1. - t - b);
    let full = Rect {
        x: bounds.x - l * width,
        y: bounds.y - t * height,
        width,
        height,
    };
    let clip = if crop.is_some() {
        let mut p = geometry::rect_commands(bounds.width, bounds.height);
        for c in &mut p {
            match c {
                PathCommand::Move(p) | PathCommand::Line(p) => {
                    p[0] += l * width;
                    p[1] += t * height;
                }
                _ => {}
            }
        }
        Some(p)
    } else {
        None
    };
    let geom = child(node, "spPr").and_then(|n| child(n, "prstGeom"));
    let custom = child(node, "spPr").and_then(|n| child(n, "custGeom"));
    let rectangular = if let Some(custom) = custom {
        let shapes = geometry::shapes(Some(custom), bounds, None, None)?;
        matches!(shapes.as_slice(), [Element::Shape(shape)] if rectangle_path(&shape.commands, bounds.width, bounds.height))
    } else {
        geom.is_none_or(|g| g.attribute("prst") == Some("rect"))
    };
    ensure!(rectangular, "nonrectangular picture masks are unsupported");
    let alt = descendant(node, "cNvPr")
        .and_then(|n| n.attribute("descr"))
        .map(str::to_owned);
    if blip
        .children()
        .any(|n| n.is_element() && n.tag_name().name() != "extLst")
    {
        ctx.issue(
            "pptx_picture_effects",
            "Picture color/opacity effects are not imported.",
        );
    }
    Ok(Element::Picture {
        bounds: full,
        clip,
        extension,
        alt,
        svg,
        bytes,
    })
}

fn rectangle_path(commands: &[PathCommand], width: f64, height: f64) -> bool {
    let [
        PathCommand::Move(a),
        PathCommand::Line(b),
        PathCommand::Line(c),
        PathCommand::Line(d),
        PathCommand::Close,
    ] = commands
    else {
        return false;
    };
    let points = [a, b, c, d];
    let near = |a: f64, b: f64| (a - b).abs() < 0.001;
    [[0., 0.], [width, 0.], [width, height], [0., height]]
        .iter()
        .all(|corner| {
            points
                .iter()
                .any(|p| near(p[0], corner[0]) && near(p[1], corner[1]))
        })
        && (0..4).all(|i| {
            near(points[i][0], points[(i + 1) % 4][0]) || near(points[i][1], points[(i + 1) % 4][1])
        })
}
