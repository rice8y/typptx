//! Share semantic page decorations without moving repeated body content or
//! changing paint order. Slide elements stay complete in the portable model.
use super::{Media, Relationships, defaults, drawing, element_node, namespaces};
use crate::ir::{Animation, Effect, Element, Presentation, Rect};
use anyhow::{Result, ensure};
use ooxmlsdk::{
    parts::{
        presentation_document::PresentationDocument, presentation_part::PresentationPart,
        slide_layout_part::SlideLayoutPart, slide_master_part::SlideMasterPart,
        slide_part::SlidePart, theme_part::ThemePart,
    },
    schemas::p,
};
use std::collections::BTreeSet;

pub(super) struct Plan {
    masters: Vec<Master>,
    pub slides: Vec<SlidePlan>,
}

struct Master {
    background: Option<[u8; 4]>,
    elements: Vec<Element>,
}

pub(super) struct SlidePlan {
    pub master: usize,
    pub inherited_background: bool,
    pub inherited: Vec<bool>,
    pub animation: Option<Animation>,
}

impl Plan {
    pub fn new(presentation: &Presentation) -> Result<Self> {
        // A changing header, slide counter, or overlay is slide content. Text
        // can be shared only when the same object occurs on distinct logical
        // slides; repeated overlays alone are not evidence of a common label.
        let candidates: Vec<Vec<(usize, Element)>> = presentation
            .slides
            .iter()
            .map(|slide| {
                slide.page_style.as_ref().map_or_else(Vec::new, |style| {
                    style
                        .decorations
                        .iter()
                        .filter_map(|&i| {
                            let element = slide.elements.get(i)?;
                            slide
                                .animation
                                .as_ref()
                                .is_none_or(|animation| {
                                    animation.steps.iter().all(|step| step.visible.contains(&i))
                                })
                                .then(|| (i, element.visual_key()))
                        })
                        .collect()
                })
            })
            .collect();
        let mut plan = Self {
            masters: Vec::new(),
            slides: Vec::new(),
        };
        let logical_slides = presentation
            .slides
            .iter()
            .filter_map(|s| s.page_style.as_ref())
            .map(|s| s.source_slide)
            .collect::<BTreeSet<_>>()
            .len();
        for (slide_index, slide) in presentation.slides.iter().enumerate() {
            if let Some(style) = &slide.page_style {
                ensure!(
                    style.decorations.iter().all(|&i| i < slide.elements.len()),
                    "page decoration is outside the slide"
                );
            }
            let mut eligible = vec![false; slide.elements.len()];
            for (i, key) in &candidates[slide_index] {
                let text = key.walk().any(|e| {
                    matches!(
                        e,
                        Element::Text(_) | Element::Table(_) | Element::MathSvg { .. }
                    )
                });
                let matching_slides = presentation
                    .slides
                    .iter()
                    .zip(&candidates)
                    .filter(|(_, objects)| objects.iter().any(|(_, candidate)| candidate == key))
                    .filter_map(|(other, _)| other.page_style.as_ref().map(|s| s.source_slide))
                    .collect::<BTreeSet<_>>()
                    .len();
                // Unique graphics can also be dynamic: for example, a
                // progress bar whose width changes on every slide.
                let shared = matching_slides >= 2 || (!text && logical_slides == 1);
                eligible[*i] = shared;
            }
            let bounds: Vec<_> = slide.elements.iter().map(paint_bounds).collect();
            let mut inherited = vec![false; slide.elements.len()];
            for i in 0..slide.elements.len() {
                // Master shapes are painted behind all slide shapes. Keep a
                // foreground decoration local if that would reverse an overlap.
                inherited[i] =
                    eligible[i] && (0..i).all(|j| inherited[j] || !overlap(bounds[i], bounds[j]));
            }
            let background = slide.page_style.as_ref().and(slide.background);
            let elements: Vec<_> = slide
                .elements
                .iter()
                .zip(&inherited)
                .filter(|(_, inherited)| **inherited)
                .map(|(element, _)| element.visual_key())
                .collect();
            let master = plan
                .masters
                .iter()
                .position(|master| master.background == background && master.elements == elements)
                .unwrap_or_else(|| {
                    let i = plan.masters.len();
                    plan.masters.push(Master {
                        background,
                        elements,
                    });
                    i
                });
            let animation = slide
                .animation
                .as_ref()
                .map(|animation| {
                    let mut next = 0;
                    let indices: Vec<_> = inherited
                        .iter()
                        .map(|&inherited| {
                            if inherited {
                                None
                            } else {
                                let i = next;
                                next += 1;
                                Some(i)
                            }
                        })
                        .collect();
                    let mut animation = animation.clone();
                    for step in &mut animation.steps {
                        ensure!(
                            step.visible.iter().all(|&i| i < indices.len()),
                            "animation target is outside the slide"
                        );
                        step.visible = step.visible.iter().filter_map(|&i| indices[i]).collect();
                    }
                    Ok(animation)
                })
                .transpose()?;
            plan.slides.push(SlidePlan {
                master,
                inherited_background: slide.page_style.is_some(),
                inherited,
                animation,
            });
        }
        Ok(plan)
    }

    pub fn write(
        &self,
        doc: &mut PresentationDocument,
        part: &PresentationPart,
        slide_parts: &[SlidePart],
        media: &mut Media,
    ) -> Result<(p::SlideMasterIdList, Vec<SlideLayoutPart>)> {
        let mut ids = Vec::new();
        let mut layouts = Vec::new();
        for (i, data) in self.masters.iter().enumerate() {
            let master = part.add_new_part_auto_id::<_, SlideMasterPart>(doc)?;
            let layout = master.add_new_part_auto_id::<_, SlideLayoutPart>(doc)?;
            layout.create_relationship_to_part(doc, master.clone())?;
            let name = (data.background.is_some() || !data.elements.is_empty())
                .then(|| format!("Master {}", i + 1));
            let theme_part = master.add_new_part_auto_id::<_, ThemePart>(doc)?;
            let mut theme = defaults::theme();
            if let Some(name) = &name {
                theme.name = Some(name.clone());
            }
            theme_part.set_root_element(doc, theme)?;
            let mut rels = Relationships::default();
            rels.prepare_bullets(&data.elements, &master, doc, media)?;
            let mut shapes = defaults::shape_tree();
            let mut next_id = 2;
            for element in &data.elements {
                shapes.shape_tree_choice.push(element_node(
                    element,
                    &mut next_id,
                    &mut rels,
                    doc,
                    &master,
                    media,
                )?);
            }
            rels.write(&master, doc, slide_parts)?;
            let layout_rel = master.get_id_of_part(doc, &layout)?.to_owned();
            master.set_root_element(
                doc,
                p::SlideMaster {
                    xmlns: namespaces(),
                    preserve: name.is_some().then(|| true.into()),
                    common_slide_data: Box::new(p::CommonSlideData {
                        name: name.clone(),
                        background: defaults::background(data.background),
                        shape_tree: Box::new(shapes),
                        ..Default::default()
                    }),
                    color_map: defaults::color_map(),
                    slide_layout_id_list: Some(p::SlideLayoutIdList {
                        slide_layout_id: vec![p::SlideLayoutId {
                            id: Some(2147483649 + 2 * i as u32),
                            relationship_id: layout_rel,
                            ..Default::default()
                        }],
                    }),
                    text_styles: Some(Box::new(p::TextStyles {
                        title_style: Some(Default::default()),
                        body_style: Some(Default::default()),
                        other_style: Some(Default::default()),
                        ..Default::default()
                    })),
                    ..Default::default()
                },
            )?;
            layout.set_root_element(
                doc,
                p::SlideLayout {
                    xmlns: namespaces(),
                    r#type: Some(drawing::enumeration("blank")),
                    preserve: Some(true.into()),
                    common_slide_data: {
                        let mut data = defaults::slide_data();
                        data.name = Some(name.unwrap_or_else(|| "Blank".into()));
                        data
                    },
                    color_map_override: defaults::color_override(),
                    ..Default::default()
                },
            )?;
            ids.push(p::SlideMasterId {
                id: Some(2147483648 + 2 * i as u32),
                relationship_id: part.get_id_of_part(doc, &master)?.into(),
                ..Default::default()
            });
            layouts.push(layout);
        }
        Ok((
            p::SlideMasterIdList {
                slide_master_id: ids,
            },
            layouts,
        ))
    }
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn expand(mut bounds: Rect, padding: f64) -> Rect {
    bounds.x -= padding;
    bounds.y -= padding;
    bounds.width += 2. * padding;
    bounds.height += 2. * padding;
    bounds
}

fn paint_bounds(element: &Element) -> Rect {
    match element {
        Element::Linked { element, .. } => paint_bounds(element),
        Element::Shape(shape) => expand(
            shape.bounds,
            shape
                .stroke
                .as_ref()
                .map_or(0., |s| s.width * s.miter_limit.max(1.) / 2.),
        ),
        Element::Text(text) => {
            // Include glyph overhang and native text outlines, not just the
            // nominal text box, when deciding whether moving it is safe.
            let padding = text
                .paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .map(|r| r.style.size / 4. + r.style.outline.as_ref().map_or(0., |s| s.width))
                .fold(0., f64::max);
            expand(text.bounds, padding)
        }
        Element::Group(group) => {
            let content = group
                .elements
                .iter()
                .map(paint_bounds)
                .reduce(Rect::union)
                .unwrap_or(group.content_bounds);
            let sx = group.bounds.width / group.content_bounds.width.max(0.01);
            let sy = group.bounds.height / group.content_bounds.height.max(0.01);
            let (sin, cos) = group.rotation.to_radians().sin_cos();
            let cx = group.bounds.x + group.bounds.width / 2.;
            let cy = group.bounds.y + group.bounds.height / 2.;
            let points = [
                (content.x, content.y),
                (content.right(), content.y),
                (content.x, content.bottom()),
                (content.right(), content.bottom()),
            ]
            .map(|(x, y)| {
                let x = ((x - group.content_bounds.x) * sx - group.bounds.width / 2.)
                    * if group.flip_x { -1. } else { 1. };
                let y = ((y - group.content_bounds.y) * sy - group.bounds.height / 2.)
                    * if group.flip_y { -1. } else { 1. };
                Rect {
                    x: cx + x * cos - y * sin,
                    y: cy + x * sin + y * cos,
                    width: 0.,
                    height: 0.,
                }
            });
            let bounds = points.into_iter().reduce(Rect::union).unwrap();
            match &group.effect {
                Some(Effect::Blur { radius }) => expand(bounds, 3. * radius),
                Some(Effect::Shadow { radius, offset, .. }) => bounds.union(expand(
                    Rect {
                        x: bounds.x + offset[0],
                        y: bounds.y + offset[1],
                        ..bounds
                    },
                    3. * radius,
                )),
                None => bounds,
            }
        }
        _ => element.bounds(),
    }
}
