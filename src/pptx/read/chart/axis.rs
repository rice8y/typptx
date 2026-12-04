use super::{
    Context, Element, Rect, TextStyle, child, grid_stroke, label, nice_step, number, numeric,
    polyline, shape_stroke, text_style, val, value,
};
use anyhow::{Result, ensure};
use roxmltree::Node;

pub(super) struct Scale {
    pub low: f64,
    pub high: f64,
    pub ticks: Vec<f64>,
    logarithm: Option<f64>,
    reversed: bool,
}

impl Scale {
    pub fn new(axis: Option<Node<'_, '_>>, mut low: f64, mut high: f64) -> Result<Self> {
        let scaling = axis.and_then(|n| child(n, "scaling"));
        let logarithm = scaling
            .and_then(|n| child(n, "logBase"))
            .map(|n| number(n, "val", 10.));
        let minimum = scaling
            .and_then(|n| child(n, "min"))
            .map(|n| number(n, "val", low));
        let maximum = scaling
            .and_then(|n| child(n, "max"))
            .map(|n| number(n, "val", high));
        let mut ticks = Vec::new();
        if let Some(base) = logarithm {
            ensure!(
                base.is_finite() && (2.0..=1000.0).contains(&base),
                "invalid logarithmic chart base"
            );
            low = minimum.unwrap_or(low);
            high = maximum.unwrap_or(high);
            ensure!(
                low.is_finite() && high.is_finite() && low > 0. && high >= low,
                "logarithmic chart axes require positive data and limits"
            );
            low = minimum.unwrap_or_else(|| base.powf(low.log(base).floor()));
            high = maximum.unwrap_or_else(|| base.powf(high.log(base).ceil()));
            if high == low && maximum.is_none() {
                high *= base;
            }
            ensure!(
                high > low && low > 0. && high.is_finite(),
                "invalid logarithmic chart range"
            );
            let start = (low.log(base) - 1e-10).ceil();
            let end = (high.log(base) + 1e-10).floor();
            ensure!(end - start < 1000., "excessive logarithmic chart ticks");
            for i in 0..=((end - start).max(-1.) as i32) {
                ticks.push(base.powf(start + f64::from(i)));
            }
        } else {
            if high == low {
                high = low + 1.;
            }
            low = minimum.unwrap_or(low);
            high = maximum.unwrap_or(high);
            let default = nice_step((high - low).max(f64::EPSILON) / 5.);
            let step = axis.map_or(default, |n| value(n, "majorUnit", default));
            ensure!(step > 0. && step.is_finite(), "invalid chart axis step");
            low = minimum.unwrap_or((low / step).floor() * step);
            high = maximum.unwrap_or((high / step).ceil() * step);
            if high == low {
                high = low + step;
            }
            ensure!(
                low.is_finite() && high.is_finite() && high > low && (high - low) / step <= 1000.,
                "invalid or excessive chart axis range"
            );
            let count = ((high - low) / step + 1e-6).floor() as usize;
            ticks.extend((0..=count).map(|i| low + i as f64 * step));
        }
        Ok(Self {
            low,
            high,
            ticks,
            logarithm,
            reversed: scaling.is_some_and(|n| val(n, "orientation", "minMax") == "maxMin"),
        })
    }

    pub fn extended(axis: Option<Node<'_, '_>>, mut low: f64, mut high: f64) -> Result<Self> {
        let scaling = axis.and_then(|n| child(n, "valScaling"));
        let attr = |key: &str| {
            scaling
                .and_then(|n| n.attribute(key))
                .filter(|v| *v != "auto")
                .map(str::parse::<f64>)
                .transpose()
        };
        let min = attr("min")?;
        let max = attr("max")?;
        low = min.unwrap_or(low);
        high = max.unwrap_or(high);
        if high == low && max.is_none() {
            high = low + 1.;
        }
        let step = attr("majorUnit")?.unwrap_or_else(|| nice_step((high - low) / 5.));
        ensure!(
            step > 0. && step.is_finite(),
            "invalid ChartEx axis interval"
        );
        low = min.unwrap_or((low / step).floor() * step);
        high = max.unwrap_or((high / step).ceil() * step);
        ensure!(
            low.is_finite() && high.is_finite() && high > low && (high - low) / step <= 1000.,
            "invalid ChartEx axis range"
        );
        let ticks = (0..=((high - low) / step + 1e-8).floor() as usize)
            .map(|i| low + i as f64 * step)
            .collect();
        Ok(Self {
            low,
            high,
            ticks,
            logarithm: None,
            reversed: false,
        })
    }

    pub fn fraction(&self, value: f64) -> f64 {
        let f = if self.logarithm.is_some() {
            if value <= 0. {
                0.
            } else {
                (value.ln() - self.low.ln()) / (self.high.ln() - self.low.ln())
            }
        } else {
            (value - self.low) / (self.high - self.low)
        };
        if self.reversed { 1. - f } else { f }
    }

    pub fn contains(&self, value: f64) -> bool {
        (self.low..=self.high).contains(&value)
    }

    pub fn trend_fraction(&self, value: f64) -> f64 {
        // A prediction can cross zero even when all observed log-axis values
        // are positive. Keep that endpoint outside the plot for clipping.
        self.fraction(if self.logarithm.is_some() && value <= 0. {
            self.low * 1e-12
        } else {
            value
        })
    }
}

pub(super) fn draw_x_axis(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    node: Node<'_, '_>,
    scale: &Scale,
    area: Rect,
    base: &TextStyle,
) -> Result<()> {
    let style = text_style(ctx, node, base)?;
    let grid = grid_stroke(ctx, node);
    for &v in &scale.ticks {
        let x = area.x + scale.fraction(v) * area.width;
        if let Some(stroke) = &grid {
            polyline(
                out,
                vec![[x, area.y], [x, area.bottom()]],
                None,
                Some(stroke.clone()),
                false,
            );
        }
        if val(node, "tickLblPos", "nextTo") != "none" {
            label(
                out,
                &ctx.source,
                Rect {
                    x: x - 25.,
                    y: if val(node, "axPos", "b") == "t" {
                        area.y - 22.
                    } else {
                        area.bottom() + 4.
                    },
                    width: 50.,
                    height: 18.,
                },
                &numeric(v, false),
                &style,
                "ctr",
            );
        }
    }
    if let Some(stroke) = shape_stroke(ctx, node) {
        let y = if val(node, "axPos", "b") == "t" {
            area.y
        } else {
            area.bottom()
        };
        polyline(
            out,
            vec![[area.x, y], [area.right(), y]],
            None,
            Some(stroke),
            false,
        );
    }
    Ok(())
}
