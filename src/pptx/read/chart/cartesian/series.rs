//! Cartesian marks and their deferred labels, markers, and error bars.
use super::super::{
    Series, bubble, chart_percent, content, data_label, draw_series_path, flag, marker, point_fill,
    rectangle, shape_stroke, stock, val,
};
use super::{Plot, categories};
use crate::ir::{Element, Rect};
use crate::pptx::read::Context;
use anyhow::Result;

/// A chart family determines both the shape and how missing points split paths.
enum Marks {
    Bars {
        width: f64,
    },
    Bubbles {
        options: bubble::Options,
        scale: (f64, f64),
    },
    Area,
    Stock,
    Lines {
        connected: bool,
        default_markers: bool,
    },
}

impl Marks {
    fn read(plot: &Plot<'_, '_>, categories: &categories::Categories<'_, '_>) -> Result<Self> {
        Ok(match plot.kind.tag_name().name() {
            "barChart" => {
                let category_extent = if plot.axes.horizontal {
                    plot.layout.area.height
                } else {
                    plot.layout.area.width
                };
                let band_count = categories
                    .dates
                    .as_ref()
                    .map_or(categories.high - categories.low, |dates| dates.bands);
                let band_width = category_extent / band_count;
                let columns = if plot.axes.stacked {
                    1
                } else {
                    plot.series.len()
                };
                let gap = chart_percent(plot.kind, "gapWidth", 150.) / 100.;
                Self::Bars {
                    width: band_width / (columns as f64 + gap.max(0.)),
                }
            }
            "bubbleChart" => {
                let options = bubble::Options::read(plot.kind)?;
                let scale = options.scale(plot.series, plot.layout.bounds);
                Self::Bubbles { options, scale }
            }
            "areaChart" => Self::Area,
            "stockChart" => Self::Stock,
            _ => {
                let scatter_style = val(plot.kind, "scatterStyle", "marker");
                Self::Lines {
                    connected: !plot.axes.scatter
                        || matches!(
                            scatter_style,
                            "line" | "lineMarker" | "smooth" | "smoothMarker"
                        ),
                    default_markers: plot.axes.scatter
                        && matches!(scatter_style, "marker" | "lineMarker" | "smoothMarker"),
                }
            }
        })
    }

    fn connects(&self, series: &Series<'_>) -> bool {
        match self {
            Self::Bubbles { .. } => false,
            Self::Stock => series.stroke.is_some(),
            Self::Lines { connected, .. } => *connected,
            Self::Bars { .. } | Self::Area => true,
        }
    }
}

/// Positive and negative stacks grow independently at each category.
struct Stacks {
    positive: Vec<f64>,
    negative: Vec<f64>,
    percentage_totals: Option<Vec<f64>>,
    enabled: bool,
}

#[derive(Clone, Copy)]
struct StackedValue {
    value: f64,
    bottom: f64,
    top: f64,
    error_factor: f64,
}

impl Stacks {
    fn new(plot: &Plot<'_, '_>) -> Self {
        let count = plot.axes.count;
        let percentage_totals = plot.axes.percent.then(|| {
            (0..count)
                .map(|point_index| {
                    plot.series
                        .iter()
                        .filter_map(|series| series.values.get(point_index).copied().flatten())
                        .map(f64::abs)
                        .sum()
                })
                .collect()
        });
        Self {
            positive: vec![0.; count],
            negative: vec![0.; count],
            percentage_totals,
            enabled: plot.axes.stacked,
        }
    }

    fn add(&mut self, point_index: usize, source_value: f64) -> StackedValue {
        let (value, error_factor) = match &self.percentage_totals {
            Some(totals) => {
                let total = totals[point_index];
                if total == 0. {
                    (0., 0.)
                } else {
                    (source_value / total, 1. / total)
                }
            }
            None => (source_value, 1.),
        };
        let bottom = if self.enabled {
            let accumulated = if value >= 0. {
                &mut self.positive[point_index]
            } else {
                &mut self.negative[point_index]
            };
            let bottom = *accumulated;
            *accumulated += value;
            bottom
        } else {
            0.
        };
        StackedValue {
            value,
            bottom,
            top: bottom + value,
            error_factor,
        }
    }
}

struct Point {
    index: usize,
    x_value: f64,
    values: StackedValue,
    category_coordinate: f64,
    category_visible: bool,
    in_axis_range: bool,
    /// Labels and error bars use a clamped anchor; paths are clipped separately.
    anchor: [f64; 2],
}

impl Plot<'_, '_> {
    pub(super) fn draw_series(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        categories: &categories::Categories<'_, '_>,
    ) -> Result<Vec<Element>> {
        let marks = Marks::read(self, categories)?;
        let mut stacks = Stacks::new(self);
        let span_blanks = content::blanks(self.data.node, self.kind) == "span";
        let mut annotations = Vec::new();

        for (series_index, series) in self.series.iter().enumerate() {
            let mut path = Vec::new();
            let mut area_bottom = Vec::new();
            let flush_path = |out: &mut Vec<Element>, path: &mut Vec<_>, bottom: &mut Vec<_>| {
                draw_series_path(
                    out,
                    path,
                    bottom,
                    series,
                    matches!(marks, Marks::Area),
                    marks.connects(series),
                    self.layout.area,
                );
            };
            for point_index in 0..series.values.len() {
                if let Marks::Bubbles { options, .. } = &marks
                    && !options.visible(series, point_index)
                {
                    continue;
                }
                let Some((x_value, source_value)) =
                    series.point_values(point_index, self.axes.scatter)
                else {
                    if !span_blanks {
                        flush_path(out, &mut path, &mut area_bottom);
                    }
                    continue;
                };
                let values = stacks.add(point_index, source_value);
                let Some(mut point) =
                    self.position_point(categories, series, point_index, x_value, values)
                else {
                    continue;
                };
                if matches!(marks, Marks::Bars { .. }) && !point.category_visible {
                    continue;
                }

                let mut bubble_radius = None;
                match &marks {
                    Marks::Bars { width } => {
                        self.draw_bar(ctx, out, series, series_index, &mut point, *width)
                    }
                    Marks::Bubbles { options, scale } => {
                        point.anchor = self.path_position(&point);
                        bubble_radius = Some(
                            options.draw(
                                ctx,
                                out,
                                self.kind,
                                series,
                                point_index,
                                point.anchor,
                                *scale,
                                self.layout.area,
                            )? / 2.,
                        );
                    }
                    _ => {
                        let path_position = self.path_position(&point);
                        path.push(path_position);
                        if matches!(marks, Marks::Area) {
                            area_bottom.push([
                                point.category_coordinate,
                                self.axes.coordinate(values.bottom, self.layout.area),
                            ]);
                        } else if point.in_axis_range {
                            match marks {
                                Marks::Stock => stock::marker(
                                    ctx,
                                    &mut annotations,
                                    series,
                                    series_index,
                                    point_index,
                                    path_position,
                                )?,
                                Marks::Lines {
                                    default_markers, ..
                                } => marker(
                                    ctx,
                                    &mut annotations,
                                    series,
                                    point_index,
                                    path_position,
                                    default_markers,
                                )?,
                                _ => unreachable!(),
                            }
                        }
                    }
                }
                self.draw_error_bars(&mut annotations, series, &point);
                let bubble_intersects = bubble_radius.is_some_and(|radius| {
                    bubble::intersects(point.anchor, radius, self.layout.area)
                });
                if point.in_axis_range || bubble_intersects {
                    data_label(
                        ctx,
                        &mut annotations,
                        self.kind,
                        series,
                        point_index,
                        point.anchor,
                        values.value,
                        1.,
                        &self.layout.base,
                        bubble_radius,
                    )?;
                }
            }
            if !matches!(marks, Marks::Bars { .. }) {
                flush_path(out, &mut path, &mut area_bottom);
            }
        }
        Ok(annotations)
    }

    fn position_point(
        &self,
        categories: &categories::Categories<'_, '_>,
        series: &Series<'_>,
        point_index: usize,
        x_value: f64,
        values: StackedValue,
    ) -> Option<Point> {
        let area = self.layout.area;
        let category_coordinate = match &self.axes.x_scale {
            Some(scale) => area.x + scale.fraction(x_value) * area.width,
            None => categories.position(series, point_index, area, self.axes.horizontal),
        };
        if !category_coordinate.is_finite() {
            return None;
        }
        let category_visible = categories.dates.is_none()
            || if self.axes.horizontal {
                (area.y..=area.bottom()).contains(&category_coordinate)
            } else {
                (area.x..=area.right()).contains(&category_coordinate)
            };
        let value_coordinate = self.axes.coordinate(values.top, area);
        let anchor = if self.axes.horizontal {
            [value_coordinate, category_coordinate]
        } else {
            [category_coordinate, value_coordinate]
        };
        let in_axis_range = category_visible
            && self.axes.scale.contains(values.top)
            && self
                .axes
                .x_scale
                .as_ref()
                .is_none_or(|scale| scale.contains(x_value));
        Some(Point {
            index: point_index,
            x_value,
            values,
            category_coordinate,
            category_visible,
            in_axis_range,
            anchor,
        })
    }

    fn path_position(&self, point: &Point) -> [f64; 2] {
        if self.axes.horizontal {
            return point.anchor;
        }
        [
            point.category_coordinate,
            self.layout.area.bottom()
                - self.axes.scale.fraction(point.values.top) * self.layout.area.height,
        ]
    }

    fn draw_bar(
        &self,
        ctx: &Context<'_>,
        out: &mut Vec<Element>,
        series: &Series<'_>,
        series_index: usize,
        point: &mut Point,
        width: f64,
    ) {
        let cluster_offset = if self.axes.stacked {
            0.
        } else {
            (series_index as f64 - (self.series.len() - 1) as f64 / 2.) * width
        };
        let center = point.category_coordinate + cluster_offset;
        let bottom = self.axes.coordinate(point.values.bottom, self.layout.area);
        let top = self.axes.coordinate(point.values.top, self.layout.area);
        let bounds = if self.axes.horizontal {
            point.anchor[1] = center;
            Rect {
                x: bottom.min(top),
                y: center - width / 2.,
                width: (top - bottom).abs(),
                height: width,
            }
        } else {
            point.anchor[0] = center;
            Rect {
                x: center - width / 2.,
                y: bottom.min(top),
                width,
                height: (top - bottom).abs(),
            }
        };
        rectangle(
            out,
            bounds,
            Some(point_fill(
                ctx,
                series,
                point.index,
                flag(self.kind, "varyColors", false),
            )),
            shape_stroke(ctx, series.node),
        );
    }

    fn draw_error_bars(&self, out: &mut Vec<Element>, series: &Series<'_>, point: &Point) {
        for errors in &series.errors {
            let (scale, center) = if self.axes.scatter && errors.x {
                (
                    self.axes.x_scale.as_ref().expect("validated XY chart axis"),
                    point.x_value,
                )
            } else {
                (&self.axes.scale, point.values.top)
            };
            errors.draw(
                out,
                point.index,
                center,
                point.anchor,
                scale,
                self.layout.area,
                point.values.error_factor,
            );
        }
    }
}
