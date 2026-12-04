//! Matrices, vectors, cases, and native augmentation separators.
use super::{
    CasesElem, M, MatElem, Result, StyleChain, VecElem, alignment, convert_inner, delimited,
    ensure, layout,
};

pub(super) fn matrix(
    layout: &layout::Layout,
    matrix: &typst::foundations::Packed<MatElem>,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    let rows: Vec<Vec<M>> = matrix
        .rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|c| convert_inner(layout, c, styles, block))
                .collect()
        })
        .collect::<Result<_>>()?;
    let mut separators = Vec::new();
    if let Some(augment) = matrix.augment.get_cloned(styles) {
        let columns = rows.first().map_or(0, Vec::len) as isize;
        let custom = !augment.hline.0.is_empty()
            || !augment.stroke.is_auto()
            || augment.vline.0.iter().any(|&offset| {
                let boundary = if offset < 0 { columns + offset } else { offset };
                boundary == 0 || boundary == columns
            });
        ensure!(
            !custom,
            "horizontal, styled, or outer matrix rules need layout information from Office; source-positioned lines can overlap the reflowed equation; use --math-format svg"
        );
        if !augment.vline.0.is_empty() {
            // The writer aligns matrix segments with zero-width phantoms
            // carrying the complete source row's ascent and descent.
            for &offset in &augment.vline.0 {
                let boundary = if offset < 0 { columns + offset } else { offset };
                ensure!(
                    boundary > 0 && boundary < columns,
                    "invalid matrix augmentation offset"
                );
                separators.push(boundary as usize);
            }
            separators.sort_unstable();
            separators.dedup();
        }
    }
    Ok(delimited(
        matrix.delim.get(styles),
        M::Matrix {
            rows,
            alignment: alignment(matrix.align.get(styles)).into(),
            separators,
        },
    ))
}

pub(super) fn vector(
    layout: &layout::Layout,
    vector: &typst::foundations::Packed<VecElem>,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    let rows = vector
        .children
        .iter()
        .map(|c| Ok(vec![convert_inner(layout, c, styles, block)?]))
        .collect::<Result<_>>()?;
    Ok(delimited(
        vector.delim.get(styles),
        M::Matrix {
            rows,
            alignment: alignment(vector.align.get(styles)).into(),
            separators: vec![],
        },
    ))
}

pub(super) fn cases(
    layout: &layout::Layout,
    cases: &typst::foundations::Packed<CasesElem>,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    let body = M::Matrix {
        rows: cases
            .children
            .iter()
            .map(|c| Ok(vec![convert_inner(layout, c, styles, block)?]))
            .collect::<Result<_>>()?,
        alignment: "left".into(),
        separators: vec![],
    };
    let delim = cases.delim.get(styles);
    Ok(M::Delimiter {
        min_size: None,
        open: if cases.reverse.get(styles) {
            String::new()
        } else {
            delim.open().map(String::from).unwrap_or_default()
        },
        close: if cases.reverse.get(styles) {
            delim.close().map(String::from).unwrap_or_default()
        } else {
            String::new()
        },
        body: Box::new(body),
    })
}
