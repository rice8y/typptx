//! Validated legacy plot groups and cached series data.
use super::{
    Brush, Context, Node, Stroke, bubble, cache, category, child, children, content, date_axis,
    descendant, error_bars, fill, flag, format_category, line_style, palette, picture_marker,
    shape_stroke, trendline, val, value, xy_plot,
};
use anyhow::{Context as _, Result, ensure};

pub(super) struct Series<'a> {
    pub(super) node: Node<'a, 'a>,
    pub(super) name: String,
    pub(super) categories: Vec<String>,
    pub(super) hierarchy: Option<category::Hierarchy>,
    pub(super) pictures: picture_marker::Markers,
    pub(super) dates: Option<date_axis::Data>,
    pub(super) values: Vec<Option<f64>>,
    pub(super) x_values: Vec<Option<f64>>,
    pub(super) bubble_sizes: Option<Vec<Option<f64>>>,
    pub(super) range_labels: Option<Vec<Option<String>>>,
    pub(super) errors: Vec<error_bars::ErrorBars>,
    pub(super) trendlines: Vec<trendline::Trendline<'a>>,
    pub(super) fill: Brush,
    pub(super) stroke: Option<Stroke>,
    pub(super) smooth: bool,
}

impl Series<'_> {
    pub(super) fn point_values(&self, point_index: usize, scatter: bool) -> Option<(f64, f64)> {
        let value = self.values.get(point_index).copied().flatten()?;
        let x = if scatter {
            self.x_values.get(point_index).copied().flatten()?
        } else {
            0.
        };
        Some((x, value))
    }
}

pub(super) struct PlotGroup<'a> {
    pub(super) node: Node<'a, 'a>,
    pub(super) series: Vec<Series<'a>>,
}

pub(super) struct Chart<'a> {
    pub(super) node: Node<'a, 'a>,
    pub(super) plot: Node<'a, 'a>,
    pub(super) groups: Vec<PlotGroup<'a>>,
    pub(super) series_count: usize,
}

impl<'a> Chart<'a> {
    pub(super) fn read(ctx: &mut Context<'_>, root: Node<'a, 'a>) -> Result<Self> {
        let chart = child(root, "chart").context("chart part has no chart")?;
        let plot = child(chart, "plotArea").context("chart has no plot area")?;
        let plots: Vec<_> = plot
            .children()
            .filter(|n| n.is_element() && n.tag_name().name().ends_with("Chart"))
            .collect();
        ensure!(!plots.is_empty(), "chart has no plots");
        for plot_node in &plots {
            ensure!(
                matches!(
                    plot_node.tag_name().name(),
                    "barChart"
                        | "lineChart"
                        | "pieChart"
                        | "doughnutChart"
                        | "radarChart"
                        | "areaChart"
                        | "scatterChart"
                        | "bubbleChart"
                        | "stockChart"
                        | "ofPieChart"
                        | "bar3DChart"
                        | "line3DChart"
                        | "area3DChart"
                        | "pie3DChart"
                        | "surfaceChart"
                        | "surface3DChart"
                ),
                "unsupported chart type: {}",
                plot_node.tag_name().name()
            );
        }
        let mut groups = Vec::new();
        let mut series_index = 0;
        for plot_node in &plots {
            let mut series = Vec::new();
            let bubbles = plot_node.tag_name().name() == "bubbleChart";
            if bubbles {
                bubble::Options::read(*plot_node)?;
            }
            let date_axis_node =
                children(plot, "dateAx").find(|axis| shares_axis(*plot_node, *axis));
            let blank_mode = content::blanks(chart, *plot_node);
            for series_node in children(*plot_node, "ser") {
                series.push(Series::read(
                    ctx,
                    series_node,
                    *plot_node,
                    date_axis_node,
                    flag(root, "date1904", false),
                    series_index,
                    blank_mode,
                )?);
                series_index += 1;
            }
            groups.push(PlotGroup {
                node: *plot_node,
                series,
            });
        }

        Ok(Self {
            node: chart,
            plot,
            groups,
            series_count: series_index,
        })
    }

    pub(super) fn primary_kind(&self) -> Node<'a, 'a> {
        self.groups[0].node
    }

    pub(super) fn first_series(&self) -> &Series<'a> {
        self.groups
            .iter()
            .flat_map(|group| &group.series)
            .next()
            .unwrap()
    }

    pub(super) fn is_pie(&self) -> bool {
        matches!(
            self.primary_kind().tag_name().name(),
            "pieChart" | "doughnutChart" | "ofPieChart" | "pie3DChart"
        )
    }
}

pub(super) fn shares_axis(plot: Node<'_, '_>, axis: Node<'_, '_>) -> bool {
    children(plot, "axId")
        .any(|id| id.attribute("val") == child(axis, "axId").and_then(|n| n.attribute("val")))
}
impl<'a> Series<'a> {
    fn read(
        ctx: &mut Context<'_>,
        series_node: Node<'a, 'a>,
        plot_node: Node<'a, 'a>,
        date_axis_node: Option<Node<'a, 'a>>,
        date1904: bool,
        series_index: usize,
        blank_mode: &str,
    ) -> Result<Self> {
        let bubbles = plot_node.tag_name().name() == "bubbleChart";
        let scatter = xy_plot(plot_node);
        let data = child(series_node, if scatter { "yVal" } else { "val" })
            .context("chart series has no values")?;
        let mut values = numeric_cache(data)?;
        ensure!(
            !values.is_empty(),
            "chart series has no cached numeric values"
        );
        ensure!(
            values.iter().flatten().all(|value| value.is_finite()),
            "non-finite chart values"
        );
        if bubbles || plot_node.tag_name().name() == "stockChart" || blank_mode == "zero" {
            values.iter_mut().for_each(|v| {
                v.get_or_insert(0.);
            });
        }
        let category_source = child(series_node, if scatter { "xVal" } else { "cat" });
        let hierarchy = category::Hierarchy::read(category_source, values.len())?;
        let x_values = read_x_values(series_node, values.len(), scatter, bubbles)?;
        let mut categories = category_source
            .map(cache)
            .transpose()?
            .unwrap_or_else(|| (1..=values.len()).map(|i| Some(i.to_string())).collect())
            .into_iter()
            .map(|label| label.unwrap_or_default())
            .collect::<Vec<_>>();
        if let Some(format) = child(series_node, "cat")
            .and_then(|category| descendant(category, "formatCode"))
            .and_then(|format| format.text())
        {
            for category in &mut categories {
                if let Ok(serial) = category.parse::<f64>() {
                    *category = format_category(serial, format, date1904);
                }
            }
        }
        categories.resize_with(values.len(), String::new);
        if let Some(hierarchy) = &hierarchy {
            categories = (0..values.len())
                .map(|i| hierarchy.flattened(i).to_owned())
                .collect();
        }
        let name = match child(series_node, "tx") {
            Some(title) => cache(title)?.into_iter().flatten().next(),
            None => None,
        }
        .unwrap_or_else(|| {
            format!(
                "Series {:.0}",
                value(series_node, "idx", series_index as f64) + 1.
            )
        });
        let fill = fill(ctx, series_node)
            .or_else(|| shape_stroke(ctx, series_node).map(|stroke| stroke.paint))
            .unwrap_or_else(|| palette(ctx, series_index));
        let stroke = child(series_node, "spPr")
            .and_then(|properties| child(properties, "ln"))
            .map(|line| ctx.theme.stroke(line, None))
            .unwrap_or_else(|| Some(line_style(fill.clone(), 2.25)));
        let errors = error_bars::ErrorBars::read(ctx, series_node, plot_node, &values, &x_values);
        let bubble_sizes = bubbles.then(|| bubble::sizes(series_node)).transpose()?;
        let range_labels = content::extension(series_node, "datalabelsRange")
            .and_then(|series_node| {
                series_node
                    .children()
                    .find(|series_node| series_node.has_tag_name((content::C15, "dlblRangeCache")))
            })
            .map(cache)
            .transpose()?;
        let mut series = Self {
            node: series_node,
            name,
            categories,
            dates: if hierarchy.is_none() {
                date_axis::Data::read(date_axis_node, series_node, date1904)?
            } else {
                None
            },
            hierarchy,
            pictures: picture_marker::Markers::read(ctx, series_node),
            values,
            x_values,
            bubble_sizes,
            range_labels,
            errors,
            trendlines: Vec::new(),
            fill,
            stroke,
            smooth: (scatter
                && !bubbles
                && val(plot_node, "scatterStyle", "marker").starts_with("smooth"))
                || flag(
                    series_node,
                    "smooth",
                    flag(
                        plot_node,
                        "smooth",
                        plot_node.tag_name().name() == "stockChart",
                    ),
                ),
        };
        series.trendlines = trendline::Trendline::read(ctx, &series, plot_node);
        Ok(series)
    }
}

fn numeric_cache(source: Node<'_, '_>) -> Result<Vec<Option<f64>>> {
    cache(source)?
        .into_iter()
        .map(|value| {
            value
                .map(|text| text.parse::<f64>())
                .transpose()
                .map_err(Into::into)
        })
        .collect()
}

fn read_x_values(
    series: Node<'_, '_>,
    point_count: usize,
    scatter: bool,
    bubbles: bool,
) -> Result<Vec<Option<f64>>> {
    if !scatter {
        return Ok(Vec::new());
    }
    let mut values = match child(series, "xVal") {
        Some(source) => numeric_cache(source)?,
        None if bubbles => (1..=point_count).map(|index| Some(index as f64)).collect(),
        None => anyhow::bail!("scatter series has no x values"),
    };
    ensure!(
        !values.is_empty() && values.iter().flatten().all(|value| value.is_finite()),
        "XY series requires finite cached x values"
    );
    if bubbles {
        values.resize(point_count, None);
        for value in &mut values {
            value.get_or_insert(0.);
        }
    }
    Ok(values)
}
