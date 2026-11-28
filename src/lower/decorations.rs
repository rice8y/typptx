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
    if decoration && let Some(style) = &mut slide.page_style {
        style
            .decorations
            .extend(slide.elements.len()..slide.elements.len() + elements.len());
    }
    slide.elements.extend(elements);
}
