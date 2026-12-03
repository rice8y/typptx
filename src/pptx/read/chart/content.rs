use super::*;

pub(super) const C15: &str = "http://schemas.microsoft.com/office/drawing/2012/chart";

pub(super) fn visible(node: Node<'_, '_>) -> bool {
    node.is_element()
        && !node.ancestors().any(|n| {
            n.tag_name().namespace() == Some(C15)
                && n.tag_name().name().starts_with("filtered")
                && n.tag_name().name().ends_with("Series")
        })
}

pub(super) fn extension<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    child(node, "extLst")?
        .children()
        .filter(|n| supported_element(*n))
        .flat_map(|n| n.children())
        .find(|n| n.has_tag_name((C15, name)))
}

pub(super) fn blanks<'a>(chart: Node<'a, 'a>, kind: Node<'a, 'a>) -> &'a str {
    let mode = val(chart, "dispBlanksAs", "gap");
    let name = kind.tag_name().name();
    if matches!(name, "lineChart" | "areaChart")
        && matches!(
            val(kind, "grouping", "standard"),
            "stacked" | "percentStacked"
        )
    {
        "zero"
    } else if mode == "span"
        && matches!(
            name,
            "areaChart" | "barChart" | "pieChart" | "doughnutChart"
        )
    {
        "gap"
    } else {
        mode
    }
}

// Decode once: _x005F_x0041_ represents the literal text _x0041_. Use UTF-16
// units so adjacent escapes for a surrogate pair also produce one character.
pub(super) fn xstring(value: &str) -> String {
    let mut units = Vec::new();
    let mut remaining = value;
    while !remaining.is_empty() {
        let bytes = remaining.as_bytes();
        if bytes.len() >= 7
            && bytes.starts_with(b"_x")
            && bytes[6] == b'_'
            && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
        {
            units.push(u16::from_str_radix(&remaining[2..6], 16).unwrap());
            remaining = &remaining[7..];
        } else {
            let c = remaining.chars().next().unwrap();
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            remaining = &remaining[c.len_utf8()..];
        }
    }
    String::from_utf16_lossy(&units)
}

pub(super) fn text(node: Node<'_, '_>) -> Result<Option<String>> {
    let Some(tx) = child(node, "tx") else {
        return Ok(None);
    };
    if let Some(rich) = child(tx, "rich") {
        let paragraphs: Vec<String> = children(rich, "p")
            .map(|p| {
                p.descendants()
                    .filter(|n| supported_element(*n))
                    .filter_map(|n| match n.tag_name().name() {
                        "t" => n.text(),
                        "br" => Some("\n"),
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        Ok(Some(paragraphs.join("\n")))
    } else {
        Ok(Some(
            cache(tx)?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
        ))
    }
}

pub(super) fn axis_titles<'a>(plot: Node<'a, 'a>) -> Result<Vec<(Node<'a, 'a>, String)>> {
    let mut titles = Vec::new();
    for axis in plot
        .children()
        .filter(|n| supported_element(*n) && n.tag_name().name().ends_with("Ax"))
    {
        if !flag(axis, "delete", false)
            && let Some(title) = child(axis, "title")
            && let Some(value) = text(title)?
            && !value.is_empty()
        {
            titles.push((axis, value));
        }
    }
    Ok(titles)
}

pub(super) fn draw_axis_titles(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    titles: &[(Node<'_, '_>, String)],
    area: Rect,
    base: &TextStyle,
    label_space: [f64; 4],
) -> Result<()> {
    for (axis, value) in titles {
        let style = text_style(ctx, child(*axis, "title").unwrap(), base)?;
        let height = style.size * 1.8;
        let side = val(*axis, "axPos", "l");
        let vertical = matches!(side, "l" | "r");
        let center = match side {
            "l" => [
                area.x - label_space[0] - height / 2.,
                area.y + area.height / 2.,
            ],
            "r" => [
                area.right() + label_space[1] + height / 2.,
                area.y + area.height / 2.,
            ],
            "t" => [
                area.x + area.width / 2.,
                area.y - label_space[2] - height / 2.,
            ],
            _ => [
                area.x + area.width / 2.,
                area.bottom() + label_space[3] + height / 2.,
            ],
        };
        let width = if vertical { area.height } else { area.width };
        let bounds = Rect {
            x: center[0] - width / 2.,
            y: center[1] - height / 2.,
            width,
            height,
        };
        let mut elements = Vec::new();
        label(&mut elements, &ctx.source, bounds, value, &style, "ctr");
        if vertical {
            // Rotate the horizontal text frame about its center as one object.
            let group = ObjectGroup {
                bounds,
                content_bounds: bounds,
                rotation: if side == "l" { 270. } else { 90. },
                opacity: 1.,
                effect: None,
                flip_x: false,
                flip_y: false,
                elements,
            };
            out.push(Element::Group(group));
        } else {
            out.extend(elements);
        }
    }
    Ok(())
}
