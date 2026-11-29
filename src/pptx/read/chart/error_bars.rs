use super::*;

pub(super) struct ErrorBars {
    pub x: bool,
    plus: Vec<Option<f64>>,
    minus: Vec<Option<f64>>,
    cap: bool,
    stroke: Option<Stroke>,
}

impl ErrorBars {
    pub fn read(
        ctx: &mut Context<'_>,
        node: Node<'_, '_>,
        kind: Node<'_, '_>,
        ys: &[Option<f64>],
        xs: &[Option<f64>],
    ) -> Vec<Self> {
        children(node, "errBars")
            .filter_map(|n| match Self::parse(ctx, n, kind, ys, xs) {
                Ok(bars) => Some(bars),
                Err(error) => {
                    ctx.issue("unsupported_pptx_chart", format!("Error bars: {error:#}"));
                    None
                }
            })
            .collect()
    }

    fn parse(
        ctx: &Context<'_>,
        node: Node<'_, '_>,
        kind: Node<'_, '_>,
        ys: &[Option<f64>],
        xs: &[Option<f64>],
    ) -> Result<Self> {
        let horizontal =
            kind.tag_name().name() == "barChart" && val(kind, "barDir", "col") == "bar";
        let scatter = kind.tag_name().name() == "scatterChart";
        ensure!(
            matches!(
                kind.tag_name().name(),
                "barChart" | "lineChart" | "areaChart" | "scatterChart"
            ),
            "unsupported chart type"
        );
        ensure!(
            val(kind, "grouping", "standard") != "percentStacked",
            "error bars on percentage stacks are unsupported"
        );
        let direction = val(node, "errDir", if horizontal { "x" } else { "y" });
        ensure!(matches!(direction, "x" | "y"), "unknown direction");
        let x = direction == "x";
        ensure!(
            scatter || x == horizontal,
            "error bars on a category axis are unsupported"
        );
        let values = if scatter && x { xs } else { ys };
        let mode = val(node, "errValType", "");
        ensure!(
            matches!(mode, "fixedVal" | "percentage" | "cust"),
            "unsupported amount type: {mode}"
        );
        let sides = val(node, "errBarType", "both");
        ensure!(
            matches!(sides, "both" | "plus" | "minus"),
            "unknown error bar sides"
        );
        let amount = value(node, "val", 0.);
        ensure!(
            amount.is_finite() && amount >= 0.,
            "invalid error bar amount"
        );
        let amounts = |side| -> Result<Vec<Option<f64>>> {
            if sides != "both" && sides != side {
                return Ok(Vec::new());
            }
            let amounts = if mode == "cust" {
                let cached =
                    cache(child(node, side).context("custom error bars have no cached values")?)?;
                ensure!(
                    !cached.is_empty(),
                    "custom error bars have no cached values"
                );
                cached
                    .into_iter()
                    .map(|s| s.map(|s| s.parse::<f64>()).transpose())
                    .collect::<std::result::Result<Vec<_>, _>>()?
            } else {
                values
                    .iter()
                    .map(|v| {
                        v.map(|v| {
                            if mode == "percentage" {
                                v.abs() * amount / 100.
                            } else {
                                amount
                            }
                        })
                    })
                    .collect()
            };
            ensure!(
                amounts.iter().flatten().all(|v| v.is_finite() && *v >= 0.),
                "invalid error bar values"
            );
            Ok(amounts)
        };
        Ok(Self {
            x,
            plus: amounts("plus")?,
            minus: amounts("minus")?,
            cap: !flag(node, "noEndCap", false),
            stroke: child(node, "spPr")
                .and_then(|p| child(p, "ln"))
                .map(|n| ctx.theme.stroke(n, None))
                .unwrap_or_else(|| {
                    Some(line_style(
                        Brush::Solid {
                            color: [89, 89, 89, 255],
                        },
                        1.,
                    ))
                }),
        })
    }

    pub fn range(&self, i: usize, center: f64) -> [f64; 2] {
        [
            center - self.minus.get(i).copied().flatten().unwrap_or(0.),
            center + self.plus.get(i).copied().flatten().unwrap_or(0.),
        ]
    }

    pub fn draw(
        &self,
        out: &mut Vec<Element>,
        i: usize,
        center: f64,
        position: [f64; 2],
        scale: &axis::Scale,
        area: Rect,
    ) {
        let Some(stroke) = &self.stroke else {
            return;
        };
        let map = |v| {
            if self.x {
                [area.x + scale.fraction(v) * area.width, position[1]]
            } else {
                [position[0], area.bottom() - scale.fraction(v) * area.height]
            }
        };
        let [lo, hi] = self.range(i, center);
        let [a, b] = [map(lo), map(hi)];
        if let Some([a, b]) = clip_segment(a, b, area) {
            polyline(out, vec![a, b], None, Some(stroke.clone()), false);
        }
        if self.cap {
            for (value, point, amount) in [(lo, a, self.minus.get(i)), (hi, b, self.plus.get(i))] {
                if amount.is_some_and(|a| a.is_some()) && scale.contains(value) {
                    let d = if self.x { [0., 3.] } else { [3., 0.] };
                    if let Some([a, b]) = clip_segment(
                        [point[0] - d[0], point[1] - d[1]],
                        [point[0] + d[0], point[1] + d[1]],
                        area,
                    ) {
                        polyline(out, vec![a, b], None, Some(stroke.clone()), false);
                    }
                }
            }
        }
    }
}
