//! Category coordinates, calendar axes, and hierarchical labels.
use super::{
    Context, Element, Node, Plot, Rect, Result, Series, axes, child, date_axis, flag, label, model,
    polyline, shape_stroke, text_style, val,
};

pub(super) struct Categories<'a, 's> {
    pub(super) dates: Option<date_axis::Categories>,
    pub(super) low: f64,
    pub(super) high: f64,
    pub(super) reversed: bool,
    pub(super) shared: Vec<&'s Series<'a>>,
    pub(super) mid_category: bool,
}

impl<'a, 's> Categories<'a, 's> {
    pub(super) fn read(
        data: &'s model::Chart<'a>,
        kind: Node<'a, 'a>,
        axes: &axes::Axes<'a>,
    ) -> Result<Self> {
        let kind = &kind;
        let groups = &data.groups;
        let n = axes.count;
        let value_axis = axes.value;
        let cat_axis = axes.category;
        let area_chart = kind.tag_name().name() == "areaChart";
        let stock_chart = kind.tag_name().name() == "stockChart";
        let cat_reversed = cat_axis
            .and_then(|n| child(n, "scaling"))
            .is_some_and(|n| val(n, "orientation", "minMax") == "maxMin");
        let mid_category = n > 1
            && ((area_chart
                && value_axis.is_none_or(|a| val(a, "crossBetween", "midCat") != "between"))
                || (stock_chart
                    && value_axis.is_some_and(|a| val(a, "crossBetween", "between") == "midCat")));
        let shared_categories: Vec<_> = groups
            .iter()
            .filter(|group| {
                group.node == *kind
                    || cat_axis.is_some_and(|axis| model::shares_axis(group.node, axis))
            })
            .flat_map(|group| &group.series)
            .collect();
        let dates = date_axis::Categories::read(cat_axis, &shared_categories, mid_category)?;
        let (mut cat_low, mut cat_high): (f64, f64) = if mid_category {
            (1., n as f64)
        } else {
            (0.5, n as f64 + 0.5)
        };
        for s in &shared_categories {
            for trend in &s.trendlines {
                let [low, high] = trend.domain();
                cat_low = cat_low.min(low);
                cat_high = cat_high.max(high);
            }
        }

        Ok(Self {
            dates,
            low: cat_low,
            high: cat_high,
            reversed: cat_reversed,
            shared: shared_categories,
            mid_category,
        })
    }
    pub(super) fn coordinate(&self, value: f64, area: Rect, horizontal: bool) -> f64 {
        let fraction = self.dates.as_ref().map_or_else(
            || {
                let fraction = (value - self.low) / (self.high - self.low);
                if self.reversed {
                    1. - fraction
                } else {
                    fraction
                }
            },
            |dates| dates.fraction(value, self.reversed),
        );
        if horizontal {
            area.y + fraction * area.height
        } else {
            area.x + fraction * area.width
        }
    }
    pub(super) fn position(
        &self,
        series: &Series<'_>,
        index: usize,
        area: Rect,
        horizontal: bool,
    ) -> f64 {
        let value = series
            .dates
            .as_ref()
            .map_or(Some((index + 1) as f64), |dates| {
                dates.positions.get(index).copied()
            });
        value.map_or(f64::NAN, |value| self.coordinate(value, area, horizontal))
    }
}

impl<'a> Plot<'a, '_> {
    pub(super) fn draw_category_axis(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        category_layout: &Categories<'_, '_>,
        drawn_axes: &mut std::collections::BTreeSet<&'a str>,
    ) -> Result<()> {
        let series = self.series;
        let area = self.layout.area;
        let bounds = self.layout.bounds;
        let base = &self.layout.base;
        let n = self.axes.count;
        let horizontal = self.axes.horizontal;
        let cat_axis = self.axes.category;
        let categories = &series[0].categories;
        let dates = &category_layout.dates;
        let cat_reversed = category_layout.reversed;
        let shared_categories = &category_layout.shared;
        let coord = |v| self.axes.coordinate(v, area);
        let cat_coordinate = |v| category_layout.coordinate(v, area, horizontal);
        let cat_position = |s: &Series<'_>, i| category_layout.position(s, i, area, horizontal);
        if let Some(axis) = cat_axis
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            let style = text_style(ctx, axis, base)?;
            if val(axis, "tickLblPos", "nextTo") != "none"
                && let Some(hierarchy) = shared_categories.iter().find_map(|s| s.hierarchy.as_ref())
            {
                hierarchy.draw(ctx, out, axis, area, n, cat_coordinate, horizontal, &style)?;
            } else if val(axis, "tickLblPos", "nextTo") != "none" {
                let labels = dates.as_ref().map_or_else(
                    || {
                        (0..n)
                            .map(|i| {
                                (
                                    cat_position(&series[0], i),
                                    categories.get(i).cloned().unwrap_or_default(),
                                )
                            })
                            .collect::<Vec<_>>()
                    },
                    |dates| {
                        dates
                            .labels(cat_reversed)
                            .map(|(f, label)| {
                                (
                                    if horizontal {
                                        area.y + f * area.height
                                    } else {
                                        area.x + f * area.width
                                    },
                                    label,
                                )
                            })
                            .collect()
                    },
                );
                for (c, text) in labels {
                    let b = if horizontal {
                        Rect {
                            x: bounds.x,
                            y: c - style.size / 2.,
                            width: area.x - bounds.x - 4.,
                            height: 22.,
                        }
                    } else {
                        Rect {
                            x: c - area.width / n as f64 / 2.,
                            y: area.bottom() + 4.,
                            width: area.width / n as f64,
                            height: 24.,
                        }
                    };
                    label(
                        out,
                        &ctx.source,
                        b,
                        &text,
                        &style,
                        if horizontal { "r" } else { "ctr" },
                    );
                }
            }
            if let Some(line) = shape_stroke(ctx, axis) {
                let zero = coord(0.);
                polyline(
                    out,
                    if horizontal {
                        vec![[zero, area.y], [zero, area.bottom()]]
                    } else {
                        vec![[area.x, zero], [area.right(), zero]]
                    },
                    None,
                    Some(line),
                    false,
                );
            }
        }

        Ok(())
    }
}
