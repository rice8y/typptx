//! Legend entries for series, pie slices, surfaces, and trend lines.
use super::{
    Context, Element, Rect, Result, children, flag, label, layout, model, point_fill, polyline,
    rectangle, text_style, three_d, val, value,
};

pub(super) fn draw(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    data: &model::Chart<'_>,
    layout: &layout::Layout<'_>,
) -> Result<()> {
    let plot = data.plot;
    let groups = &data.groups;
    let first_series = data.first_series();
    let pie = data.is_pie();
    let bounds = layout.bounds;
    let area = layout.area;
    let base = &layout.base;
    let legend = layout.legend;
    let legend_size = layout.legend_size;
    let legend_pos = legend.map(|n| val(n, "legendPos", "r")).unwrap_or("");
    if let Some(legend) = legend {
        let style = text_style(ctx, legend, base)?;
        let mut entries: Vec<_> = if matches!(
            data.primary_kind().tag_name().name(),
            "surfaceChart" | "surface3DChart"
        ) {
            three_d::legend(ctx, plot, data.primary_kind(), &groups[0].series)?
                .into_iter()
                .map(|(name, paint)| (name, Some(paint), None, None))
                .collect()
        } else if pie {
            (0..first_series.values.len())
                .map(|i| {
                    (
                        first_series.categories.get(i).cloned().unwrap_or_default(),
                        Some(point_fill(ctx, first_series, i, true)),
                        None,
                        None,
                    )
                })
                .collect()
        } else {
            groups
                .iter()
                .flat_map(|group| &group.series)
                .map(|s| (s.name.clone(), Some(s.fill.clone()), None, Some(s)))
                .collect()
        };
        if !pie {
            entries.extend(
                groups
                    .iter()
                    .flat_map(|group| &group.series)
                    .flat_map(|s| &s.trendlines)
                    .map(|t| (t.name.clone(), None, t.stroke.clone(), None)),
            );
        }
        let entries: Vec<_> = entries
            .into_iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                (!children(legend, "legendEntry")
                    .any(|n| value(n, "idx", -1.) == i as f64 && flag(n, "delete", false)))
                .then_some(entry)
            })
            .collect();
        let vertical = matches!(legend_pos, "r" | "l" | "tr");
        let widths: Vec<_> = entries
            .iter()
            .map(|(name, _, _, _)| (name.chars().count() as f64 * style.size * 0.5 + 16.).max(28.))
            .collect();
        let total: f64 = widths.iter().sum();
        let mut x = if vertical {
            if legend_pos == "l" {
                bounds.x + 3.
            } else {
                bounds.right() - legend_size + 3.
            }
        } else {
            bounds.x + (bounds.width - total) / 2.
        };
        let mut y = if vertical {
            bounds.y + (bounds.height - entries.len() as f64 * (style.size + 7.)) / 2.
        } else if legend_pos == "t" {
            area.y - legend_size + 2.
        } else {
            bounds.bottom() - style.size - 8.
        };
        for ((name, fill, stroke, series), width) in entries.iter().zip(widths) {
            if !series.is_some_and(|s| {
                s.pictures
                    .draw(out, None, [x + 2.5, y + style.size * 0.3 + 2.5], Some(5.))
            }) {
                rectangle(
                    out,
                    Rect {
                        x,
                        y: y + style.size * 0.3,
                        width: 5.,
                        height: 5.,
                    },
                    fill.clone(),
                    None,
                );
            }
            if stroke.is_some() {
                polyline(
                    out,
                    vec![[x, y + style.size * 0.6], [x + 6., y + style.size * 0.6]],
                    None,
                    stroke.clone(),
                    false,
                );
            }
            label(
                out,
                &ctx.source,
                Rect {
                    x: x + 8.,
                    y,
                    width: if vertical {
                        legend_size - 12.
                    } else {
                        width - 8.
                    },
                    height: style.size + 8.,
                },
                name,
                &style,
                "l",
            );
            if vertical {
                y += style.size + 7.;
            } else {
                x += width;
            }
        }
    }

    Ok(())
}
