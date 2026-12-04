//! Read package relationships and resolve slide inheritance into the shared IR.

use objects::{read_element, read_elements};
use pictures::{picture, stretched_picture};
use slide::read_slide;

use crate::ir::{
    Brush, ChartData, ChartSource, Diagnostic, Element, EmbeddedFont, LinkTarget, ObjectGroup,
    PageStyle, PathCommand, Presentation, Rect, Slide, VectorShape,
};
use anyhow::{Context as _, Result, bail, ensure};
use package::{
    Package, Relationships, boolean, child, children, coordinate, descendant, number, parse,
    percent, rel_id, related, supported_element,
};
use roxmltree::Node;
use std::collections::{BTreeMap, BTreeSet};
use theme::Theme;

mod animation;
mod chart;
mod chart_drawing;
mod context;
mod diagram;
mod geometry;
mod inheritance;
mod line_ends;
mod math;
mod mce;
mod metafile;
mod objects;
mod package;
mod picture_effects;
mod pictures;
mod slide;
mod table;
mod text;
mod theme;
mod transforms;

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
        template_slots: 0,
        has_template_picture: false,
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
    template_slots: usize,
    has_template_picture: bool,
    inherited_animation_parts: BTreeSet<String>,
    diagnostics: &'a mut Vec<Diagnostic>,
}
