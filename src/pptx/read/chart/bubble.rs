//! Bubble sizes are independent of the numeric X/Y axes.
use super::*;

pub(super) struct Options {
    factor: f64,
    area: bool,
    show_negative: bool,
}

impl Options {
    pub fn read(plot: Node<'_, '_>) -> Result<Self> {
        let factor = child(plot, "bubbleScale")
            .and_then(|n| n.attribute("val"))
            .map(|s| {
                let s = s.trim();
                s.strip_suffix('%')
                    .unwrap_or(s)
                    .parse::<f64>()
                    .context("invalid bubble scale")
            })
            .transpose()?
            .unwrap_or(100.);
        ensure!(
            (0. ..=300.).contains(&factor) && factor.fract() == 0.,
            "bubble scale must be between 0 and 300 percent"
        );
        let mode = val(plot, "sizeRepresents", "area");
        ensure!(matches!(mode, "area" | "w"), "unknown bubble size mode");
        Ok(Self {
            factor: factor / 100.,
            area: mode == "area",
            show_negative: flag(plot, "showNegBubbles", false),
        })
    }

    pub fn visible(&self, series: &Series<'_>, index: usize) -> bool {
        series
            .bubble_sizes
            .as_ref()
            .and_then(|s| s.get(index))
            .copied()
            .flatten()
            .is_some_and(|size| size > 0. || (size < 0. && self.show_negative))
    }

    pub fn scale(&self, series: &[Series<'_>], frame: Rect) -> (f64, f64) {
        let maximum = series
            .iter()
            .flat_map(|s| {
                (0..s.values.len())
                    .filter(|&i| self.visible(s, i))
                    .filter_map(|i| s.bubble_sizes.as_ref().unwrap()[i])
            })
            .map(f64::abs)
            .fold(0., f64::max);
        // Office's default diameter uses the chart frame, even with a manual
        // plot rectangle. Native probes cover 0..300%, both size modes, and
        // several frame heights. Automatic chart styling remains approximate.
        let ratio = 0.3 * self.factor;
        let diameter = (frame.width.min(frame.height) - 10.).max(0.) * ratio / (1. + ratio);
        (maximum, diameter)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        ctx: &mut Context<'_>,
        out: &mut Vec<Element>,
        plot: Node<'_, '_>,
        series: &Series<'_>,
        index: usize,
        at: [f64; 2],
        (maximum, max_diameter): (f64, f64),
        area: Rect,
    ) -> Result<f64> {
        let size = series.bubble_sizes.as_ref().unwrap()[index].unwrap();
        let relative = size.abs() / maximum;
        let diameter = max_diameter * if self.area { relative.sqrt() } else { relative };
        let point = children(series.node, "dPt").find(|n| value(*n, "idx", -1.) == index as f64);
        let three_d = point.map_or_else(
            || flag(series.node, "bubble3D", flag(plot, "bubble3D", false)),
            |point| {
                flag(
                    point,
                    "bubble3D",
                    flag(series.node, "bubble3D", flag(plot, "bubble3D", false)),
                )
            },
        );
        if three_d
            && !ctx
                .diagnostics
                .iter()
                .any(|d| d.code == "pptx_bubble_3d" && d.source_id == ctx.source)
        {
            ctx.issue(
                "pptx_bubble_3d",
                "3-D bubble shading is approximated with flat editable circles.",
            );
        }
        if diameter == 0. {
            // A zero scale hides the marks but retains their data labels.
            return Ok(0.);
        }
        let properties = point.and_then(|p| child(p, "spPr"));
        let series_properties = child(series.node, "spPr");
        let fill = if size < 0. {
            // Office shows enabled negative sizes in white, independently of
            // invertIfNegative or the point's ordinary fill color.
            Some(Brush::Solid { color: [255; 4] })
        } else {
            let owner = properties
                .filter(|p| super::super::inheritance::fill(*p).is_some())
                .or(series_properties);
            if owner.is_some_and(|p| child(p, "noFill").is_some()) {
                None
            } else {
                Some(point_fill(
                    ctx,
                    series,
                    index,
                    flag(plot, "varyColors", false),
                ))
            }
        };
        let stroke = series_properties.and_then(|p| child(p, "ln")).map_or_else(
            || Some(line_style(series.fill.clone(), 0.75)),
            |line| ctx.theme.stroke(line, None),
        );
        let stroke = properties.and_then(|p| child(p, "ln")).map_or_else(
            || stroke.clone(),
            |line| ctx.theme.stroke_over(line, None, stroke.clone()),
        );
        draw_circle(out, at, diameter, area, fill, stroke)?;
        Ok(diameter)
    }
}

fn draw_circle(
    out: &mut Vec<Element>,
    at: [f64; 2],
    diameter: f64,
    area: Rect,
    fill: Option<Brush>,
    stroke: Option<Stroke>,
) -> Result<()> {
    let radius = diameter / 2.;
    let bounds = Rect {
        x: at[0] - radius,
        y: at[1] - radius,
        width: diameter,
        height: diameter,
    };
    if !intersects(at, radius, area) {
        return Ok(());
    }
    if bounds.x >= area.x
        && bounds.y >= area.y
        && bounds.right() <= area.right()
        && bounds.bottom() <= area.bottom()
    {
        out.extend(geometry::preset("ellipse", bounds, fill, stroke)?);
        return Ok(());
    }
    // Clip only boundary bubbles. Keep their fill and the visible circular
    // outline separate, so a cut edge does not acquire an artificial border.
    let points: Vec<_> = (0..=256)
        .map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / 256.;
            [at[0] + radius * angle.cos(), at[1] + radius * angle.sin()]
        })
        .collect();
    if fill.is_some() {
        polyline(out, clip_polygon(points.clone(), area), fill, None, true);
    }
    if stroke.is_some() {
        let mut run = Vec::new();
        for pair in points.windows(2) {
            if let Some([a, b]) = clip_segment(pair[0], pair[1], area) {
                if run.last().is_some_and(|last: &[f64; 2]| {
                    (last[0] - a[0]).abs() > 1e-8 || (last[1] - a[1]).abs() > 1e-8
                }) {
                    polyline(out, std::mem::take(&mut run), None, stroke.clone(), false);
                }
                if run.is_empty() {
                    run.push(a);
                }
                run.push(b);
            } else {
                polyline(out, std::mem::take(&mut run), None, stroke.clone(), false);
            }
        }
        polyline(out, run, None, stroke, false);
    }
    Ok(())
}

pub(super) fn intersects(at: [f64; 2], radius: f64, area: Rect) -> bool {
    at.iter().all(|v| v.is_finite())
        && radius > 0.
        && (at[0] - at[0].clamp(area.x, area.right()))
            .hypot(at[1] - at[1].clamp(area.y, area.bottom()))
            < radius
}

pub(super) fn sizes(series: Node<'_, '_>) -> Result<Vec<Option<f64>>> {
    let source = child(series, "bubbleSize").context("bubble series has no size data")?;
    let sizes = cache(source)?
        .into_iter()
        .map(|v| v.map(|s| s.parse::<f64>()).transpose())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!(
        !sizes.is_empty() && sizes.iter().flatten().all(|v| v.is_finite()),
        "bubble series requires finite cached sizes"
    );
    Ok(sizes)
}

pub(super) fn label_frame(
    labels: Node<'_, '_>,
    local: Option<Node<'_, '_>>,
    at: [f64; 2],
    radius: f64,
    size: f64,
) -> (Rect, &'static str) {
    let position = local
        .and_then(|n| child(n, "dLblPos"))
        .and_then(|n| n.attribute("val"))
        .unwrap_or_else(|| val(labels, "dLblPos", "r"));
    let mut bounds = Rect {
        x: at[0] - 28.,
        y: at[1] - size / 2.,
        width: 56.,
        height: size * 2.,
    };
    let align = match position {
        "ctr" => "ctr",
        "l" => {
            bounds.x = at[0] - radius - bounds.width - 4.;
            "r"
        }
        "t" => {
            bounds.y = at[1] - radius - size - 4.;
            "ctr"
        }
        "b" => {
            bounds.y = at[1] + radius + 4.;
            "ctr"
        }
        _ => {
            bounds.x = at[0] + radius + 4.;
            "l"
        }
    };
    (bounds, align)
}
