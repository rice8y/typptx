//! Chart frame, title, legend space, and category tier layout.
use super::{
    Context, Element, Node, Rect, Result, TextStyle, category, child, content, ensure, flag, label,
    model, rectangle, text, text_style, val, value,
};

pub(super) struct Layout<'a> {
    pub(super) bounds: Rect,
    pub(super) area: Rect,
    pub(super) base: TextStyle,
    pub(super) legend: Option<Node<'a, 'a>>,
    pub(super) legend_size: f64,
}

pub(super) fn draw<'a>(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    root: Node<'a, 'a>,
    data: &model::Chart<'a>,
    bounds: Rect,
) -> Result<Layout<'a>> {
    let chart = data.node;
    let plot = data.plot;
    let groups = &data.groups;
    let series_index = data.series_count;
    let mut base = text::base_style(ctx);
    base.size = 10.;
    base.kerning = false;
    base.color = [89, 89, 89, 255];
    base = text_style(ctx, root, &base)?;
    let first_series = data.first_series();
    let pie = data.is_pie();
    let title = child(chart, "title");
    let title_text = title
        .map(|n| {
            if let Ok(Some(value)) = content::text(n) {
                return value;
            }
            if series_index == 1 {
                first_series.name.clone()
            } else {
                "Chart Title".into()
            }
        })
        .unwrap_or_default();
    let legend = child(chart, "legend");
    let legend_pos = legend.map(|n| val(n, "legendPos", "r")).unwrap_or("");
    let mut area = Rect {
        x: bounds.x + if pie { 10. } else { 35. },
        y: bounds.y + if title_text.is_empty() { 12. } else { 35. },
        width: bounds.width - if pie { 20. } else { 50. },
        height: bounds.height - if title_text.is_empty() { 35. } else { 58. },
    };
    let legend_size = if matches!(legend_pos, "l" | "r" | "tr") {
        bounds.width * 0.22
    } else {
        22.
    };
    if legend.is_some_and(|n| !flag(n, "overlay", false)) {
        match legend_pos {
            "l" => {
                area.x += legend_size;
                area.width -= legend_size;
            }
            "r" | "tr" => area.width -= legend_size,
            "t" => {
                area.y += legend_size;
                area.height -= legend_size;
            }
            _ => area.height -= legend_size,
        }
    }
    let axis_titles = content::axis_titles(plot)?;
    for side in ["l", "r", "t", "b"] {
        let mut title_space = 0.0_f64;
        for (axis, _) in &axis_titles {
            if val(*axis, "axPos", "l") == side {
                let style = text_style(ctx, child(*axis, "title").unwrap(), &base)?;
                title_space = title_space.max(style.size * 1.8);
            }
        }
        if title_space > 0. {
            match side {
                "l" => {
                    area.x += title_space;
                    area.width -= title_space;
                }
                "r" => area.width -= title_space,
                "t" => {
                    area.y += title_space;
                    area.height -= title_space;
                }
                _ => area.height -= title_space,
            }
        }
    }
    // Reserve room for all visible category tiers before applying an explicit
    // plot rectangle. Keep title offsets consistent with the added label space.
    let mut label_space: [f64; 4] = [35., 35., 26., 26.];
    let mut extra_space: [f64; 4] = [0.; 4];
    for axis in plot
        .children()
        .filter(|n| matches!(n.tag_name().name(), "catAx" | "dateAx"))
    {
        if flag(axis, "delete", false) || val(axis, "tickLblPos", "nextTo") == "none" {
            continue;
        }
        let selected = groups.iter().find_map(|group| {
            let kind = group.node;
            let uses_category_axis = !matches!(
                kind.tag_name().name(),
                "pieChart" | "doughnutChart" | "radarChart"
            );
            if !uses_category_axis || !model::shares_axis(kind, axis) {
                return None;
            }
            let hierarchy = group
                .series
                .iter()
                .find_map(|series| series.hierarchy.as_ref())?;
            Some((kind, hierarchy))
        });
        if let Some((kind, hierarchy)) = selected {
            let horizontal =
                kind.tag_name().name() == "barChart" && val(kind, "barDir", "col") == "bar";
            let style = text_style(ctx, axis, &base)?;
            let side = category::side(axis, horizontal);
            let index = match side {
                "l" => 0,
                "r" => 1,
                "t" => 2,
                _ => 3,
            };
            let space = hierarchy.extent(axis, style.size, horizontal);
            label_space[index] = label_space[index].max(space);
            extra_space[index] =
                extra_space[index].max((space - [35., 15., 12., 23.][index]).max(0.));
        }
    }
    area.x += extra_space[0];
    area.y += extra_space[2];
    area.width -= extra_space[0] + extra_space[1];
    area.height -= extra_space[2] + extra_space[3];
    if let Some(manual) = child(plot, "layout").and_then(|n| child(n, "manualLayout")) {
        area = Rect {
            x: bounds.x + value(manual, "x", (area.x - bounds.x) / bounds.width) * bounds.width,
            y: bounds.y + value(manual, "y", (area.y - bounds.y) / bounds.height) * bounds.height,
            width: value(manual, "w", area.width / bounds.width) * bounds.width,
            height: value(manual, "h", area.height / bounds.height) * bounds.height,
        };
    }
    ensure!(
        area.width > 0. && area.height > 0.,
        "chart frame too small for its labels"
    );
    if let Some(title) = title {
        let mut style = text_style(ctx, title, &base)?;
        if child(title, "txPr").is_none() {
            style.size = base.size * 1.4;
        }
        label(
            out,
            &ctx.source,
            Rect {
                x: bounds.x + 4.,
                y: bounds.y + 4.,
                width: bounds.width - 8.,
                height: 26.,
            },
            &title_text,
            &style,
            "ctr",
        );
    }
    if let Some(p) = child(plot, "spPr") {
        rectangle(
            out,
            area,
            ctx.theme.brush(p, None),
            child(p, "ln").and_then(|n| ctx.theme.stroke(n, None)),
        );
    }
    content::draw_axis_titles(ctx, out, &axis_titles, area, &base, label_space)?;

    Ok(Layout {
        bounds,
        area,
        base,
        legend,
        legend_size,
    })
}
