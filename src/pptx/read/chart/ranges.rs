//! Shared axis data ranges, stacking, and logarithmic values.
use super::{Node, Result, Series, ensure, val};

pub(super) fn axis_data(
    s: &Series<'_>,
    x_values: bool,
    direction_x: bool,
    logarithmic: bool,
) -> Result<Vec<f64>> {
    let data = if x_values { &s.x_values } else { &s.values };
    let mut values = Vec::new();
    for (i, value) in data.iter().enumerate() {
        let Some(value) = *value else {
            continue;
        };
        if x_values && s.values.get(i).copied().flatten().is_none() {
            continue;
        }
        ensure!(
            !logarithmic || value > 0.,
            "non-positive values on a logarithmic chart axis are unsupported"
        );
        values.push(value);
        for errors in &s.errors {
            if errors.x == direction_x {
                values.extend(
                    errors
                        .range(i, value)
                        .into_iter()
                        .filter(|v| !logarithmic || *v > 0.),
                );
            }
        }
    }
    values.extend(
        s.trendlines
            .iter()
            .flat_map(|t| &t.points)
            .flatten()
            .map(|p| p[usize::from(!x_values)])
            .filter(|v| !logarithmic || *v > 0.),
    );
    Ok(values)
}

pub(super) fn logarithmic_values(kind: Node<'_, '_>, series: &[Series<'_>]) -> Result<Vec<f64>> {
    let grouping = val(kind, "grouping", "standard");
    let horizontal = matches!(kind.tag_name().name(), "barChart" | "bar3DChart")
        && val(kind, "barDir", "col") == "bar";
    let mut values = Vec::new();
    if matches!(grouping, "stacked" | "percentStacked") {
        let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
        for i in 0..n {
            let divisor = if grouping == "percentStacked" {
                series
                    .iter()
                    .filter_map(|s| s.values.get(i).copied().flatten())
                    .sum::<f64>()
            } else {
                1.
            };
            let mut sum = 0.;
            for s in series {
                if let Some(v) = s.values.get(i).copied().flatten() {
                    ensure!(
                        v > 0. && divisor > 0. && divisor.is_finite(),
                        "logarithmic chart axes require positive data"
                    );
                    sum += v / divisor;
                    ensure!(sum.is_finite(), "logarithmic stack exceeds numeric range");
                    values.push(sum);
                    for errors in &s.errors {
                        if errors.x == horizontal {
                            values.extend(
                                errors
                                    .range_scaled(i, sum, 1. / divisor)
                                    .into_iter()
                                    .filter(|v| *v > 0.),
                            );
                        }
                    }
                }
            }
        }
    } else {
        for s in series {
            values.extend(axis_data(s, false, horizontal, true)?);
        }
    }
    Ok(values)
}

pub(super) fn data_range(kind: Node<'_, '_>, series: &[Series<'_>]) -> (f64, f64) {
    let grouping = val(kind, "grouping", "standard");
    let stacked = matches!(grouping, "stacked" | "percentStacked");
    let n = series.iter().map(|s| s.values.len()).max().unwrap_or(0);
    let (mut low, mut high) = (0.0_f64, 0.0_f64);
    for point in series
        .iter()
        .flat_map(|s| &s.trendlines)
        .flat_map(|t| &t.points)
        .flatten()
    {
        low = low.min(point[1]);
        high = high.max(point[1]);
    }
    for i in 0..n {
        let (mut positive, mut negative) = (0.0_f64, 0.0_f64);
        for s in series {
            let Some(v) = s.values.get(i).copied().flatten() else {
                continue;
            };
            let top = if stacked {
                if v >= 0. {
                    positive += v;
                    positive
                } else {
                    negative += v;
                    negative
                }
            } else {
                v
            };
            high = high.max(top);
            low = low.min(top);
            let horizontal =
                kind.tag_name().name() == "barChart" && val(kind, "barDir", "col") == "bar";
            for errors in &s.errors {
                if errors.x == horizontal {
                    let [a, b] = errors.range(i, top);
                    low = low.min(a);
                    high = high.max(b);
                }
            }
        }
        if stacked {
            high = high.max(positive);
            low = low.min(negative);
        }
    }
    if grouping == "percentStacked" {
        (if low < 0. { -1. } else { 0. }, 1.)
    } else {
        (low, high)
    }
}
