//! Semantic equation rows and explicit break metadata.
use super::{
    Content, M, Result, SequenceElem, StyleChain, convert_inner, empty, ensure, layout, metadata,
};

pub(super) fn convert_sequence(
    layout: &layout::Layout,
    sequence: &SequenceElem,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    convert_children(layout, &sequence.children, styles, block)
}

pub(super) fn convert_children(
    layout: &layout::Layout,
    children: &[Content],
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    use metadata::Marker;

    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut equations = false;
    let mut index = 0;
    while index < children.len() {
        let child = &children[index];
        match Marker::read(child)? {
            Some(Marker::Equations) => equations = true,
            Some(Marker::Break(align_at, target)) => {
                let mut end = index + 1;
                let mut depth = 1;
                while end < children.len() {
                    match Marker::read(&children[end])? {
                        Some(Marker::Break(..)) => depth += 1,
                        Some(Marker::EndBreak) => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    end += 1;
                }
                ensure!(depth == 0, "math-break metadata has no closing marker");
                let mut start = index + 1;
                if children
                    .get(start)
                    .is_some_and(|c| c.elem().name() == "linebreak")
                {
                    start += 1;
                }
                row.push(M::Break {
                    body: Box::new(convert_children(
                        layout,
                        &children[start..end],
                        styles,
                        block,
                    )?),
                    align_at,
                    target,
                });
                index = end;
            }
            Some(Marker::EndBreak) => {
                anyhow::bail!("math-break-end metadata has no opening marker")
            }
            Some(_) => {}
            None if child.elem().name() == "linebreak" => rows.push(std::mem::take(&mut row)),
            None => row.push(convert_inner(layout, child, styles, block)?),
        }
        index += 1;
    }
    rows.push(row);
    if equations {
        return Ok(M::Equations(
            rows.into_iter().map(sequence_expression).collect(),
        ));
    }
    while rows.last().is_some_and(|row| row.iter().all(empty)) {
        rows.pop();
    }
    Ok(match rows.len() {
        0 => M::Sequence(Vec::new()),
        1 => sequence_expression(rows.pop().unwrap()),
        _ => M::Rows(rows.into_iter().map(sequence_expression).collect()),
    })
}

pub(super) fn sequence_expression(mut items: Vec<M>) -> M {
    if items.len() == 1 {
        items.pop().unwrap()
    } else {
        M::Sequence(items)
    }
}
