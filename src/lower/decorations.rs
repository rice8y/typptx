//! Carry page-decoration provenance into the portable model. Repeated body
//! content is never evidence that an object belongs to a slide master.
use crate::compiler::capture::{Capture, page_decoration};
use crate::ir::{Element, Slide};

pub(super) fn decoration(capture: &Capture, page: usize, ids: &[usize]) -> bool {
    !ids.is_empty()
        && ids.iter().all(|&id| {
            capture.pages[page][id]
                .ancestors
                .iter()
                .any(|&node| page_decoration(&capture.nodes[node].content))
        })
}

pub(super) fn append(slide: &mut Slide, elements: Vec<Element>, decoration: bool) {
    let elements = if decoration && slide.page_style.is_some() {
        elements.into_iter().flat_map(split_labels).collect()
    } else {
        elements
    };
    if decoration && let Some(style) = &mut slide.page_style {
        style
            .decorations
            .extend(slide.elements.len()..slide.elements.len() + elements.len());
    }
    slide.elements.extend(elements);
}

/// Page furniture often places a fixed label and a counter on the same line
/// with `h(1fr)`. The compiler records that separation as a measured tab. Keep
/// those independently positioned labels editable without sharing the counter.
/// Wrapped prose, complex runs, and ordinary body paragraphs remain intact.
fn split_labels(element: Element) -> Vec<Element> {
    let Element::Text(text) = &element else {
        return vec![element];
    };
    let [paragraph] = text.paragraphs.as_slice() else {
        return vec![element];
    };
    if text.wrap
        || text.mirror_x
        || text.vertical.is_some()
        || text.clip.is_some()
        || text.font_scale.is_some()
        || paragraph.rtl
        || paragraph.alignment != "l"
        || paragraph.bullet.is_some()
        || !paragraph.lines.is_empty()
        || paragraph.margin_left != 0.
        || paragraph.margin_right != 0.
        || paragraph.indent != 0.
        || paragraph.tab_stops.is_empty()
    {
        return vec![element];
    }
    let labels: Vec<_> = paragraph.runs.split(|run| run.text == "\t").collect();
    let Some(first) = paragraph.runs.first() else {
        return vec![element];
    };
    if labels.len() != paragraph.tab_stops.len() + 1
        || paragraph.runs.iter().any(|run| {
            run.math.is_some()
                || run.source_line != 0
                // Splitting must not change the paragraph's font metrics or
                // baseline. Mixed-size or mixed-font labels stay together.
                || run.style.font != first.style.font
                || run.style.size != first.style.size
                || run.style.bold != first.style.bold
                || run.style.italic != first.style.italic
                || run.style.baseline != 0.
                || run.text != "\t"
                    && (run.text.contains(['\t', '\n', '\r'])
                        || run.source_width.is_none_or(|w| !w.is_finite() || w < 0.))
        })
        || labels.iter().any(|label| label.is_empty())
    {
        return vec![element];
    }
    let mut result = Vec::new();
    for (i, (label, offset)) in labels
        .into_iter()
        .zip(std::iter::once(0.).chain(paragraph.tab_stops.iter().copied()))
        .enumerate()
    {
        let width: f64 = label
            .iter()
            .map(|run| run.source_width.unwrap() * run.style.size)
            .sum();
        let mut block = text.clone();
        block.source_id = format!("{}:label{i}", text.source_id);
        block.bounds.x += offset;
        block.bounds.width = width + 1.;
        block.paragraphs[0].runs = label.to_vec();
        block.paragraphs[0].tab_stops.clear();
        result.push(Element::Text(block));
    }
    result
}
