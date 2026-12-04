//! Axis selection and ranges shared by related plot groups.
use super::{
    BTreeMap, Context, Element, Node, Plot, Rect, Result, axis, axis_data, child, children,
    data_range, draw_x_axis, ensure, flag, grid_stroke, label, logarithmic_values, model, numeric,
    polyline, text_style, val, xy_plot,
};

pub(super) struct Axes<'a> {
    pub(super) x: Option<Node<'a, 'a>>,
    pub(super) value: Option<Node<'a, 'a>>,
    pub(super) category: Option<Node<'a, 'a>>,
    pub(super) scale: axis::Scale,
    pub(super) x_scale: Option<axis::Scale>,
    pub(super) count: usize,
    pub(super) horizontal: bool,
    pub(super) scatter: bool,
    pub(super) stacked: bool,
    pub(super) percent: bool,
}

impl<'a> Axes<'a> {
    pub(super) fn read(
        data: &model::Chart<'a>,
        kind: Node<'a, 'a>,
        axes: &BTreeMap<&str, Node<'a, 'a>>,
    ) -> Result<Self> {
        let groups = &data.groups;
        let kind = &kind;
        let own_axes: Vec<_> = children(*kind, "axId")
            .filter_map(|n| axes.get(n.attribute("val").unwrap_or("")))
            .copied()
            .collect();
        let scatter = xy_plot(*kind);
        let x_axis = if scatter {
            own_axes.first().copied()
        } else {
            None
        };
        let value_axis = if scatter {
            own_axes.get(1).copied()
        } else {
            own_axes
                .iter()
                .find(|n| n.tag_name().name() == "valAx")
                .copied()
        };
        if scatter {
            ensure!(
                x_axis.is_some() && value_axis.is_some(),
                "XY chart requires x and y axes"
            );
        }
        let cat_axis = own_axes
            .iter()
            .find(|n| n.tag_name().name() != "valAx")
            .copied();
        let grouping = val(*kind, "grouping", "standard");
        let stacked = matches!(grouping, "stacked" | "percentStacked");
        let percent = grouping == "percentStacked";
        // Plot groups that reference the same value axis must share one range.
        // Secondary axes remain independent; stacked totals are computed within
        // each plot group before their ranges are combined.
        let n = groups
            .iter()
            .filter(|group| {
                group.node == *kind
                    || cat_axis.is_some_and(|axis| model::shares_axis(group.node, axis))
            })
            .flat_map(|group| &group.series)
            .map(|s| s.values.len())
            .max()
            .unwrap_or(0);
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for group in groups {
            let plot = &group.node;
            let data = &group.series;
            if *plot == *kind || value_axis.is_some_and(|axis| model::shares_axis(*plot, axis)) {
                let (a, b) = data_range(*plot, data);
                low = low.min(a);
                high = high.max(b);
            }
        }
        if value_axis
            .and_then(|a| child(a, "scaling"))
            .and_then(|s| child(s, "logBase"))
            .is_some()
        {
            let mut values = Vec::new();
            for group in groups {
                let plot = &group.node;
                let series = &group.series;
                if *plot != *kind && !value_axis.is_some_and(|a| model::shares_axis(*plot, a)) {
                    continue;
                }
                values.extend(logarithmic_values(*plot, series)?);
            }
            low = values.iter().copied().fold(f64::INFINITY, f64::min);
            high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        }
        let scale = axis::Scale::new(value_axis, low, high)?;
        let x_scale = if scatter {
            let logarithmic = x_axis
                .and_then(|a| child(a, "scaling"))
                .and_then(|s| child(s, "logBase"))
                .is_some();
            let mut values = Vec::new();
            for group in groups {
                let plot = &group.node;
                let series = &group.series;
                if *plot == *kind || x_axis.is_some_and(|a| model::shares_axis(*plot, a)) {
                    for series in series {
                        values.extend(axis_data(series, true, true, logarithmic)?);
                    }
                }
            }
            ensure!(!values.is_empty(), "scatter chart has no x data");
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            Some(axis::Scale::new(x_axis, min, max)?)
        } else {
            None
        };
        let horizontal =
            kind.tag_name().name() == "barChart" && val(*kind, "barDir", "col") == "bar";

        Ok(Self {
            x: x_axis,
            value: value_axis,
            category: cat_axis,
            scale,
            x_scale,
            count: n,
            horizontal,
            scatter,
            stacked,
            percent,
        })
    }
    pub(super) fn coordinate(&self, value: f64, area: Rect) -> f64 {
        let fraction = self.scale.fraction(value).clamp(0., 1.);
        if self.horizontal {
            area.x + fraction * area.width
        } else {
            area.bottom() - fraction * area.height
        }
    }
}

impl<'a> Plot<'a, '_> {
    pub(super) fn draw_value_axes(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        drawn_axes: &mut std::collections::BTreeSet<&'a str>,
    ) -> Result<()> {
        let area = self.layout.area;
        let base = &self.layout.base;
        let scale = &self.axes.scale;
        let x_scale = &self.axes.x_scale;
        let horizontal = self.axes.horizontal;
        let percent = self.axes.percent;
        let value_axis = self.axes.value;
        let x_axis = self.axes.x;
        let coord = |v| self.axes.coordinate(v, area);
        if let Some(axis) = value_axis
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            let style = text_style(ctx, axis, base)?;
            let grid = grid_stroke(ctx, axis);
            for &v in &scale.ticks {
                let c = coord(v);
                if let Some(stroke) = &grid {
                    polyline(
                        out,
                        if horizontal {
                            vec![[c, area.y], [c, area.bottom()]]
                        } else {
                            vec![[area.x, c], [area.right(), c]]
                        },
                        None,
                        Some(stroke.clone()),
                        false,
                    );
                }
                if val(axis, "tickLblPos", "nextTo") != "none" {
                    let b = if horizontal {
                        Rect {
                            x: c - 20.,
                            y: area.bottom() + 4.,
                            width: 40.,
                            height: 18.,
                        }
                    } else if val(axis, "axPos", "l") == "r" {
                        Rect {
                            x: area.right() + 3.,
                            y: c - style.size / 2.,
                            width: 30.,
                            height: 18.,
                        }
                    } else {
                        Rect {
                            x: area.x - 33.,
                            y: c - style.size / 2.,
                            width: 29.,
                            height: 18.,
                        }
                    };
                    label(
                        out,
                        &ctx.source,
                        b,
                        &numeric(v, percent),
                        &style,
                        if horizontal {
                            "ctr"
                        } else if val(axis, "axPos", "l") == "r" {
                            "l"
                        } else {
                            "r"
                        },
                    );
                }
            }
        }
        if let (Some(axis), Some(xs)) = (x_axis, &x_scale)
            && drawn_axes.insert(val(axis, "axId", ""))
            && !flag(axis, "delete", false)
        {
            draw_x_axis(ctx, out, axis, xs, area, base)?;
        }

        Ok(())
    }
}
