//! Calendar categories reserve space for dates absent from the cached series.
use super::*;

pub(super) struct Categories {
    positions: Vec<f64>,
    ticks: Vec<(f64, String)>,
    low: f64,
    padding: f64,
    pub bands: f64,
}

impl Categories {
    pub fn read(
        axis: Option<Node<'_, '_>>,
        series: &Series<'_>,
        mid: bool,
        epoch: bool,
    ) -> Result<Option<Self>> {
        let Some(axis) = axis.filter(|a| a.tag_name().name() == "dateAx") else {
            return Ok(None);
        };
        let Some(cat) = child(series.node, "cat") else {
            return Ok(None);
        };
        let cached_format = descendant(cat, "formatCode").and_then(|n| n.text());
        let format = child(axis, "numFmt")
            .and_then(|n| n.attribute("formatCode"))
            .or(cached_format)
            .unwrap_or("General");
        // Office retains ordinary category spacing when the cache and axis have
        // no date number format, even if the axis element is dateAx.
        if !format.to_ascii_lowercase().contains(['y', 'd'])
            && !matches!(format.to_ascii_lowercase().as_str(), "mmm" | "mmmm")
        {
            return Ok(None);
        }
        let serials = cache(cat)?
            .into_iter()
            .map(|v| {
                v.context("date axis has a missing cached date")?
                    .parse::<f64>()
                    .context("date axis has a nonnumeric date")
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !serials.is_empty() && serials.iter().all(|v| (0. ..=2_958_465.).contains(v)),
            "invalid cached chart dates"
        );
        let unit = val(axis, "baseTimeUnit", "days");
        ensure!(
            matches!(unit, "days" | "months" | "years"),
            "unknown date axis unit"
        );
        let coordinate = |serial: f64| -> f64 {
            if unit == "days" {
                serial.floor()
            } else {
                let (year, month) = year_month(serial, epoch);
                if unit == "months" {
                    (year * 12 + month - 1) as f64
                } else {
                    year as f64
                }
            }
        };
        let positions = serials.into_iter().map(coordinate).collect::<Vec<_>>();
        let mut low = positions.iter().copied().fold(f64::INFINITY, f64::min);
        let mut high = positions.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if let Some(scaling) = child(axis, "scaling") {
            for (name, target) in [("min", &mut low), ("max", &mut high)] {
                if let Some(n) = child(scaling, name) {
                    let serial = number(n, "val", f64::NAN);
                    ensure!(
                        (0. ..=2_958_465.).contains(&serial),
                        "invalid date axis limit"
                    );
                    *target = coordinate(serial);
                }
            }
        }
        ensure!(high >= low, "invalid date axis range");
        let padding = if mid && high > low { 0. } else { 0.5 };
        let bands = high - low + padding * 2.;
        let major_unit = val(axis, "majorTimeUnit", unit);
        ensure!(
            matches!(major_unit, "days" | "months" | "years"),
            "unknown date axis major unit"
        );
        let step = value(axis, "majorUnit", ((high - low) / 10.).ceil().max(1.));
        ensure!(
            step >= 1. && step.fract() == 0. && step <= 2_958_465.,
            "invalid date axis major interval"
        );
        let to_serial = |position: f64| match unit {
            "months" => month_serial(position as i32 / 12, position as i32 % 12 + 1, epoch),
            "years" => month_serial(position as i32, 1, epoch),
            _ => position,
        };
        let mut tick = to_serial(low).max(0.);
        let mut ticks = Vec::new();
        while tick <= 2_958_465. && coordinate(tick) <= high {
            ensure!(ticks.len() < 1000, "excessive date axis ticks");
            ticks.push((coordinate(tick), format_category(tick, format, epoch)));
            let next = match major_unit {
                "months" | "years" => {
                    let (year, month) = year_month(tick, epoch);
                    let months = year * 12 + month - 1
                        + step as i32 * if major_unit == "years" { 12 } else { 1 };
                    month_serial(months / 12, months % 12 + 1, epoch)
                }
                _ => tick + step,
            };
            ensure!(next > tick, "date axis interval does not advance");
            tick = next;
        }
        Ok(Some(Self {
            positions,
            ticks,
            low,
            padding,
            bands,
        }))
    }
    fn at(&self, value: f64, reversed: bool) -> f64 {
        let f = (value - self.low + self.padding) / self.bands;
        if reversed { 1. - f } else { f }
    }
    pub fn fraction(&self, index: usize, reversed: bool) -> f64 {
        self.positions
            .get(index)
            .map_or(f64::NAN, |&v| self.at(v, reversed))
    }
    pub fn labels(&self, reversed: bool) -> impl Iterator<Item = (f64, String)> + '_ {
        self.ticks
            .iter()
            .map(move |(v, s)| (self.at(*v, reversed), s.clone()))
    }
}

fn year_month(serial: f64, epoch: bool) -> (i32, i32) {
    let iso = format_category(serial, "yyyy-mm-dd", epoch);
    let mut parts = iso.split('-');
    (
        parts.next().and_then(|s| s.parse().ok()).unwrap_or(1900),
        parts.next().and_then(|s| s.parse().ok()).unwrap_or(1),
    )
}
fn month_serial(year: i32, month: i32, epoch: bool) -> f64 {
    let leap = |y: i32| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days_before = |y: i32| 365 * (y - 1) + (y - 1) / 4 - (y - 1) / 100 + (y - 1) / 400;
    let months = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let days = days_before(year) - days_before(if epoch { 1904 } else { 1900 })
        + months[..(month - 1) as usize].iter().sum::<i32>();
    (days
        + if epoch {
            0
        } else {
            1 + i32::from((year, month) >= (1900, 3))
        }) as f64
}
