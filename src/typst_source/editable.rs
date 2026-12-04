//! Parameters for the slide author and the Typst functions that place them.
use super::{Asset, Writer, place, quote};
use crate::ir::{Animation, Element, LinkTarget, Paragraph, Presentation, Rect, Slide, TextBlock};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use typst::syntax::{SyntaxKind, parse};

/// Write ordinary markup when it has exactly the meaning of literal text.
/// Preserve whitespace and Typst shorthands that would change the actual text.
pub(super) fn literal(s: &str) -> String {
    let quoted = || format!("#({})", quote(s));
    if s.is_empty()
        || s.starts_with(char::is_whitespace)
        || s.ends_with(char::is_whitespace)
        || s.contains("  ")
        || s.chars()
            .any(|c| c.is_whitespace() && c != ' ' || c.is_control())
    {
        return quoted();
    }
    let mut markup = String::new();
    for c in s.chars() {
        if matches!(
            c,
            '#' | '$' | '[' | ']' | '\\' | '*' | '_' | '`' | '@' | '<' | '>' | '/' | '\'' | '"'
        ) {
            markup.push('\\');
        }
        markup.push(c);
    }
    if parse(&markup).children().all(|n| {
        matches!(
            n.kind(),
            SyntaxKind::Text | SyntaxKind::Space | SyntaxKind::Escape
        )
    }) {
        markup
    } else {
        quoted()
    }
}

/// The two text/content pairs in a DrawingML comparison layout. Geometry
/// identifies the column even when the XML shape order is right-to-left.
struct ColumnField {
    side: &'static str,
    key: &'static str,
    bounds: Rect,
    value: Option<String>,
}

fn comparison_fields(slide: &Slide) -> Vec<ColumnField> {
    let Some(style) = slide
        .page_style
        .as_ref()
        .filter(|s| s.layout_type.as_deref() == Some("twoTxTwoObj"))
    else {
        return Vec::new();
    };
    let frames: Vec<_> = slide
        .elements
        .iter()
        .enumerate()
        .filter(|(i, _)| !style.decorations.contains(i))
        .filter_map(|(_, e)| super::reflow::layout::text(e))
        .filter(|t| matches!(t.placeholder.as_deref(), Some("body" | "obj")))
        .map(|t| t.bounds)
        .collect();
    let Ok(mut frames) = <[Rect; 4]>::try_from(frames) else {
        return Vec::new();
    };
    frames.sort_by(|a, b| (a.x + a.width / 2.).total_cmp(&(b.x + b.width / 2.)));
    let [a, b, c, d] = frames;
    let (mut left, mut right) = ([a, b], [c, d]);
    if left.iter().any(|l| right.iter().any(|r| l.right() > r.x)) {
        return Vec::new();
    }
    let mut fields = Vec::new();
    for (side, pair) in [("left-column", &mut left), ("right-column", &mut right)] {
        pair.sort_by(|a, b| a.y.total_cmp(&b.y));
        let [heading, body] = *pair;
        if heading.x >= body.right()
            || body.x >= heading.right()
            || heading.y + heading.height / 2. >= body.y
        {
            return Vec::new();
        }
        for (key, bounds) in [("heading", heading), ("body", body)] {
            fields.push(ColumnField {
                side,
                key,
                bounds,
                value: None,
            });
        }
    }
    fields
}

#[derive(Default)]
pub(super) struct Slots {
    pub slide: usize,
    args: Vec<(String, String)>,
    columns: Vec<ColumnField>,
}

impl Slots {
    pub fn new(number: usize, slide: &Slide) -> Self {
        Self {
            slide: number,
            columns: comparison_fields(slide),
            ..Self::default()
        }
    }

    pub fn text(
        &mut self,
        block: &TextBlock,
        render: impl FnOnce(&mut Slots) -> Result<String>,
    ) -> Result<String> {
        let Some(field) = self.columns.iter_mut().find(|f| {
            f.bounds == block.bounds && matches!(block.placeholder.as_deref(), Some("body" | "obj"))
        }) else {
            return render(self);
        };
        let mut local = Slots {
            slide: self.slide,
            ..Slots::default()
        };
        let template = render(&mut local)?;
        if local.args.is_empty() {
            return Ok(template);
        }
        // One frame can have multiple editable parts when paragraph styles change.
        let (pattern, value) = if local.args.len() == 1 {
            local.args.pop().unwrap()
        } else {
            let (names, values): (Vec<_>, Vec<_>) = local.args.into_iter().unzip();
            (
                format!("({})", names.join(", ")),
                format!("({})", values.join(",\n")),
            )
        };
        field.value = Some(value);
        Ok(format!(
            "#[#let {pattern} = {}.{}\n{template}]",
            field.side, field.key
        ))
    }

    pub fn next_name(&self, role: &str) -> String {
        available_name(role, &self.args)
    }

    pub fn bind(&mut self, role: &str, value: String) -> String {
        let name = self.next_name(role);
        self.args.push((name.clone(), value));
        name
    }
}

fn available_name(role: &str, named: &[(String, String)]) -> String {
    let mut name = role.to_owned();
    let mut suffix = 2;
    while named.iter().any(|(key, _)| key == &name) {
        name = format!("{role}-{suffix}");
        suffix += 1;
    }
    name
}

pub(super) struct Components {
    // A named PowerPoint layout can have slide-local overrides or overlay states.
    layouts: BTreeMap<String, Vec<String>>,
    link_destinations: BTreeSet<usize>,
}

impl Components {
    pub fn new(presentation: &Presentation) -> Self {
        let mut destinations = BTreeSet::new();
        let mut record = |target: &LinkTarget| {
            if let LinkTarget::Slide(n) = target {
                destinations.insert(*n);
            }
        };
        for slide in &presentation.slides {
            for link in &slide.links {
                record(&link.target);
            }
            let mut pending: Vec<_> = slide.elements.iter().collect();
            while let Some(element) = pending.pop() {
                match element {
                    Element::Linked { target, element } => {
                        record(target);
                        pending.push(element);
                    }
                    Element::Group(group) => pending.extend(&group.elements),
                    Element::Chart(chart) => pending.extend(&chart.preview),
                    Element::Text(t) => paragraph_links(&t.paragraphs).for_each(&mut record),
                    Element::Table(t) => {
                        for cell in &t.cells {
                            paragraph_links(&cell.paragraphs).for_each(&mut record);
                        }
                    }
                    _ => {}
                }
            }
        }
        Self {
            layouts: BTreeMap::new(),
            link_destinations: destinations,
        }
    }

    pub fn call(
        &mut self,
        slide: &Slide,
        slots: Slots,
        template: String,
        first_step: bool,
    ) -> String {
        let has = |role: &str| slots.args.iter().any(|(name, _)| name == role);
        let layout = slide
            .page_style
            .as_ref()
            .and_then(|s| s.layout_name.as_deref())
            .unwrap_or_else(|| {
                if has("cells") {
                    "Table"
                } else if has("photo") {
                    "Picture"
                } else if has("figure") {
                    "Figure"
                } else if has("title") && has("body") {
                    "Title and Content"
                } else if has("title") {
                    "Title"
                } else {
                    "Content"
                }
            });
        let single_body = has("body") && !has("body-2");
        let mut params = String::from("anchor: none");
        let mut args = vec![format!("layout: {}", quote(layout))];
        if first_step && self.link_destinations.contains(&slots.slide) {
            args.push(format!("anchor: <slide-{}>", slots.slide));
        }
        let mut body = String::new();
        for (name, value) in slots.args {
            if single_body && name == "body" {
                params.push_str(", body");
                body = value;
            } else {
                params.push_str(&format!(", {name}: none"));
                args.push(format!("{name}: {value}"));
            }
        }
        for side in ["left-column", "right-column"] {
            let fields: Vec<_> = slots
                .columns
                .iter()
                .filter(|f| f.side == side)
                .filter_map(|f| f.value.as_ref().map(|v| format!("{}: {v}", f.key)))
                .collect();
            if !fields.is_empty() {
                params.push_str(&format!(", {side}: (:)"));
                args.push(format!("{side}: ({})", fields.join(",\n")));
            }
        }
        let renderer = format!("({params}) => [\n{template}]");
        let variants = self.layouts.entry(layout.into()).or_default();
        let variant = variants
            .iter()
            .position(|v| v == &renderer)
            .unwrap_or_else(|| {
                variants.push(renderer);
                variants.len() - 1
            });
        if variant > 0 {
            args.insert(1, format!("variant: {}", variant + 1));
        }
        format!("#slide({}){body}\n\n", args.join(",\n  "))
    }

    pub fn source(self) -> String {
        let mut source = include_str!("components.typ").to_owned();
        source.push_str("\n#let slide-layouts = (\n");
        for (name, variants) in self.layouts {
            source.push_str(&format!("  {}: (\n", quote(&name)));
            for renderer in variants {
                source.push_str(&renderer);
                source.push_str(",\n");
            }
            source.push_str("  ),\n");
        }
        source.push_str(")\n\n#let slide(layout: none, variant: 1, ..content) = {\n  let render = slide-layouts.at(layout).at(variant - 1)\n  render(..content)\n}\n\n");
        source
    }
}

fn paragraph_links(paragraphs: &[Paragraph]) -> impl Iterator<Item = &LinkTarget> {
    paragraphs
        .iter()
        .flat_map(|p| &p.runs)
        .filter_map(|r| r.hyperlink.as_ref())
}

impl Writer {
    fn with_module_paths<T>(
        &mut self,
        nested: bool,
        render: impl FnOnce(&mut Writer) -> Result<T>,
    ) -> Result<T> {
        let previous = std::mem::replace(&mut self.in_subdirectory, nested);
        let result = render(self);
        self.in_subdirectory = previous;
        result
    }

    pub(super) fn in_main<T>(
        &mut self,
        render: impl FnOnce(&mut Writer) -> Result<T>,
    ) -> Result<T> {
        self.with_module_paths(false, render)
    }

    /// Native Typst content in a separate file, with media paths relative to that file.
    pub(super) fn figure(
        &mut self,
        slots: &mut Slots,
        render: impl FnOnce(&mut Writer) -> Result<String>,
    ) -> Result<String> {
        let content = self.with_module_paths(true, render)?.into_bytes();
        let prefix = format!("figures/slide-{:02}-", slots.slide);
        let figures = self.assets.iter().filter(|a| a.path.starts_with(&prefix));
        let path = if let Some(existing) = figures.clone().find(|a| a.bytes == content) {
            existing.path.clone()
        } else {
            let path = format!("{prefix}{}.typ", figures.count() + 1);
            self.assets.push(Asset {
                path: path.clone(),
                bytes: content,
            });
            path
        };
        Ok(format!(
            "#{}",
            slots.bind("figure", format!("[#include {}]", quote(&path)))
        ))
    }

    /// Preserve paint order, including overlay visibility. Only contiguous,
    /// overlapping drawing primitives and their free-standing labels form a figure.
    pub(super) fn fixed_objects(
        &mut self,
        slide: &Slide,
        slots: &mut Slots,
        visible: Option<&[usize]>,
        overlays: Option<&Animation>,
    ) -> Result<String> {
        let decorations = slide
            .page_style
            .as_ref()
            .map_or(&[][..], |s| s.decorations.as_slice());
        let visible = |i| !decorations.contains(&i) && visible.is_none_or(|v| v.contains(&i));
        let mut out = self.reflow_reason(slide);
        let mut i = 0;
        while i < slide.elements.len() {
            if !visible(i) {
                i += 1;
                continue;
            }
            let element = &slide.elements[i];
            if slide.animation.is_none()
                && let Some(end) = drawing_end(&slide.elements, i, visible)
            {
                out.push_str(&self.figure(slots, |w| {
                    slide.elements[i..end]
                        .iter()
                        .map(|e| w.element(e, [0., 0.]))
                        .collect()
                })?);
                out.push('\n');
                i = end;
                continue;
            }
            let content = self.editable_element(element, [0., 0.], slots)?;
            if let Some(animation) = overlays {
                let states: Vec<_> = animation
                    .steps
                    .iter()
                    .enumerate()
                    .filter(|(_, step)| step.visible.contains(&i))
                    .map(|(n, _)| format!("{},", n + 1))
                    .collect();
                if states.len() < animation.steps.len() {
                    out.push_str(&format!(
                        "#if ({}).contains(self.subslide) [\n{content}]\n",
                        states.concat()
                    ));
                } else {
                    out.push_str(&content);
                }
            } else {
                out.push_str(&content);
            }
            i += 1;
        }
        Ok(out)
    }

    pub(super) fn editable_element(
        &mut self,
        element: &Element,
        origin: [f64; 2],
        slots: &mut Slots,
    ) -> Result<String> {
        Ok(place(
            element.bounds(),
            origin,
            &self.editable_content(element, slots)?,
        ))
    }

    fn editable_content(&mut self, element: &Element, slots: &mut Slots) -> Result<String> {
        Ok(match element {
            Element::Linked { target, element } => format!(
                "#link({})[{}]",
                super::link(target),
                self.editable_content(element, slots)?
            ),
            Element::Text(t) => slots.text(t, |fields| self.editable_text(t, fields))?,
            Element::Picture { .. } => self.picture_content(element, Some(slots))?,
            Element::Group(_) | Element::Chart(_) => {
                self.figure(slots, |w| w.element_content(element))?
            }
            Element::Table(t) => self.editable_table(t, false, slots)?,
            _ => self.element_content(element)?,
        })
    }
}

fn drawing_end(
    elements: &[Element],
    start: usize,
    visible: impl Fn(usize) -> bool,
) -> Option<usize> {
    let part = |e: &Element| {
        matches!(e, Element::Shape(_)) || matches!(e, Element::Text(t) if t.placeholder.is_none())
    };
    if !part(&elements[start]) {
        return None;
    }
    let mut end = start + 1;
    while let Some(next) = elements.get(end).filter(|e| visible(end) && part(e)) {
        let next = next.bounds();
        if !elements[start..end].iter().any(|e| {
            let b = e.bounds();
            b.x < next.right() && b.right() > next.x && b.y < next.bottom() && b.bottom() > next.y
        }) {
            break;
        }
        end += 1;
    }
    (end > start + 1
        && elements[start..end]
            .iter()
            .any(|e| matches!(e, Element::Shape(_))))
    .then_some(end)
}
