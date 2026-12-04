//! Native paragraphs and text boxes mapped to DrawingML types.
use super::drawing::{
    color, coordinate32, enumeration, gradient, outline, paint, percentage, rectangle_geometry,
    shape_properties, solid, transform,
};
use super::{
    Brush, Bullet, MathJustification, Paragraph, Relationships, Run, TextBlock, a, centipt, emu, p,
};
use ooxmlsdk::{schemas::a14, units::TextPointValue};

use properties::{end_properties, list_style};
pub(super) use properties::{properties, run_properties};
pub(super) use spacing::table_paragraph;
use spacing::{adapt_advances, safe_advances};

mod properties;
mod spacing;

pub(super) fn paragraphs(
    p: &Paragraph,
    rels: &mut Relationships,
    origin_x: f64,
    origin_right: f64,
) -> Vec<a::Paragraph> {
    let adapted;
    let p = if p
        .runs
        .iter()
        .any(|r| r.style.letter_spacing != 0. && safe_advances(r))
    {
        adapted = adapt_advances(p, None);
        &adapted
    } else {
        p
    };
    if !p.lines.is_empty() {
        let mut lines = vec![Vec::new()];
        for run in &p.runs {
            for (i, text) in run.text.split('\n').enumerate() {
                if i > 0 {
                    lines.push(Vec::new());
                }
                if !text.is_empty() {
                    let mut run = run.clone();
                    run.text = text.into();
                    lines.last_mut().unwrap().push(run);
                }
            }
        }
        let count = lines.len();
        return lines
            .into_iter()
            .enumerate()
            .flat_map(|(i, runs)| {
                let mut line = p.clone();
                line.runs = runs;
                line.lines.clear();
                if let Some(layout) = p.lines.get(i) {
                    line.tab_stops.clone_from(&layout.tab_stops);
                    if line.rtl {
                        line.margin_right = origin_right - layout.right;
                        line.alignment = "r".into();
                    } else {
                        line.margin_left = layout.x - origin_x;
                        line.alignment = "l".into();
                    }
                    if let Some(s) = layout.spacing {
                        line.line_spacing = s;
                    }
                }
                if i > 0 {
                    line.bullet = None;
                    line.indent = 0.;
                    line.space_before = 0.;
                }
                if i + 1 < count {
                    line.space_after = 0.;
                }
                paragraphs(&line, rels, origin_x, origin_right)
            })
            .collect();
    }
    let mut out = a::Paragraph {
        paragraph_properties: Some(Box::new(properties(p, rels))),
        ..Default::default()
    };
    for run in &p.runs {
        if let Some(expr) = &run.math {
            let math = if !run.math_inline {
                let justification = run
                    .math_justification
                    .unwrap_or(match p.alignment.as_str() {
                        "ctr" => MathJustification::Center,
                        "r" => MathJustification::Right,
                        _ => MathJustification::Left,
                    });
                a14::TextMathChoice::Paragraph(Box::new(super::math::paragraph(
                    expr,
                    run,
                    justification,
                )))
            } else {
                if p.runs.len() == 1 {
                    // A lone oMath is promoted to display math by PowerPoint,
                    // enlarging fractions and centering them. A zero-width
                    // text run preserves the source's inline math layout.
                    out.paragraph_choice
                        .push(a::ParagraphChoice::Run(Box::new(a::Run {
                            run_properties: Some(Box::new(run_properties(run, None))),
                            text: "\u{200b}".into(),
                        })));
                }
                a14::TextMathChoice::OfficeMath(super::math::equation(expr, run))
            };
            out.paragraph_choice
                .push(a::ParagraphChoice::TextMath(a14::TextMath {
                    xmlns: vec![ooxmlsdk::common::XmlNamespace::known(
                        ooxmlsdk::namespaces::XmlKnownNamespace::A14,
                    )],
                    text_math_choice: vec![math],
                }));
            continue;
        }
        let link = run.hyperlink.as_ref().map(|target| rels.hyperlink(target));
        for (i, t) in run.text.split('\n').enumerate() {
            if i > 0 {
                out.paragraph_choice
                    .push(a::ParagraphChoice::Break(Box::new(a::Break {
                        run_properties: Some(Box::new(run_properties(run, None))),
                    })));
            }
            if !t.is_empty() {
                out.paragraph_choice
                    .push(a::ParagraphChoice::Run(Box::new(a::Run {
                        run_properties: Some(Box::new(run_properties(run, link.as_ref()))),
                        text: t.into(),
                    })));
            }
        }
    }
    if let Some(last) = p.runs.last() {
        let mut end = last.clone();
        if end.style.baseline != 0. {
            if let Some(base) = p.runs.iter().rev().find(|r| r.style.baseline == 0.) {
                end.style = base.style.clone();
            } else {
                end.style.baseline = 0.;
            }
        }
        out.end_paragraph_run_properties = Some(Box::new(end_properties(&end)));
    }
    vec![out]
}
pub(super) fn textbox(block: &TextBlock, id: usize, rels: &mut Relationships) -> p::Shape {
    // Office underlines run hyperlinks even with u="none". An outline entry
    // has one destination for its whole editable box, so attach its hyperlink
    // to the shape and retain the source's text decoration.
    let target = (block.role == "outline")
        .then(|| {
            block
                .paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .find_map(|r| r.hyperlink.as_ref())
        })
        .flatten()
        .filter(|target| {
            block
                .paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .all(|r| r.hyperlink.as_ref() == Some(*target))
        })
        .cloned();
    let mut linked_block;
    let block = if target.is_some() {
        linked_block = block.clone();
        for run in linked_block.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
            run.hyperlink = None;
        }
        &linked_block
    } else {
        block
    };
    let bounds = block.clip.unwrap_or(block.bounds);
    let mut non_visual = shape_properties(
        id,
        format!("{} {id}", block.role),
        Some(block.source_id.clone()),
        true,
    );
    non_visual.non_visual_drawing_properties.hyperlink_on_click = target
        .as_ref()
        .map(|target| Box::new(rels.hyperlink(target)));
    p::Shape {
        non_visual_shape_properties: Box::new(non_visual),
        shape_properties: Box::new(p::ShapeProperties {
            transform2_d: Some(Box::new(transform(bounds))),
            shape_properties_choice1: Some(rectangle_geometry()),
            shape_properties_choice2: Some(paint(None)),
            outline: Some(Box::new(outline(None))),
            ..Default::default()
        }),
        text_body: Some(Box::new(p::TextBody {
            body_properties: Box::new(a::BodyProperties {
                rotation: (block.text_rotation != 0.)
                    .then(|| (block.text_rotation * 60_000.).round() as i32),
                // A group flip alone does not mirror PowerPoint text glyphs.
                scene3_d_type: block.mirror_x.then(|| {
                    Box::new(a::Scene3DType {
                        camera: Box::new(a::Camera {
                            preset: enumeration("orthographicFront"),
                            rotation: Some(a::Rotation {
                                latitude: 0,
                                longitude: 10800000,
                                revolution: 0,
                            }),
                            ..Default::default()
                        }),
                        light_rig: Box::new(a::LightRig {
                            rig: enumeration("threePt"),
                            direction: enumeration("t"),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })
                }),
                column_count: (block.columns > 1).then_some(block.columns as i32),
                column_spacing: (block.columns > 1).then(|| coordinate32(block.column_spacing)),
                preset_text_warp: block.fit_to_frame.then(|| {
                    Box::new(a::PresetTextWarp {
                        preset: enumeration("textPlain"),
                        ..Default::default()
                    })
                }),
                vertical: block.vertical.as_deref().map(enumeration),
                wrap: Some(enumeration(if block.wrap { "square" } else { "none" })),
                left_inset: Some(coordinate32(block.bounds.x - bounds.x + block.inset[3])),
                top_inset: Some(coordinate32(block.bounds.y - bounds.y + block.inset[0])),
                right_inset: Some(coordinate32(
                    bounds.right() - block.bounds.right() + block.inset[1],
                )),
                bottom_inset: Some(coordinate32(
                    bounds.bottom() - block.bounds.bottom() + block.inset[2],
                )),
                horizontal_overflow: block.clip.map(|_| enumeration("clip")),
                vertical_overflow: block.clip.map(|_| enumeration("clip")),
                anchor: Some(enumeration(
                    block
                        .vertical_alignment
                        .as_deref()
                        .unwrap_or(if block.role == "equation" { "ctr" } else { "t" }),
                )),
                body_properties_choice1: Some(block.font_scale.map_or(
                    a::BodyPropertiesChoice::NoAutoFit,
                    |scale| {
                        a::BodyPropertiesChoice::NormalAutoFit(a::NormalAutoFit {
                            font_scale: Some(percentage(scale)),
                            line_space_reduction: Some(percentage(0.)),
                        })
                    },
                )),
                ..Default::default()
            }),
            list_style: Some(Box::new(list_style(block, rels))),
            paragraph: block
                .paragraphs
                .iter()
                .flat_map(|p| {
                    // Every wrapped paragraph needs the same advance rounding
                    // as cells. Tight ordinary text (including mixed-size
                    // title/subtitle lines) can otherwise wrap in Office too.
                    let fitted;
                    let p = if block.wrap {
                        fitted = adapt_advances(p, Some(block.bounds.width));
                        &fitted
                    } else {
                        p
                    };
                    paragraphs(p, rels, block.bounds.x, block.bounds.right())
                })
                .map(|mut p| {
                    if block.role == "equation" {
                        // Fixed text-line heights make a tall Office equation
                        // overflow upward even inside a centered text box.
                        p.paragraph_properties.as_mut().unwrap().line_spacing =
                            Some(Box::new(a::LineSpacing {
                                line_spacing_choice: Some(a::LineSpacingChoice::SpacingPercent(
                                    a::SpacingPercent {
                                        val: percentage(1.),
                                    },
                                )),
                            }));
                    }
                    p
                })
                .collect(),
        })),
        ..Default::default()
    }
}
