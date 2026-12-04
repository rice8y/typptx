use super::{Node, boolean, child};

pub(super) fn layers<'a>(
    style: Node<'a, 'a>,
    props: Option<Node<'_, '_>>,
    [row, col]: [usize; 2],
    [row_span, col_span]: [usize; 2],
    [rows, cols]: [usize; 2],
) -> Vec<Node<'a, 'a>> {
    let enabled = |flag| props.is_some_and(|p| boolean(p, flag, false));
    let first_row = row == 0 && enabled("firstRow");
    let last_row = row + row_span == rows && enabled("lastRow");
    let first_col = col == 0 && enabled("firstCol");
    let last_col = col + col_span == cols && enabled("lastCol");
    let mut layers: Vec<_> = child(style, "wholeTbl").into_iter().collect();
    for (flag, first, index, odd, even) in [
        ("bandRow", "firstRow", row, "band1H", "band2H"),
        ("bandCol", "firstCol", col, "band1V", "band2V"),
    ] {
        // PowerPoint offsets the bands only if the enabled header has a style.
        let offset = usize::from(enabled(first) && child(style, first).is_some());
        let band = if index.saturating_sub(offset) % 2 == 0 {
            odd
        } else {
            even
        };
        if enabled(flag) {
            layers.extend(child(style, band));
        }
    }
    // MS-OI29500 2.1.1265: resolve overlapping parts from least to most specific.
    // Corners require both their row and column flags, including one-cell tables.
    for (name, applies) in [
        ("lastCol", last_col),
        ("firstCol", first_col),
        ("lastRow", last_row),
        ("seCell", last_row && last_col),
        ("swCell", last_row && first_col),
        ("firstRow", first_row),
        ("neCell", first_row && last_col),
        ("nwCell", first_row && first_col),
    ] {
        if applies {
            layers.extend(child(style, name));
        }
    }
    layers
}

pub(super) fn toggle(style: Node<'_, '_>, name: &str, value: &mut bool) {
    match style.attribute(name) {
        Some("on") => *value = true,
        Some("off") => *value = false,
        // ST_OnOffStyleType uses "def" for inheritance, not false.
        _ => {}
    }
}
