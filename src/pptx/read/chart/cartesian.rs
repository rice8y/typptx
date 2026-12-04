//! Render a Cartesian plot against its shared axis and category layout.
use super::{
    BTreeMap, Context, Element, Node, Rect, Result, Series, axis, axis_data, child, children,
    data_range, date_axis, draw_radar, draw_x_axis, ensure, flag, grid_stroke, label, layout,
    logarithmic_values, model, numeric, polyline, shape_stroke, stock, text_style, val, xy_plot,
};

mod axes;
mod categories;
mod series;

pub(super) struct Plot<'a, 's> {
    data: &'s model::Chart<'a>,
    layout: &'s layout::Layout<'a>,
    kind: Node<'a, 'a>,
    series: &'s [Series<'a>],
    axes: axes::Axes<'a>,
}

impl<'a, 's> Plot<'a, 's> {
    pub(super) fn new(
        data: &'s model::Chart<'a>,
        layout: &'s layout::Layout<'a>,
        kind: Node<'a, 'a>,
        series: &'s [Series<'a>],
        axes: &BTreeMap<&str, Node<'a, 'a>>,
    ) -> Result<Self> {
        Ok(Self {
            data,
            layout,
            kind,
            series,
            axes: axes::Axes::read(data, kind, axes)?,
        })
    }

    pub(super) fn draw(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        drawn_axes: &mut std::collections::BTreeSet<&'a str>,
    ) -> Result<()> {
        if self.kind.tag_name().name() == "radarChart" {
            return draw_radar(
                ctx,
                out,
                self.kind,
                self.series,
                self.layout.area,
                &self.axes.scale,
                &self.layout.base,
            );
        }
        self.draw_value_axes(ctx, out, drawn_axes)?;
        let category_layout = categories::Categories::read(self.data, self.kind, &self.axes)?;
        self.draw_category_axis(ctx, out, &category_layout, drawn_axes)?;
        let annotations = self.draw_series(ctx, out, &category_layout)?;
        let kind = &self.kind;
        let series = self.series;
        let area = self.layout.area;
        let bounds = self.layout.bounds;
        let base = &self.layout.base;
        let scale = &self.axes.scale;
        let x_scale = &self.axes.x_scale;
        let n = self.axes.count;
        let horizontal = self.axes.horizontal;
        let dates = &category_layout.dates;
        let mid_category = category_layout.mid_category;
        let stock_chart = kind.tag_name().name() == "stockChart";
        let cat_coordinate = |v| category_layout.coordinate(v, area, horizontal);
        let cat_position = |s: &Series<'_>, i| category_layout.position(s, i, area, horizontal);
        if stock_chart {
            stock::draw(
                ctx,
                out,
                *kind,
                series,
                scale,
                area,
                n,
                dates.as_ref().map_or(
                    if mid_category {
                        (n - 1) as f64
                    } else {
                        n as f64
                    },
                    |dates| dates.bands,
                ),
                |i| cat_position(&series[0], i),
            );
        }
        for trend in series.iter().flat_map(|s| &s.trendlines) {
            trend.draw(
                ctx,
                out,
                area,
                bounds,
                |[x, y]| {
                    let cp = x_scale.as_ref().map_or_else(
                        || cat_coordinate(x),
                        |xs| area.x + xs.trend_fraction(x) * area.width,
                    );
                    let f = scale.trend_fraction(y);
                    if horizontal {
                        [area.x + f * area.width, cp]
                    } else {
                        [cp, area.bottom() - f * area.height]
                    }
                },
                base,
            )?;
        }

        out.extend(annotations);
        Ok(())
    }
}
