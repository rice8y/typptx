//! Read package relationships and resolve slide inheritance into the shared IR.
mod animation;
mod chart;
mod chart_drawing;
mod diagram;
mod geometry;
mod inheritance;
mod line_ends;
mod math;
mod mce;
mod metafile;
mod package;
mod picture_effects;
mod table;
mod text;
mod theme;
mod transforms;

use crate::ir::*;
use anyhow::{Context as _, Result, bail, ensure};
use package::*;
use roxmltree::Node;
use std::collections::{BTreeMap, BTreeSet};
use theme::Theme;

pub(super) fn update_chart_workbook(
    bytes: &[u8],
    old: &[ChartData],
    new: &mut [ChartData],
    date1904: bool,
) -> Result<Vec<u8>> {
    chart::update_workbook(bytes, old, new, date1904)
}

pub(super) fn chart_preview(source: &ChartSource, bounds: Rect) -> Result<Vec<Element>> {
    let package = Package::from_chart(source)?;
    let rels = package.relationships(&source.root)?;
    let mut theme = Theme::default();
    theme.apply_override(&package, &rels)?;
    let mut diagnostics = Vec::new();
    let indices = BTreeMap::new();
    let mut ctx = Context {
        package: &package,
        rels,
        theme,
        indices: &indices,
        table_styles: "",
        parts: vec![],
        page: 1,
        slide_number: 1,
        part: source.root.clone(),
        source: source.root.clone(),
        targets: BTreeMap::new(),
        record_targets: false,
        inherited_animation_parts: BTreeSet::new(),
        diagnostics: &mut diagnostics,
    };
    let xml = package.xml(&source.root)?;
    let xml = chart::complete_workbook(&mut ctx, &xml)?;
    let doc = parse(&xml)?;
    let result = chart::preview(&mut ctx, doc.root_element(), bounds)?;
    ensure!(
        diagnostics
            .iter()
            .all(|d| !d.code.starts_with("unsupported_")),
        "unsupported native chart preview: {diagnostics:?}"
    );
    Ok(result)
}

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
        supported_element(doc.root_element())
            && doc.root_element().tag_name().name() == "presentation",
        "package is not a PowerPoint presentation"
    );
    let rels = package.relationships(&path)?;
    let (width, height) = child(doc.root_element(), "sldSz")
        .map(|size| {
            (
                number(size, "cx", 0.) / 12700.,
                number(size, "cy", 0.) / 12700.,
            )
        })
        .unwrap_or((720., 540.));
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
            !rel.external && rel.is_type("slide"),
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
        .map(|p| Theme::read(&package, &p))
        .transpose()?
        .unwrap_or_default();
    let properties_xml = related(&rels, "presProps")
        .map(|path| package.xml(&path))
        .transpose()?;
    let properties = properties_xml.as_deref().map(parse).transpose()?;
    let show_animations = properties
        .as_ref()
        .and_then(|doc| child(doc.root_element(), "showPr"))
        .is_none_or(|show| boolean(show, "showAnimation", true));
    let mut presentation = Presentation {
        schema_version: 23,
        slides: Vec::new(),
        diagnostics: Vec::new(),
        fonts: Vec::new(),
        math_settings: properties
            .as_ref()
            .map(|doc| math::settings(doc.root_element()))
            .transpose()?
            .flatten(),
    };
    for (page, path) in slides.iter().enumerate() {
        let slide = read_slide(
            &package,
            path,
            page + 1,
            number(doc.root_element(), "firstSlideNum", 1.) as i64 + page as i64,
            (width, height),
            &indices,
            &default_theme,
            child(doc.root_element(), "defaultTextStyle"),
            &table_styles,
            show_animations,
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
    parts: Vec<(&'a str, &'a str)>,
    page: usize,
    slide_number: i64,
    part: String,
    source: String,
    targets: BTreeMap<String, Vec<usize>>,
    record_targets: bool,
    inherited_animation_parts: BTreeSet<String>,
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
    fn check_gradient(&mut self, node: Node<'_, '_>) {
        if let Some(path) = child(node, "gradFill")
            .or_else(|| (node.tag_name().name() == "gradFill").then_some(node))
            .and_then(|n| child(n, "path"))
        {
            if path.attribute("path").is_some_and(|p| p != "circle") {
                self.issue(
                    "unsupported_pptx_gradient",
                    "Non-circular path gradients cannot be represented by a native Typst radial fill and are omitted.",
                );
            }
            if theme::gradient_center(child(path, "fillToRect"))
                .iter()
                .any(|v| !(0.0..=1.0).contains(v))
            {
                self.issue("unsupported_pptx_gradient", "A path-gradient focus outside the frame is unsupported by native Typst gradients; the fill is omitted without moving its focus.");
            }
        }
    }
    fn style_brush(&mut self, reference: Node<'_, '_>) -> Option<Brush> {
        let (xml, color) = self.theme.style_fill(reference)?;
        let doc = parse(&xml).ok()?;
        let entry = doc.root_element().children().find(|n| n.is_element())?;
        self.check_gradient(entry);
        self.theme.brush(entry, color)
    }
    fn check_effects(&mut self, layers: &[Node<'_, '_>]) {
        let properties: Vec<_> = layers
            .iter()
            .filter_map(|n| child(*n, "spPr").or_else(|| child(*n, "grpSpPr")))
            .collect();
        // An explicit empty effect list clears inherited/theme effects.
        let effects = properties
            .iter()
            .rev()
            .find_map(|p| child(*p, "effectLst").or_else(|| child(*p, "effectDag")));
        let has_effects = effects.map_or_else(
            || {
                layers
                    .iter()
                    .rev()
                    .find_map(|n| child(*n, "style").and_then(|s| child(s, "effectRef")))
                    .is_some_and(|reference| self.theme.style_has_effects(reference))
            },
            |effects| effects.children().any(|n| n.is_element()),
        );
        if has_effects
            || properties
                .iter()
                .any(|p| child(*p, "scene3d").is_some() || child(*p, "sp3d").is_some())
        {
            self.effect_issue();
        }
    }
    fn check_property_effects(&mut self, properties: &[Node<'_, '_>]) {
        let effects = properties
            .iter()
            .rev()
            .find_map(|p| child(*p, "effectLst").or_else(|| child(*p, "effectDag")));
        let extrusion = properties
            .iter()
            .rev()
            .find_map(|p| child(*p, "sp3d").or_else(|| child(*p, "flatTx")));
        if effects.is_some_and(|n| n.children().any(|n| n.is_element()))
            || extrusion.is_some_and(|n| n.tag_name().name() == "sp3d")
            || properties
                .iter()
                .any(|p| child(*p, "scene3d").is_some() || child(*p, "cell3D").is_some())
        {
            self.effect_issue();
        }
    }
    fn effect_issue(&mut self) {
        if !self
            .diagnostics
            .iter()
            .any(|d| d.code == "pptx_effects" && d.source_id == self.source)
        {
            self.issue("pptx_effects", "Shadows, glow, and 3D effects are not imported into Typst; underlying content is retained without those effects.");
        }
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
    fn image(&mut self, blip: Node<'_, '_>) -> Result<(String, Vec<u8>, Option<String>)> {
        self.image_from(blip, None)
    }
    fn image_from(
        &mut self,
        blip: Node<'_, '_>,
        source_part: Option<&str>,
    ) -> Result<(String, Vec<u8>, Option<String>)> {
        let part = source_part.unwrap_or_else(|| {
            self.parts
                .iter()
                .find(|(xml, _)| std::ptr::eq(*xml, blip.document().input_text()))
                .map_or(self.part.as_str(), |(_, path)| *path)
        });
        let inherited;
        let rels = if part == self.part {
            &self.rels
        } else {
            inherited = self.package.relationships(part)?;
            &inherited
        };
        let load = |node: Node<'_, '_>| -> Result<(String, Vec<u8>)> {
            let id = rel_id(node, "embed")
                .or_else(|| rel_id(node, "link"))
                .context("picture has no image relationship")?;
            let rel = rels.get(id).context("image relationship is missing")?;
            ensure!(!rel.external, "linked external pictures are not downloaded");
            let data = self.package.data(&rel.target)?.to_vec();
            let mut ext = rel
                .target
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if let Some(kind) = self.package.content_type(&rel.target) {
                ext = match kind.to_ascii_lowercase().as_str() {
                    "image/svg+xml" => "svg",
                    "image/png" => "png",
                    "image/jpeg" => "jpg",
                    "image/gif" => "gif",
                    "image/webp" => "webp",
                    "image/tiff" => "tiff",
                    "image/emf" | "image/x-emf" => "emf",
                    "image/wmf" | "image/x-wmf" => "wmf",
                    _ => &ext,
                }
                .into();
            }
            // Office accepts mislabeled media parts (e.g. JPEG bytes in .png).
            // Typst selects its decoder by suffix, so preserve the bytes but
            // name the extracted asset after its actual encoding.
            if let Ok(format) = image::guess_format(&data) {
                ext = format.extensions_str()[0].into();
            }
            Ok((ext, data))
        };
        let svg = descendant(blip, "svgBlip")
            .map(load)
            .transpose()?
            .map(|(_, bytes)| String::from_utf8(bytes))
            .transpose()?;
        let (mut ext, mut data) = load(blip)?;
        let svg = if let Some(svg) = svg {
            Some(svg)
        } else if matches!(ext.as_str(), "emf" | "wmf") {
            let (svg, warnings) = metafile::convert(&data)?;
            for warning in warnings {
                self.issue("unsupported_pptx_metafile", warning);
            }
            Some(svg)
        } else if matches!(ext.as_str(), "tif" | "tiff") {
            let decoded = image::load_from_memory_with_format(&data, image::ImageFormat::Tiff)?;
            let mut output = std::io::Cursor::new(Vec::new());
            decoded.write_to(&mut output, image::ImageFormat::Png)?;
            ext = "png".into();
            data = output.into_inner();
            None
        } else if ext == "svg" {
            Some(String::from_utf8(data.clone())?)
        } else {
            svg
        };
        ensure!(
            svg.is_some() || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp"),
            "unsupported picture format: {ext}"
        );
        Ok((ext, data, svg))
    }
}

#[allow(clippy::too_many_arguments)]
fn read_slide(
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

fn read_element<'a>(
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
        return Ok(vec![Element::Group(transforms::group(ObjectGroup {
            bounds,
            content_bounds,
            rotation: number(transform, "rot", 0.) / 60_000.,
            opacity: 1.,
            effect: None,
            flip_x: boolean(transform, "flipH", false),
            flip_y: boolean(transform, "flipV", false),
            elements,
        }))]);
    }
    ensure!(
        matches!(name, "sp" | "cxnSp" | "pic" | "graphicFrame"),
        "unsupported slide object: {name}"
    );
    let transform = layers.iter().rev().find_map(|n| {
        child(*n, "spPr")
            .and_then(|p| child(p, "xfrm"))
            .or_else(|| child(*n, "xfrm"))
    });
    // Chart Drawing anchors supply the frame even when spPr omits xfrm.
    // An optional xfrm still supplies rotation and reflection.
    let bounds = match anchor_bounds {
        Some(bounds) => bounds,
        None => geometry::bounds(
            transform.context("shape has no transform, including its layout/master")?,
        )?,
    };
    let mut elements = match name {
        "sp" | "cxnSp" => {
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
            let geom = props
                .iter()
                .rev()
                .find_map(|p| child(*p, "custGeom").or_else(|| child(*p, "prstGeom")));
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
            elements
        }
        "pic" => {
            let fill = child(node, "blipFill").context("picture has no image fill")?;
            let properties = child(node, "spPr");
            let geom =
                properties.and_then(|n| child(n, "custGeom").or_else(|| child(n, "prstGeom")));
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
            elements
        }
        "graphicFrame" => {
            let data = child(node, "graphic")
                .and_then(|n| child(n, "graphicData"))
                .context("graphic frame has no data")?;
            if let Some(table) = child(data, "tbl") {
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
            }
        }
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

fn transform_elements(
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

fn picture(
    ctx: &mut Context<'_>,
    node: Node<'_, '_>,
    fill: Node<'_, '_>,
    geometry: Option<Node<'_, '_>>,
    bounds: Rect,
    source_part: Option<&str>,
    transform: Option<Node<'_, '_>>,
) -> Result<Element> {
    ensure!(
        child(fill, "tile").is_none() && child(fill, "stretch").is_some(),
        "tiled pictures are unsupported"
    );
    stretched_picture(ctx, node, fill, geometry, bounds, source_part, transform)
}

// Picture chart markers use one stretched image even when their blipFill
// contains tile settings. Ordinary shape and picture fills validate that mode
// in `picture` before reaching this shared crop/effect implementation.
fn stretched_picture(
    ctx: &mut Context<'_>,
    node: Node<'_, '_>,
    fill: Node<'_, '_>,
    geometry: Option<Node<'_, '_>>,
    bounds: Rect,
    source_part: Option<&str>,
    transform: Option<Node<'_, '_>>,
) -> Result<Element> {
    let offsets = |n| {
        [
            percent(n, "l", 0.),
            percent(n, "t", 0.),
            percent(n, "r", 0.),
            percent(n, "b", 0.),
        ]
    };
    let [fl, ft, fr, fb] = child(fill, "stretch")
        .and_then(|n| child(n, "fillRect"))
        .map_or([0.; 4], offsets);
    ensure!(
        1. - fl - fr > 0. && 1. - ft - fb > 0.,
        "picture fill rectangle has no visible area"
    );
    let blip = child(fill, "blip").context("picture has no image reference")?;
    let (mut extension, mut bytes, svg) = ctx.image_from(blip, source_part)?;
    picture_effects::apply(ctx, blip, &mut extension, &mut bytes, svg.as_deref())?;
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
    let shapes = geometry::shapes(
        geometry,
        bounds,
        Some(Brush::Solid {
            color: [0, 0, 0, 255],
        }),
        None,
    )?;
    let mut mask: Vec<_> = shapes
        .into_iter()
        .filter_map(|s| match s {
            Element::Shape(s) if s.fill.is_some() => Some(s.commands),
            _ => None,
        })
        .flatten()
        .collect();
    let rotation = transform
        .filter(|_| !boolean(fill, "rotWithShape", true))
        .map_or(0., |t| {
            let reflection = boolean(t, "flipH", false) != boolean(t, "flipV", false);
            number(t, "rot", 0.) / 60_000. * if reflection { -1. } else { 1. }
        });
    let mut paint_bounds = bounds;
    if rotation.abs() > 1e-8 {
        let (sin, cos) = rotation.to_radians().sin_cos();
        paint_bounds.width = bounds.width * cos.abs() + bounds.height * sin.abs();
        paint_bounds.height = bounds.width * sin.abs() + bounds.height * cos.abs();
        paint_bounds.x += (bounds.width - paint_bounds.width) / 2.;
        paint_bounds.y += (bounds.height - paint_bounds.height) / 2.;
        let rotate = |p: &mut [f64; 2]| {
            let (x, y) = (p[0] - bounds.width / 2., p[1] - bounds.height / 2.);
            *p = [
                cos * x - sin * y + paint_bounds.width / 2.,
                sin * x + cos * y + paint_bounds.height / 2.,
            ];
        };
        for command in &mut mask {
            match command {
                PathCommand::Move(p) | PathCommand::Line(p) => rotate(p),
                PathCommand::Cubic(points) => points.iter_mut().for_each(rotate),
                PathCommand::Close => {}
            }
        }
    }
    let width = paint_bounds.width * (1. - fl - fr) / (1. - l - r);
    let height = paint_bounds.height * (1. - ft - fb) / (1. - t - b);
    let full = Rect {
        x: paint_bounds.x + fl * paint_bounds.width - l * width,
        y: paint_bounds.y + ft * paint_bounds.height - t * height,
        width,
        height,
    };
    let rectangular = rectangle_path(&mask, paint_bounds.width, paint_bounds.height);
    // Source cropping is stretched into fillRect, so neither the cropped
    // source pixels nor the picture geometry may paint into its margins.
    if [fl, ft, fr, fb].iter().any(|v| *v > 0.) {
        let (left, top) = (
            fl.max(0.) * paint_bounds.width,
            ft.max(0.) * paint_bounds.height,
        );
        let (right, bottom) = (
            (1. - fr.max(0.)) * paint_bounds.width,
            (1. - fb.max(0.)) * paint_bounds.height,
        );
        if rectangular {
            mask = vec![
                PathCommand::Move([left, top]),
                PathCommand::Line([right, top]),
                PathCommand::Line([right, bottom]),
                PathCommand::Line([left, bottom]),
                PathCommand::Close,
            ];
        } else {
            use crate::geometry::paths;
            let path = paths::shape_path(&VectorShape {
                bounds: paint_bounds,
                commands: mask,
                fill: None,
                stroke: None,
            })
            .context("empty picture mask")?;
            let crop = vec![vec![
                [left, top],
                [right, top],
                [right, bottom],
                [left, bottom],
            ]];
            let clipped = paths::intersect(&paths::contours(&path), &crop);
            mask = paths::clip_commands(
                &clipped,
                Rect {
                    x: 0.,
                    y: 0.,
                    ..paint_bounds
                },
            )
            .unwrap_or_default();
        }
    }
    let clip = if crop.is_some() || [fl, ft, fr, fb].iter().any(|v| *v != 0.) || !rectangular {
        let offset = |p: &mut [f64; 2]| {
            p[0] += paint_bounds.x - full.x;
            p[1] += paint_bounds.y - full.y;
        };
        for command in &mut mask {
            match command {
                PathCommand::Move(p) | PathCommand::Line(p) => offset(p),
                PathCommand::Cubic(points) => points.iter_mut().for_each(offset),
                PathCommand::Close => {}
            }
        }
        Some(mask)
    } else {
        None
    };
    let alt = descendant(node, "cNvPr")
        .and_then(|n| n.attribute("descr"))
        .map(str::to_owned);
    let picture = Element::Picture {
        bounds: full,
        clip,
        extension,
        alt,
        svg,
        bytes,
    };
    if rotation.abs() > 1e-8 {
        // The shape still rotates its mask and border. Counter-rotate only
        // the picture, whose stretch frame is the rotated shape's bounding box.
        Ok(Element::Group(ObjectGroup {
            bounds,
            content_bounds: bounds,
            rotation: -rotation,
            opacity: 1.,
            effect: None,
            flip_x: false,
            flip_y: false,
            elements: vec![picture],
        }))
    } else {
        Ok(picture)
    }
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
