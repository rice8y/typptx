//! Reconstruct editable flow layout without reproducing PowerPoint's line layout.

use super::editable::Slots;
use super::{Writer, brush, color, link, number, quote};
use crate::ir::{Element, Paragraph, Presentation, Slide, TextStyle};
use anyhow::Result;
use layout::Node;

pub(super) mod layout;
mod text;

pub(super) struct Theme {
    font: String,
    title_font: String,
    table_font: String,
    body_size: f64,
    title_size: f64,
    table_scale: f64,
    ink: [u8; 4],
    colors: Vec<[u8; 4]>,
}

/// Select the dominant character style, not a tiny leading superscript or marker.
pub(super) fn base_style<'a>(
    paragraphs: impl IntoIterator<Item = &'a Paragraph>,
) -> Option<&'a TextStyle> {
    let mut candidates: Vec<(&TextStyle, usize)> = Vec::new();
    for run in paragraphs.into_iter().flat_map(|p| &p.runs) {
        let weight = run.text.chars().filter(|c| !c.is_whitespace()).count()
            + usize::from(run.math.is_some());
        if weight == 0 {
            continue;
        }
        if let Some((_, total)) = candidates
            .iter_mut()
            .find(|(s, _)| flow_style(s) == flow_style(&run.style))
        {
            *total += weight;
        } else {
            candidates.push((&run.style, weight));
        }
    }
    candidates
        .into_iter()
        .max_by_key(|(_, weight)| *weight)
        .map(|(s, _)| s)
}

fn flow_style(s: &TextStyle) -> TextStyle {
    let mut s = s.clone();
    s.letter_spacing = 0.;
    s.kerning = true;
    s.pitch_family = 0;
    s
}

impl Theme {
    pub(super) fn new(p: &Presentation) -> Self {
        let mut body = Vec::new();
        let mut title = Vec::new();
        let mut tables = Vec::new();
        let mut colors = Vec::new();
        for s in &p.slides {
            // Fixed chart labels and master footers must not become the body style.
            for (i, is_title) in layout::typography_ids(s) {
                let t = layout::text(&s.elements[i]).unwrap();
                let target = if is_title { &mut title } else { &mut body };
                target.extend(&t.paragraphs);
            }
            for e in s.elements.iter().flat_map(Element::walk) {
                let paragraphs = match e {
                    Element::Text(t) => t.paragraphs.iter().collect::<Vec<_>>(),
                    Element::Table(t) => {
                        let paragraphs: Vec<_> =
                            t.cells.iter().flat_map(|c| &c.paragraphs).collect();
                        tables.extend(paragraphs.iter().copied());
                        paragraphs
                    }
                    _ => Vec::new(),
                };
                for r in paragraphs.iter().flat_map(|p| &p.runs) {
                    if !colors.contains(&r.style.color) {
                        colors.push(r.style.color);
                    }
                }
            }
        }
        let table_style = base_style(tables);
        let body_style = base_style(body).or(table_style);
        let title_style = base_style(title);
        let base = body_style.or(title_style);
        let heading = title_style.or(base);
        let body_size = body_style.map_or(20., |s| s.size).max(1.);
        Self {
            font: base.map_or("Arial", |s| &s.font).into(),
            title_font: heading.map_or("Arial", |s| &s.font).into(),
            table_font: table_style.or(base).map_or("Arial", |s| &s.font).into(),
            body_size,
            title_size: heading.map_or(body_size * 1.5, |s| s.size).max(1.),
            table_scale: table_style.map_or(0.85, |s| s.size.max(1.) / body_size),
            ink: base.map_or([0, 0, 0, 255], |s| s.color),
            colors,
        }
    }

    fn paint(&self, style: &TextStyle) -> String {
        if let Some(fill) = &style.fill {
            return brush(fill);
        }
        if style.color == self.ink {
            return "pptx-ink".into();
        }
        self.colors
            .iter()
            .position(|c| c == &style.color)
            .map_or_else(|| color(style.color), |i| format!("pptx-colors.at({i})"))
    }

    pub(super) fn source(&self) -> String {
        format!(
            "// Shared typography. Change these values to restyle reflowed content.\n#let pptx-font = {}\n#let pptx-title-font = {}\n#let pptx-table-font = {}\n#let pptx-body-size = {}pt\n#let pptx-title-size = {}pt\n#let pptx-table-size = pptx-body-size * {}\n#let pptx-ink = {}\n#let pptx-colors = ({})\n\n{}\n",
            quote(super::font::Face::new(&self.font, false).family),
            quote(super::font::Face::new(&self.title_font, false).family),
            quote(super::font::Face::new(&self.table_font, false).family),
            number(self.body_size),
            number(self.title_size),
            number(self.table_scale),
            color(self.ink),
            self.colors
                .iter()
                .map(|c| format!("{},", color(*c)))
                .collect::<String>(),
            include_str!("theme.typ")
        )
    }
}

impl Writer {
    /// None means the old canvas is the honest representation of this slide.
    pub(super) fn reflow_slide(
        &mut self,
        slide: &Slide,
        slots: &mut Slots,
    ) -> Result<Option<String>> {
        if self.reflow.is_none() {
            return Ok(None);
        }
        let plan = match layout::plan(slide) {
            Ok(plan) => plan,
            Err(_) => return Ok(None),
        };
        let body = self.flow_node(slide, &plan.node, slots)?;
        let b = plan.frame;
        let mut out = format!(
            "// Reflow: paragraphs and table rows grow naturally; figures retain internal coordinates.\n#pptx-flow(width: {}pt, height: {}pt, inset: (top: {}pt, right: {}pt, bottom: {}pt, left: {}pt))[\n{body}\n]\n",
            number(slide.width),
            number(slide.height),
            number(b.y),
            number((slide.width - b.right()).max(0.)),
            number((slide.height - b.bottom()).max(0.)),
            number(b.x),
        );
        for i in plan.fixed {
            out.push_str(&self.editable_element(&slide.elements[i], [0., 0.], slots)?);
        }
        Ok(Some(out))
    }

    pub(super) fn reflow_reason(&self, slide: &Slide) -> String {
        if self.reflow.is_none() {
            return String::new();
        }
        layout::plan(slide).err().map_or(String::new(), |reason| {
            format!("// Fixed layout: {reason}.\n")
        })
    }

    fn flow_node(&mut self, slide: &Slide, node: &Node, slots: &mut Slots) -> Result<String> {
        Ok(match node {
            Node::Title(i) => self.flow_element(&slide.elements[*i], "title", slots)?,
            Node::Text(i) | Node::Table(i) => {
                self.flow_element(&slide.elements[*i], "body", slots)?
            }
            Node::Stack(nodes) => {
                let bodies = nodes
                    .iter()
                    .map(|n| {
                        self.flow_node(slide, n, slots)
                            .map(|s| format!("[\n{s}\n]"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                format!("#pptx-stack(\n{}\n)", bodies.join(",\n"))
            }
            Node::Columns(nodes) => {
                let total: f64 = nodes.iter().map(|(w, _)| *w).sum();
                let widths = nodes
                    .iter()
                    .map(|(w, _)| format!("{}fr,", number(w / total)))
                    .collect::<String>();
                let bodies = nodes
                    .iter()
                    .map(|(_, n)| {
                        self.flow_node(slide, n, slots)
                            .map(|s| format!("[\n{s}\n]"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                format!(
                    "#pptx-columns(widths: ({widths}),\n{}\n)",
                    bodies.join(",\n")
                )
            }
            Node::Canvas(ids, reason) => {
                let b = layout::bounds(slide, ids);
                let origin = [b.x, b.y];
                let body = if let [i] = ids.as_slice() {
                    self.editable_element(&slide.elements[*i], origin, slots)?
                } else {
                    self.figure(slots, |w| {
                        ids.iter()
                            .map(|&i| w.element(&slide.elements[i], origin))
                            .collect()
                    })?
                };
                format!(
                    "// Fixed figure: {reason}.\n#pptx-canvas(width: {}pt, height: {}pt)[\n{body}]",
                    number(b.width.max(0.01)),
                    number(b.height.max(0.01))
                )
            }
        })
    }

    fn flow_element(&mut self, e: &Element, role: &str, slots: &mut Slots) -> Result<String> {
        Ok(match e {
            Element::Linked { target, element } => {
                format!(
                    "#link({})[{}]",
                    link(target),
                    self.flow_element(element, role, slots)?
                )
            }
            Element::Text(t) => {
                let slot_name = if t.placeholder.as_deref() == Some("subTitle") {
                    "subtitle"
                } else {
                    role
                };
                slots.text(t, |fields| {
                    self.flow_slot(&t.paragraphs, role, slot_name, fields)
                })?
            }
            Element::Table(t) => self.editable_table(t, true, slots)?,
            _ => unreachable!("layout only selects prose and tables"),
        })
    }
}
