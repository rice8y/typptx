//! Map the portable presentation model to OOXML through ooxmlsdk.
//! The SDK owns serialization, package parts, relationships and validation.
pub use package::write;
pub use read::read;

use crate::ir::{
    Brush, Bullet, Chart, ChartSource, Effect, Element, LinkTarget, MathBreakTarget, MathExpr,
    MathJustification, MathSettings, MathSize, MathStyle, Paragraph, PathCommand, Rect, Run,
    Stroke, Table, TextBlock, VectorShape,
};
use anyhow::{Result, ensure};
use ooxmlsdk::{
    parts::{presentation_document::PresentationDocument, slide_part::SlidePart},
    schemas::{a, p},
    sdk::{SdkPart, SdkType},
};

mod animation;
pub(crate) mod chart;
mod defaults;
mod drawing;
mod masters;
mod math;
mod package;
mod read;
mod table;
mod text;
mod xml;

#[derive(Default)]
struct Media {
    images:
        std::collections::HashMap<(&'static str, u64), Vec<ooxmlsdk::parts::image_part::ImagePart>>,
    charts: Vec<(ooxmlsdk::parts::extended_part::ExtendedPart, Vec<u8>)>,
}

impl Media {
    fn add<P: SdkPart>(
        &mut self,
        doc: &mut PresentationDocument,
        slide: &P,
        ext: &str,
        bytes: &[u8],
    ) -> Result<String> {
        use std::hash::{Hash, Hasher};
        let content_type = match ext {
            "jpg" | "jpeg" => "image/jpeg",
            "svg" => "image/svg+xml",
            _ => "image/png",
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hash);
        let candidates = self
            .images
            .entry((content_type, hash.finish()))
            .or_default();
        for image in candidates.iter() {
            // Compare bytes as well so a hash collision never substitutes an asset.
            if image.try_data(doc)? == Some(bytes) {
                return Ok(slide.create_relationship_to_part(doc, image.clone())?);
            }
        }
        let image = slide.add_image_part(doc, content_type)?;
        image.set_data(doc, bytes.to_vec())?;
        let relationship = slide.get_id_of_part(doc, &image)?.to_owned();
        candidates.push(image);
        Ok(relationship)
    }
}
#[derive(Default)]
struct Relationships {
    links: Vec<LinkTarget>,
    bullets: Vec<(Bullet, a::Blip)>,
}
impl Relationships {
    fn prepare_bullets<P: SdkPart>(
        &mut self,
        elements: &[Element],
        part: &P,
        doc: &mut PresentationDocument,
        media: &mut Media,
    ) -> Result<()> {
        for element in elements.iter().flat_map(Element::walk) {
            let paragraphs: Vec<_> = match element {
                Element::Text(t) => t.paragraphs.iter().collect(),
                Element::Table(t) => t.cells.iter().flat_map(|c| &c.paragraphs).collect(),
                _ => Vec::new(),
            };
            for bullet in paragraphs.iter().filter_map(|p| p.bullet.as_ref()) {
                let Bullet::Picture {
                    extension,
                    bytes,
                    svg,
                    ..
                } = bullet
                else {
                    continue;
                };
                if self.bullets.iter().any(|(b, _)| b == bullet) {
                    continue;
                }
                let png_rel = media.add(doc, part, extension, bytes)?;
                let svg_rel = svg
                    .as_ref()
                    .map(|svg| media.add(doc, part, "svg", svg.as_bytes()))
                    .transpose()?;
                self.bullets
                    .push((bullet.clone(), drawing::blip(&png_rel, svg_rel.as_deref())));
            }
        }
        Ok(())
    }
    fn bullet(&self, bullet: &Bullet) -> a::Blip {
        self.bullets
            .iter()
            .find(|(b, _)| b == bullet)
            .expect("picture bullets are registered before serializing text")
            .1
            .clone()
    }
    fn hyperlink(&mut self, target: &LinkTarget) -> a::HyperlinkOnClick {
        a::HyperlinkOnClick {
            id: Some(self.add(target)),
            action: matches!(target, LinkTarget::Slide(_))
                .then(|| "ppaction://hlinksldjump".into()),
            ..Default::default()
        }
    }
    fn add(&mut self, target: &LinkTarget) -> String {
        if let Some(index) = self.links.iter().position(|url| url == target) {
            return format!("link{}", index + 1);
        }
        self.links.push(target.clone());
        format!("link{}", self.links.len())
    }

    fn write<P: SdkPart>(
        &self,
        part: &P,
        doc: &mut PresentationDocument,
        slides: &[SlidePart],
    ) -> Result<()> {
        use anyhow::Context;
        for (index, target) in self.links.iter().enumerate() {
            let id = format!("link{}", index + 1);
            match target {
                LinkTarget::Url(url) => {
                    part.add_hyperlink_relationship(doc, id, url.clone())?;
                }
                LinkTarget::Slide(number) => {
                    let target = number
                        .checked_sub(1)
                        .and_then(|i| slides.get(i))
                        .context("internal link targets a nonexistent slide")?;
                    part.create_relationship_to_part_with_id(doc, target.clone(), id)?;
                }
            }
        }
        Ok(())
    }
}

fn textbox(block: &TextBlock, id: usize, rels: &mut Relationships) -> Result<p::ShapeTreeChoice> {
    let native = text::textbox(block, id, rels);
    if block
        .paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .any(|r| r.math.is_some())
    {
        let mut fallback = block.clone();
        for r in fallback.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
            r.math = None;
        }
        math_compatibility(&native, &text::textbox(&fallback, id, rels))
    } else {
        Ok(p::ShapeTreeChoice::Shape(Box::new(native)))
    }
}
fn table_element(table: &Table, id: usize, rels: &mut Relationships) -> Result<p::ShapeTreeChoice> {
    let native = table::table(table, id, rels);
    if table
        .cells
        .iter()
        .flat_map(|c| &c.paragraphs)
        .flat_map(|p| &p.runs)
        .any(|r| r.math.is_some())
    {
        let mut fallback = table.clone();
        for r in fallback
            .cells
            .iter_mut()
            .flat_map(|c| &mut c.paragraphs)
            .flat_map(|p| &mut p.runs)
        {
            r.math = None;
        }
        math_compatibility(&native, &table::table(&fallback, id, rels))
    } else {
        Ok(p::ShapeTreeChoice::GraphicFrame(Box::new(native)))
    }
}
fn math_compatibility<T: SdkType>(native: &T, fallback: &T) -> Result<p::ShapeTreeChoice> {
    use ooxmlsdk::{common::XmlNamespace as N, namespaces::XmlKnownNamespace as K, schemas::mc};
    let mut native_bytes = Vec::new();
    native.write_to(&mut native_bytes)?;
    let mut fallback_bytes = Vec::new();
    fallback.write_to(&mut fallback_bytes)?;
    Ok(p::ShapeTreeChoice::AlternateContent(Box::new(
        mc::AlternateContent {
            xmlns: vec![N::known(K::Mc)],
            alternate_content_choice: vec![
                mc::AlternateContentChoice::Choice(Box::new(mc::Choice {
                    xmlns: vec![N::known(K::A14)],
                    requires: vec![N::known(K::A14)],
                    xml_children: vec![native_bytes.into_boxed_slice()],
                    ..Default::default()
                })),
                mc::AlternateContentChoice::Fallback(Box::new(mc::Fallback {
                    xml_children: vec![fallback_bytes.into_boxed_slice()],
                    ..Default::default()
                })),
            ],
            ..Default::default()
        },
    )))
}
fn emu(points: f64) -> i64 {
    (points * 12700.).round() as i64
}
fn centipt(points: f64) -> i64 {
    (points * 100.).round() as i64
}

fn element_node<P: SdkPart>(
    element: &Element,
    next_id: &mut usize,
    rels: &mut Relationships,
    doc: &mut PresentationDocument,
    slide_part: &P,
    media: &mut Media,
) -> Result<p::ShapeTreeChoice> {
    if let Element::Linked { target, element } = element {
        if let Element::Group(group) = element.as_ref() {
            // Cropped pictures and transformed paths own their actual visible
            // geometry. A group-wide link would also activate clipped margins.
            let mut group = group.clone();
            group.elements = group
                .elements
                .into_iter()
                .map(|element| Element::Linked {
                    target: target.clone(),
                    element: Box::new(element),
                })
                .collect();
            return element_node(
                &Element::Group(group),
                next_id,
                rels,
                doc,
                slide_part,
                media,
            );
        }
        // Office equation compatibility branches do not have a shared cNvPr;
        // give those branches a native group to own their hyperlink.
        let mut node = element_node(element, next_id, rels, doc, slide_part, media)?;
        if matches!(node, p::ShapeTreeChoice::AlternateContent(_)) {
            node = element_node(
                &Element::group(vec![(**element).clone()]),
                next_id,
                rels,
                doc,
                slide_part,
                media,
            )?;
        }
        let properties = match &mut node {
            p::ShapeTreeChoice::Shape(s) => {
                &mut s.non_visual_shape_properties.non_visual_drawing_properties
            }
            p::ShapeTreeChoice::Picture(p) => {
                &mut p
                    .non_visual_picture_properties
                    .non_visual_drawing_properties
            }
            p::ShapeTreeChoice::GroupShape(g) => {
                &mut g
                    .non_visual_group_shape_properties
                    .non_visual_drawing_properties
            }
            p::ShapeTreeChoice::GraphicFrame(g) => {
                &mut g
                    .non_visual_graphic_frame_properties
                    .non_visual_drawing_properties
            }
            _ => unreachable!("native linked object has drawing properties"),
        };
        properties.hyperlink_on_click = Some(Box::new(rels.hyperlink(target)));
        return Ok(node);
    }
    let nonlinear = match element {
        Element::Shape(s) => {
            s.fill
                .as_ref()
                .is_some_and(crate::graphics::gradients::nonlinear)
                || s.stroke
                    .as_ref()
                    .is_some_and(|s| crate::graphics::gradients::nonlinear(&s.paint))
        }
        Element::Table(t) => t.cells.iter().any(|c| {
            c.fill
                .as_ref()
                .is_some_and(crate::graphics::gradients::nonlinear)
        }),
        _ => false,
    };
    if nonlinear {
        return element_node(
            &crate::graphics::gradients::expand(element.clone()),
            next_id,
            rels,
            doc,
            slide_part,
            media,
        );
    }
    let id = *next_id;
    *next_id += 1;
    match element {
        Element::Linked { .. } => unreachable!("links are attached above"),
        Element::Group(g) => {
            let mut children = Vec::new();
            for child in &g.elements {
                let child = element_node(child, next_id, rels, doc, slide_part, media)?;
                children.push(match child {
                    p::ShapeTreeChoice::Shape(v) => p::GroupShapeChoice::Shape(v),
                    p::ShapeTreeChoice::GroupShape(v) => p::GroupShapeChoice::GroupShape(v),
                    p::ShapeTreeChoice::GraphicFrame(v) => p::GroupShapeChoice::GraphicFrame(v),
                    p::ShapeTreeChoice::ConnectionShape(v) => {
                        p::GroupShapeChoice::ConnectionShape(v)
                    }
                    p::ShapeTreeChoice::Picture(v) => p::GroupShapeChoice::Picture(v),
                    p::ShapeTreeChoice::ContentPart(v) => p::GroupShapeChoice::ContentPart(v),
                    p::ShapeTreeChoice::AlternateContent(v) => {
                        p::GroupShapeChoice::AlternateContent(v)
                    }
                });
            }
            Ok(p::ShapeTreeChoice::GroupShape(Box::new(p::GroupShape {
                non_visual_group_shape_properties: Box::new(p::NonVisualGroupShapeProperties {
                    non_visual_drawing_properties: Box::new(drawing::properties(
                        id,
                        format!("Group {id}"),
                        None,
                    )),
                    ..Default::default()
                }),
                group_shape_properties: Box::new(p::GroupShapeProperties {
                    group_shape_properties_choice2: if let Some(effect) = &g.effect {
                        Some(p::GroupShapePropertiesChoice2::EffectList(Box::new(
                            drawing::effect(effect),
                        )))
                    } else {
                        (g.opacity < 1.).then(|| {
                            p::GroupShapePropertiesChoice2::EffectDag(Box::new(a::EffectDag {
                                r#type: Some(drawing::enumeration("tree")),
                                effect_dag_choice: vec![a::EffectDagChoice::AlphaModulationFixed(
                                    a::AlphaModulationFixed {
                                        amount: Some(drawing::percentage(g.opacity)),
                                    },
                                )],
                                ..Default::default()
                            }))
                        })
                    },
                    transform_group: Some(Box::new(a::TransformGroup {
                        offset: drawing::transform(g.bounds).offset,
                        extents: drawing::transform(g.bounds).extents,
                        child_offset: Some(a::ChildOffset {
                            x: drawing::coordinate(g.content_bounds.x),
                            y: drawing::coordinate(g.content_bounds.y),
                        }),
                        child_extents: Some(a::ChildExtents {
                            cx: drawing::coordinate(g.content_bounds.width.max(0.01)),
                            cy: drawing::coordinate(g.content_bounds.height.max(0.01)),
                        }),
                        rotation: (g.rotation != 0.)
                            .then_some((g.rotation * 60000.).round() as i32),
                        horizontal_flip: g.flip_x.then(|| true.into()),
                        vertical_flip: g.flip_y.then(|| true.into()),
                        ..Default::default()
                    })),
                    ..Default::default()
                }),
                group_shape_choice: children,
                ..Default::default()
            })))
        }
        Element::Text(block) => textbox(block, id, rels),
        Element::Table(table) => table_element(table, id, rels),
        Element::Chart(chart) => chart::write(chart, id, doc, slide_part, media),
        Element::Shape(shape) => Ok(p::ShapeTreeChoice::Shape(Box::new(drawing::vector(
            shape, id,
        )))),
        Element::Picture {
            bounds,
            extension,
            bytes,
            clip,
            svg,
            alt,
        } => {
            let rel = media.add(doc, slide_part, extension, bytes)?;
            let svg_rel = svg
                .as_ref()
                .map(|svg| media.add(doc, slide_part, "svg", svg.as_bytes()))
                .transpose()?;
            let mut picture = drawing::picture(id, *bounds, &rel, svg_rel.as_deref(), None);
            picture
                .non_visual_picture_properties
                .non_visual_drawing_properties
                .description = alt.clone();
            if let Some(commands) = clip {
                // Office stretches a picture into the geometry's visible bounds.
                // Crop the source image to that rectangle before applying a mask.
                let points: Vec<_> = commands
                    .iter()
                    .flat_map(|c| match c {
                        PathCommand::Move(p) | PathCommand::Line(p) => vec![*p],
                        PathCommand::Cubic(p) => p.to_vec(),
                        PathCommand::Close => vec![],
                    })
                    .collect();
                let left = points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
                let top = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                let right = points
                    .iter()
                    .map(|p| p[0])
                    .fold(f64::NEG_INFINITY, f64::max);
                let bottom = points
                    .iter()
                    .map(|p| p[1])
                    .fold(f64::NEG_INFINITY, f64::max);
                ensure!(right > left && bottom > top, "empty picture clipping path");
                let cropped = Rect {
                    x: bounds.x + left,
                    y: bounds.y + top,
                    width: right - left,
                    height: bottom - top,
                };
                let mut commands = commands.clone();
                for cmd in &mut commands {
                    let adjust = |p: &mut [f64; 2]| {
                        p[0] -= left;
                        p[1] -= top;
                    };
                    match cmd {
                        PathCommand::Move(p) | PathCommand::Line(p) => adjust(p),
                        PathCommand::Cubic(p) => p.iter_mut().for_each(adjust),
                        PathCommand::Close => {}
                    }
                }
                picture.blip_fill.as_mut().unwrap().source_rectangle = Some(a::SourceRectangle {
                    left: Some(drawing::percentage(left / bounds.width)),
                    top: Some(drawing::percentage(top / bounds.height)),
                    right: Some(drawing::percentage(1. - right / bounds.width)),
                    bottom: Some(drawing::percentage(1. - bottom / bounds.height)),
                    ..Default::default()
                });
                picture.shape_properties.transform2_d = Some(Box::new(drawing::transform(cropped)));
                let geometry = drawing::vector(
                    &VectorShape {
                        bounds: cropped,
                        commands,
                        fill: Some(Brush::Solid {
                            color: [0, 0, 0, 255],
                        }),
                        stroke: None,
                    },
                    id,
                );
                picture.shape_properties.shape_properties_choice1 =
                    geometry.shape_properties.shape_properties_choice1;
            }
            Ok(p::ShapeTreeChoice::Picture(Box::new(picture)))
        }
        Element::Drawing { bounds, svg, png }
        | Element::MathSvg {
            bounds, svg, png, ..
        } => {
            let png_rel = media.add(doc, slide_part, "png", png)?;
            let svg_rel = media.add(doc, slide_part, "svg", svg.as_bytes())?;
            let equation = if let Element::MathSvg { source_id, .. } = element {
                Some(source_id.as_str())
            } else {
                None
            };
            Ok(p::ShapeTreeChoice::Picture(Box::new(drawing::picture(
                id,
                *bounds,
                &png_rel,
                Some(&svg_rel),
                equation,
            ))))
        }
    }
}

fn namespaces() -> Vec<ooxmlsdk::common::XmlNamespace> {
    use ooxmlsdk::{common::XmlNamespace as N, namespaces::XmlKnownNamespace as K};
    vec![N::known(K::P), N::known(K::A), N::known(K::R)]
}
