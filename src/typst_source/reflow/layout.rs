//! Conservative reconstruction: whitespace separates prose; overlaps retain a canvas.
use crate::ir::{Element, Rect, Slide, TextBlock};

#[derive(Debug)]
pub(super) enum Node {
    Title(usize),
    Text(usize),
    Table(usize),
    Stack(Vec<Node>),
    Columns(Vec<(f64, Node)>),
    Canvas(Vec<usize>, &'static str),
}

impl Node {
    pub(super) fn text_ids(&self, ids: &mut Vec<(usize, bool)>) {
        match self {
            Self::Title(i) => ids.push((*i, true)),
            Self::Text(i) => ids.push((*i, false)),
            Self::Stack(nodes) => nodes.iter().for_each(|n| n.text_ids(ids)),
            Self::Columns(nodes) => nodes.iter().for_each(|(_, n)| n.text_ids(ids)),
            _ => {}
        }
    }

    fn reflows(&self) -> bool {
        match self {
            Self::Title(_) | Self::Text(_) | Self::Table(_) => true,
            Self::Stack(nodes) => nodes.iter().any(Self::reflows),
            Self::Columns(nodes) => nodes.iter().any(|(_, n)| n.reflows()),
            Self::Canvas(..) => false,
        }
    }
}

pub(super) struct Plan {
    pub node: Node,
    pub frame: Rect,
    pub fixed: Vec<usize>,
}

pub(in crate::typst_source) fn text(element: &Element) -> Option<&TextBlock> {
    match element {
        Element::Text(t) => Some(t),
        Element::Linked { element, .. } => text(element),
        _ => None,
    }
}

fn unlinked(element: &Element) -> &Element {
    match element {
        Element::Linked { element, .. } => unlinked(element),
        _ => element,
    }
}

pub(super) fn is_title(t: &TextBlock) -> bool {
    matches!(t.placeholder.as_deref(), Some("title" | "ctrTitle")) || t.role == "heading"
}

fn is_footer(t: &TextBlock) -> bool {
    matches!(
        t.placeholder.as_deref(),
        Some("dt" | "ftr" | "hdr" | "sldNum")
    )
}

fn prose(t: &TextBlock, width: f64) -> bool {
    !is_footer(t)
        && t.text_rotation.abs() < 1e-8
        && !t.mirror_x
        && !t.fit_to_frame
        && t.clip.is_none()
        && t.vertical.as_deref().is_none_or(|v| v == "horz")
        && t.columns <= 1
        && (t.placeholder.is_some()
            || t.role == "list"
            || t.role == "heading"
            || t.paragraphs.len() > 1
            || t.bounds.width >= width * 0.25)
}

pub(super) fn bounds(slide: &Slide, ids: &[usize]) -> Rect {
    ids.iter()
        .map(|&i| slide.elements[i].bounds())
        .reduce(Rect::union)
        .unwrap_or_default()
}

pub(super) fn plan(slide: &Slide) -> Result<Plan, &'static str> {
    if slide.animation.is_some() {
        return Err("animated objects keep their positions across click states");
    }
    if !slide.links.is_empty() {
        return Err("independent hyperlink regions require the original coordinates");
    }
    if slide
        .page_style
        .as_ref()
        .is_some_and(|style| style.template_positioned)
    {
        return Err("placeholder positions are part of the slide layout");
    }
    plan_visible(slide, None)
}

/// Animation keeps placement fixed, but its prose still contributes to the
/// deck's typography. Analyze each visible state instead of overlapping all
/// variants on one canvas or discarding the slide's text altogether.
pub(super) fn typography_ids(slide: &Slide) -> Vec<(usize, bool)> {
    let mut ids = Vec::new();
    if let Some(animation) = &slide.animation {
        for step in &animation.steps {
            if let Ok(plan) = plan_visible(slide, Some(&step.visible)) {
                plan.node.text_ids(&mut ids);
            }
        }
    } else if slide.links.is_empty()
        && let Ok(plan) = plan_visible(slide, None)
    {
        plan.node.text_ids(&mut ids);
    }
    // Background drawings can keep a whole slide on a fixed canvas. Long
    // top-level prose on that slide is still evidence for the body style;
    // short chart labels and captions are not. This uses the same length
    // boundary as title inference below and never descends into figure groups.
    let decorations = slide
        .page_style
        .as_ref()
        .map(|s| s.decorations.as_slice())
        .unwrap_or(&[]);
    for (i, e) in slide.elements.iter().enumerate() {
        if !decorations.contains(&i)
            && let Some(t) = text(e)
            && prose(t, slide.width)
            && !is_title(t)
            && t.paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .map(|r| r.text.chars().count())
                .sum::<usize>()
                > 160
            && !ids.iter().any(|(id, _)| *id == i)
        {
            ids.push((i, false));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn plan_visible(slide: &Slide, visible: Option<&[usize]>) -> Result<Plan, &'static str> {
    let decorations = slide
        .page_style
        .as_ref()
        .map(|s| s.decorations.as_slice())
        .unwrap_or(&[]);
    let mut ids = Vec::new();
    let mut fixed = Vec::new();
    for (i, e) in slide.elements.iter().enumerate() {
        if decorations.contains(&i) || visible.is_some_and(|ids| !ids.contains(&i)) {
            continue;
        }
        if text(e).is_some_and(is_footer) {
            fixed.push(i);
        } else {
            let b = e.bounds();
            if ![b.x, b.y, b.width, b.height].iter().all(|v| v.is_finite())
                || b.x < -0.5
                || b.y < -0.5
                || b.right() > slide.width + 0.5
                || b.bottom() > slide.height + 0.5
            {
                return Err("objects extending outside the slide require the original canvas");
            }
            ids.push(i);
        }
    }
    if ids.is_empty() {
        return Err("no body content");
    }
    let area = bounds(slide, &ids);
    let titles: Vec<_> = ids
        .iter()
        .copied()
        .filter(|&i| text(&slide.elements[i]).is_some_and(|t| is_title(t) && prose(t, slide.width)))
        .collect();
    let title = titles
        .first()
        .copied()
        .filter(|_| titles.len() == 1)
        .filter(|&i| {
            let title = slide.elements[i].bounds();
            ids.iter()
                .all(|&j| i == j || title.bottom() <= slide.elements[j].bounds().y + 0.5)
        })
        .or_else(|| {
            if titles.is_empty() {
                inferred_title(slide, &ids)
            } else {
                None
            }
        });
    let node = if let Some(title) = title {
        let body: Vec<_> = ids.iter().copied().filter(|&i| i != title).collect();
        if body.is_empty() {
            Node::Title(title)
        } else {
            Node::Stack(vec![Node::Title(title), reconstruct(slide, body, 0)])
        }
    } else {
        reconstruct(slide, ids, 0)
    };
    if !node.reflows() {
        return Err("no unambiguous prose layout; drawing relationships are retained");
    }
    // Keep the coarse content envelope and reserve room above footer placeholders.
    // Paragraph heights and gaps inside it are entirely determined by Typst.
    let mut bottom = slide.height
        - (slide.height - area.bottom()).clamp(slide.height * 0.04, slide.height * 0.08);
    for &i in fixed.iter().chain(decorations) {
        let b = slide.elements[i].bounds();
        let footer = fixed.contains(&i) && b.y > area.y;
        let low_decoration = b.y >= slide.height * 0.8
            && b.height < slide.height * 0.2
            && b.x < area.right()
            && b.right() > area.x;
        if footer
            || low_decoration
            || (b.y >= area.bottom() - 0.5 && b.height < slide.height * 0.25)
        {
            bottom = bottom.min(b.y - 4.);
        }
    }
    let frame = Rect {
        x: area.x.max(0.),
        y: area.y.max(0.),
        width: area.width,
        height: bottom - area.y.max(0.),
    };
    if frame.width <= 0. || frame.height <= 0. {
        return Err("no usable content region");
    }
    Ok(Plan { node, frame, fixed })
}

fn inferred_title(slide: &Slide, ids: &[usize]) -> Option<usize> {
    let first = *ids.iter().min_by(|&&a, &&b| {
        slide.elements[a]
            .bounds()
            .y
            .total_cmp(&slide.elements[b].bounds().y)
    })?;
    let t = text(&slide.elements[first])?;
    if !prose(t, slide.width)
        || t.bounds.y > slide.height * 0.3
        || t.paragraphs.len() != 1
        || t.paragraphs[0].bullet.is_some()
        || t.paragraphs[0].runs.iter().any(|r| r.math.is_some())
        || t.paragraphs[0]
            .runs
            .iter()
            .map(|r| r.text.chars().count())
            .sum::<usize>()
            > 160
        || ids
            .iter()
            .any(|&i| i != first && slide.elements[i].bounds().y < t.bounds.bottom() - 0.5)
    {
        return None;
    }
    let size = super::base_style(&t.paragraphs)?.size;
    let mut body_sizes: Vec<_> = ids
        .iter()
        .filter(|&&i| i != first)
        .filter_map(|&i| text(&slide.elements[i]))
        .filter(|t| prose(t, slide.width))
        .filter_map(|t| super::base_style(&t.paragraphs).map(|s| s.size))
        .collect();
    if body_sizes.is_empty() {
        return None;
    }
    body_sizes.sort_by(f64::total_cmp);
    (size >= body_sizes[body_sizes.len() / 2] * 1.25).then_some(first)
}

fn reconstruct(slide: &Slide, ids: Vec<usize>, depth: usize) -> Node {
    if ids.len() == 1 {
        let i = ids[0];
        match unlinked(&slide.elements[i]) {
            Element::Text(t) if prose(t, slide.width) => {
                return if is_title(t) {
                    Node::Title(i)
                } else {
                    Node::Text(i)
                };
            }
            Element::Table(t) if t.cells.iter().all(|c| c.vertical.is_none()) => {
                return Node::Table(i);
            }
            _ => return Node::Canvas(ids, "figure or positioned label"),
        }
    }
    if depth >= 12
        || ids
            .iter()
            .any(|&i| matches!(unlinked(&slide.elements[i]), Element::Shape(_)))
    {
        return Node::Canvas(ids, "drawing geometry and its labels stay together");
    }
    // Prefer columns before rows: each column can then contain its own paragraphs.
    let columns = partition(slide, &ids, true, 8.);
    if (2..=3).contains(&columns.len()) {
        return Node::Columns(
            columns
                .into_iter()
                .map(|ids| {
                    (
                        bounds(slide, &ids).width.max(1.),
                        reconstruct(slide, ids, depth + 1),
                    )
                })
                .collect(),
        );
    }
    let rows = partition(slide, &ids, false, 0.5);
    if rows.len() > 1 {
        return Node::Stack(
            rows.into_iter()
                .map(|ids| reconstruct(slide, ids, depth + 1))
                .collect(),
        );
    }
    Node::Canvas(
        ids,
        "overlapping or ambiguous objects retain their relative positions",
    )
}

fn partition(slide: &Slide, ids: &[usize], horizontal: bool, gap: f64) -> Vec<Vec<usize>> {
    let interval = |i: usize| {
        let b = slide.elements[i].bounds();
        if horizontal {
            (b.x, b.right())
        } else {
            (b.y, b.bottom())
        }
    };
    let mut sorted = ids.to_vec();
    sorted.sort_by(|&a, &b| interval(a).0.total_cmp(&interval(b).0));
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut end = f64::NEG_INFINITY;
    for id in sorted {
        let (start, stop) = interval(id);
        if start >= end + gap {
            groups.push(Vec::new());
        }
        groups.last_mut().unwrap().push(id);
        end = end.max(stop);
    }
    // Paint order matters inside a canvas, even if its spatial order differs.
    for group in &mut groups {
        group.sort_unstable();
    }
    groups
}
