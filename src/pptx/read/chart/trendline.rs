//! Cached-series trendlines become editable paths, equations and legend keys.
use super::{
    Context, Element, Node, Rect, Result, Series, Stroke, TextStyle, child, children, clip_segment,
    content, ensure, flag, label, line_style, number, polyline, rectangle, text, text_style, val,
    xy_plot,
};
use fit::Fit;

mod fit;

pub(super) struct Trendline<'a> {
    node: Node<'a, 'a>,
    pub name: String,
    pub stroke: Option<Stroke>,
    pub points: Vec<Option<[f64; 2]>>,
    fit: Option<Fit>,
    domain: [f64; 2],
}

impl<'a> Trendline<'a> {
    pub fn read(ctx: &mut Context<'_>, series: &Series<'a>, kind: Node<'a, 'a>) -> Vec<Self> {
        children(series.node, "trendline")
            .filter_map(|node| match Self::parse(ctx, node, series, kind) {
                Ok(trend) => Some(trend),
                Err(error) => {
                    ctx.issue("unsupported_pptx_chart", format!("Trendline: {error:#}"));
                    None
                }
            })
            .collect()
    }

    fn parse(
        ctx: &mut Context<'_>,
        node: Node<'a, 'a>,
        series: &Series<'a>,
        kind: Node<'a, 'a>,
    ) -> Result<Self> {
        let plot_name = kind.tag_name().name();
        ensure!(
            matches!(
                plot_name,
                "barChart"
                    | "lineChart"
                    | "areaChart"
                    | "scatterChart"
                    | "bubbleChart"
                    | "stockChart"
            ),
            "unsupported chart type"
        );
        ensure!(
            !matches!(
                val(kind, "grouping", "standard"),
                "stacked" | "percentStacked"
            ),
            "stacked chart trendlines are unsupported"
        );
        let mode = val(node, "trendlineType", "linear");
        ensure!(
            matches!(
                mode,
                "linear" | "poly" | "exp" | "log" | "power" | "movingAvg"
            ),
            "unknown trendline type: {mode}"
        );
        let xy = xy_plot(kind);
        let xs: Vec<_> = (0..series.values.len())
            .map(|i| {
                if xy {
                    series.x_values.get(i).copied().flatten()
                } else if let Some(dates) = &series.dates {
                    dates.serials.get(i).copied()
                } else {
                    Some((i + 1) as f64)
                }
            })
            .collect();
        let positions: Vec<_> = if let Some(dates) = &series.dates {
            (0..series.values.len())
                .map(|i| dates.positions.get(i).copied())
                .collect()
        } else {
            xs.clone()
        };
        let data: Vec<_> = xs
            .iter()
            .zip(&series.values)
            .filter_map(|(x, y)| Some([(*x)?, (*y)?]))
            .collect();
        ensure!(
            data.len() >= 2,
            "trendline needs at least two cached points"
        );
        let min = positions
            .iter()
            .zip(&series.values)
            .filter_map(|(x, y)| y.and(*x))
            .fold(f64::INFINITY, f64::min);
        let max = positions
            .iter()
            .zip(&series.values)
            .filter_map(|(x, y)| y.and(*x))
            .fold(f64::NEG_INFINITY, f64::max);
        let (fit, points, domain) = if mode == "movingAvg" {
            let period = parameter(node, "period", 2.)?;
            ensure!(
                period >= 2. && period.fract() == 0. && period < series.values.len() as f64,
                "invalid moving-average period"
            );
            let period = period as usize;
            let y_scale = series
                .values
                .iter()
                .flatten()
                .map(|y| y.abs())
                .fold(1.0_f64, f64::max);
            let (mut sum, mut count) = (0., 0usize);
            let mut points = Vec::new();
            let mut order: Vec<_> = (0..series.values.len()).collect();
            if series.dates.is_some() {
                // Calendar axes calculate moving averages in chronological
                // order; ordinary categories and XY charts retain XML order.
                order.sort_by(|&a, &b| {
                    positions[a]
                        .unwrap_or(f64::INFINITY)
                        .total_cmp(&positions[b].unwrap_or(f64::INFINITY))
                });
            }
            for (i, &index) in order.iter().enumerate() {
                if let Some(y) = series.values[index] {
                    sum += y / y_scale;
                    count += 1;
                }
                if i >= period
                    && let Some(y) = series.values[order[i - period]]
                {
                    sum -= y / y_scale;
                    count -= 1;
                }
                if i + 1 >= period {
                    points.push(
                        positions[index]
                            .and_then(|x| (count > 0).then(|| [x, sum / count as f64 * y_scale])),
                    );
                }
            }
            (None, points, [min, max])
        } else {
            let order = if mode == "poly" {
                parameter(node, "order", 2.)?
            } else {
                1.
            };
            ensure!(
                order.fract() == 0.
                    && (1. ..=6.).contains(&order)
                    && (mode != "poly" || order >= 2.),
                "invalid polynomial order"
            );
            let intercept = child(node, "intercept")
                .map(|_| parameter(node, "intercept", 0.))
                .transpose()?;
            let fit = Fit::new(mode, &data, order as usize, intercept)?;
            let forward = parameter(node, "forward", 0.)?;
            let backward = parameter(node, "backward", 0.)?;
            ensure!(forward >= 0. && backward >= 0., "negative forecast range");
            let low = min - backward;
            let high = max + forward;
            ensure!(
                low.is_finite() && high.is_finite() && (high - low).is_finite() && high > low,
                "invalid forecast range"
            );
            // Log/power fits have no values at nonpositive x. Include a point
            // near the asymptote so a forecast can still intersect the plot.
            let start = if series.dates.is_none() && matches!(mode, "log" | "power") {
                low.max(min * 1e-8)
            } else {
                low
            };
            let points: Vec<_> = (0..=512)
                .map(|i| {
                    let x = start + (high - start) * i as f64 / 512.;
                    let serial = series
                        .dates
                        .as_ref()
                        .map_or(Some(x), |dates| dates.serial(x));
                    serial
                        .and_then(|serial| fit.evaluate(serial))
                        .map(|y| [x, y])
                })
                .collect();
            ensure!(
                points.iter().all(Option::is_some),
                "forecast exceeds numeric range"
            );
            (Some(fit), points, [start, high])
        };
        let stroke = child(node, "spPr")
            .and_then(|n| child(n, "ln"))
            .map(|n| ctx.theme.stroke(n, None))
            .unwrap_or_else(|| {
                let mut stroke = line_style(series.fill.clone(), 1.5);
                stroke.dash = vec![1., 3.];
                Some(stroke)
            });
        if let Some(p) = child(node, "spPr") {
            ctx.check_property_effects(&[p]);
        }
        let title = match mode {
            "linear" => "Linear",
            "poly" => "Polynomial",
            "exp" => "Exponential",
            "log" => "Logarithmic",
            "power" => "Power",
            _ => "Moving Average",
        };
        let name = child(node, "name")
            .and_then(|n| n.text())
            .map(content::xstring)
            .unwrap_or_else(|| format!("{title} ({})", series.name));
        Ok(Self {
            node,
            name,
            stroke,
            points,
            fit,
            domain,
        })
    }

    pub fn domain(&self) -> [f64; 2] {
        self.domain
    }

    pub fn draw(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        area: Rect,
        bounds: Rect,
        map: impl Fn([f64; 2]) -> [f64; 2],
        base: &TextStyle,
    ) -> Result<()> {
        let mut run = Vec::new();
        let mut anchor = None;
        for pair in self.points.windows(2) {
            let clipped = pair[0].zip(pair[1]).and_then(|(a, b)| {
                let (a, b) = (map(a), map(b));
                (a.iter().chain(&b).all(|v| v.is_finite()))
                    .then(|| clip_segment(a, b, area))
                    .flatten()
            });
            if let Some([a, b]) = clipped {
                anchor = Some(b);
                if run.last().is_some_and(|last: &[f64; 2]| {
                    (last[0] - a[0]).abs() > 1e-8 || (last[1] - a[1]).abs() > 1e-8
                }) {
                    self.flush(out, &mut run);
                }
                if run.is_empty() {
                    run.push(a);
                }
                run.push(b);
            } else {
                self.flush(out, &mut run);
            }
        }
        self.flush(out, &mut run);
        if let Some(anchor) = anchor {
            self.draw_label(ctx, out, anchor, bounds, base)?;
        }
        Ok(())
    }

    fn flush(&self, out: &mut Vec<Element>, run: &mut Vec<[f64; 2]>) {
        let points = std::mem::take(run);
        if self.stroke.is_some() {
            polyline(out, points, None, self.stroke.clone(), false);
        }
    }

    fn draw_label(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        anchor: [f64; 2],
        bounds: Rect,
        base: &TextStyle,
    ) -> Result<()> {
        let Some(fit) = &self.fit else {
            return Ok(());
        };
        let show_equation = flag(self.node, "dispEq", false);
        let show_score = flag(self.node, "dispRSqr", false);
        if !show_equation && !show_score {
            return Ok(());
        }
        let node = child(self.node, "trendlineLbl");
        let custom_paragraphs = if let Some(rich) = node
            .and_then(|n| child(n, "tx"))
            .and_then(|n| child(n, "rich"))
        {
            let mut defaults: Vec<_> = node
                .unwrap()
                .ancestors()
                .skip(1)
                .filter_map(|n| child(n, "txPr"))
                .filter_map(|tx| child(tx, "p"))
                .filter_map(|p| child(p, "pPr"))
                .collect();
            defaults.reverse();
            Some(text::paragraphs(
                ctx,
                rich,
                &defaults,
                Some(text::base_style(ctx)),
            )?)
        } else {
            None
        };
        let mut style = node
            .map(|n| text_style(ctx, n, base))
            .transpose()?
            .unwrap_or_else(|| base.clone());
        if let Some(paragraphs) = &custom_paragraphs
            && let Some(largest) = paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .max_by(|a, b| a.style.size.total_cmp(&b.style.size))
        {
            style = largest.style.clone();
        }
        let custom = node.map(content::text).transpose()?.flatten();
        let mut lines = Vec::new();
        if let Some(custom) = custom {
            lines.extend(custom.split('\n').map(|s| vec![(s.to_string(), false)]));
        } else {
            let format = node
                .and_then(|n| child(n, "numFmt"))
                .and_then(|n| n.attribute("formatCode"))
                .unwrap_or("General");
            let number = NumberFormat::read(format).unwrap_or_else(|| {
                ctx.issue(
                    "unsupported_pptx_chart",
                    format!(
                        "Trendline label number format {format:?} is unsupported; General is used."
                    ),
                );
                NumberFormat::General
            });
            if show_equation {
                if let Some(equation) = fit.equation(|v| number.format(v)) {
                    lines.push(equation);
                } else {
                    ctx.issue(
                        "unsupported_pptx_chart",
                        "Trendline equation coefficients exceed numeric range.",
                    );
                }
            }
            if show_score {
                if let Some(score) = fit.r_squared {
                    lines.push(vec![(format!("R² = {}", number.format(score)), false)]);
                } else {
                    ctx.issue(
                        "unsupported_pptx_chart",
                        "Trendline R² is undefined for constant data.",
                    );
                }
            }
        }
        if lines.is_empty() {
            return Ok(());
        }
        let width = lines
            .iter()
            .map(|line| line.iter().map(|(s, _)| s.chars().count()).sum::<usize>())
            .max()
            .unwrap_or(0) as f64
            * style.size
            * 0.6
            + 8.;
        let width = width.min(bounds.width);
        let height = (lines.len() as f64 * style.size * 1.25 + 4.).min(bounds.height);
        let mut frame = Rect {
            x: anchor[0] - width,
            y: anchor[1] - height / 2.,
            width,
            height,
        };
        if let Some(manual) = node
            .and_then(|n| child(n, "layout"))
            .and_then(|n| child(n, "manualLayout"))
            .filter(|n| {
                [("x", "xMode"), ("y", "yMode")].iter().all(|(name, mode)| {
                    child(*n, name).is_none_or(|v| {
                        let v = number(v, "val", f64::NAN);
                        let low = if val(*n, mode, "factor") == "edge" {
                            0.
                        } else {
                            -1.
                        };
                        (low..=1.).contains(&v)
                    })
                })
            })
        {
            for (name, mode, origin, span, coordinate) in [
                ("x", "xMode", bounds.x, bounds.width, &mut frame.x),
                ("y", "yMode", bounds.y, bounds.height, &mut frame.y),
            ] {
                if child(manual, name).is_some() {
                    let offset = parameter(manual, name, 0.)? * span;
                    *coordinate = if val(manual, mode, "factor") == "edge" {
                        origin + offset
                    } else {
                        *coordinate + offset
                    };
                }
            }
        }
        frame.x = frame.x.clamp(bounds.x, bounds.right() - width);
        frame.y = frame.y.clamp(bounds.y, bounds.bottom() - height);
        if let Some(p) = node.and_then(|n| child(n, "spPr")) {
            ctx.check_property_effects(&[p]);
            rectangle(
                out,
                frame,
                ctx.theme.brush(p, None),
                child(p, "ln").and_then(|n| ctx.theme.stroke(n, None)),
            );
        }
        label(out, &ctx.source, frame, " ", &style, "ctr");
        let Some(Element::Text(block)) = out.last_mut() else {
            unreachable!()
        };
        let template = block.paragraphs[0].clone();
        block.paragraphs = lines
            .into_iter()
            .map(|line| {
                let mut paragraph = template.clone();
                paragraph.runs = line
                    .into_iter()
                    .map(|(text, raised)| {
                        let mut run = template.runs[0].clone();
                        run.text = text;
                        if raised {
                            run.style.size *= 0.65;
                            run.style.baseline += style.size * 0.35;
                        }
                        run
                    })
                    .collect();
                paragraph
            })
            .collect();
        if let Some(paragraphs) = custom_paragraphs {
            block.paragraphs = paragraphs;
        }
        Ok(())
    }
}

fn parameter(node: Node<'_, '_>, name: &str, default: f64) -> Result<f64> {
    let v = child(node, name)
        .map(|n| number(n, "val", f64::NAN))
        .unwrap_or(default);
    ensure!(v.is_finite(), "invalid {name}");
    Ok(v)
}

enum NumberFormat {
    General,
    Fixed(usize, bool),
    Scientific(usize),
}
impl NumberFormat {
    fn read(format: &str) -> Option<Self> {
        if format.eq_ignore_ascii_case("General") {
            return Some(Self::General);
        }
        let (body, percent) = format
            .strip_suffix('%')
            .map_or((format, false), |s| (s, true));
        let (body, scientific) = body
            .strip_suffix("E+00")
            .map_or((body, false), |s| (s, true));
        let (whole, decimals) = body.split_once('.').unwrap_or((body, ""));
        if whole != "0" || decimals.len() > 12 || !decimals.bytes().all(|b| b == b'0') {
            return None;
        }
        Some(if scientific && !percent {
            Self::Scientific(decimals.len())
        } else if !scientific {
            Self::Fixed(decimals.len(), percent)
        } else {
            return None;
        })
    }
    fn format(&self, value: f64) -> String {
        match *self {
            Self::Fixed(digits, percent) => format!(
                "{:.*}{}",
                digits,
                value * if percent { 100. } else { 1. },
                if percent { "%" } else { "" }
            ),
            Self::Scientific(digits) => {
                let scientific = format!("{value:.digits$E}");
                let (mantissa, exponent) = scientific.split_once('E').unwrap();
                format!("{mantissa}E{:+03}", exponent.parse::<i32>().unwrap())
            }
            Self::General if value != 0. && (value.abs() < 0.0001 || value.abs() >= 1e10) => {
                format!("{value:.4E}")
            }
            Self::General => {
                let result = format!("{value:.4}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string();
                if result == "-0" { "0".into() } else { result }
            }
        }
    }
}
