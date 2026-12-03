//! Calendar categories and trendlines share one coordinate system. Regression
//! uses the serial date at the start of each base unit; drawing uses calendar
//! positions so a month/year remains one band despite its variable day count.
use super::*;

pub(super) struct Data {
    pub positions: Vec<f64>,
    pub serials: Vec<f64>,
    calendar: Calendar,
    limits: [f64; 2],
}

#[derive(Clone, Copy)]
struct Calendar {
    unit: Unit,
    epoch: bool,
}

#[derive(Clone, Copy)]
enum Unit {
    Days,
    Months,
    Years,
}

impl Calendar {
    fn coordinate(self, serial: f64) -> f64 {
        if matches!(self.unit, Unit::Days) {
            serial.floor()
        } else {
            let (year, month) = year_month(serial, self.epoch);
            match self.unit {
                Unit::Months => (year * 12 + month - 1) as f64,
                _ => year as f64,
            }
        }
    }

    fn serial(self, position: f64) -> f64 {
        let start = |p: f64| match self.unit {
            Unit::Months => month_serial(p as i32 / 12, p as i32 % 12 + 1, self.epoch),
            Unit::Years => month_serial(p as i32, 1, self.epoch),
            Unit::Days => p,
        };
        let low = position.floor();
        let fraction = position - low;
        let a = start(low);
        if fraction == 0. {
            a
        } else {
            a + fraction * (start(low + 1.) - a)
        }
    }
}

impl Data {
    pub fn read(
        axis: Option<Node<'_, '_>>,
        node: Node<'_, '_>,
        epoch: bool,
    ) -> Result<Option<Self>> {
        let Some(axis) = axis.filter(|a| a.tag_name().name() == "dateAx") else {
            return Ok(None);
        };
        let Some(cat) = child(node, "cat") else {
            return Ok(None);
        };
        let format = date_format(axis, node);
        // Office retains ordinary category spacing if neither cache nor axis
        // supplies a date format, even when the axis element is dateAx.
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
        let unit = match val(axis, "baseTimeUnit", "days") {
            "days" => Unit::Days,
            "months" => Unit::Months,
            "years" => Unit::Years,
            _ => anyhow::bail!("unknown date axis unit"),
        };
        let calendar = Calendar { unit, epoch };
        let positions: Vec<_> = serials
            .into_iter()
            .map(|v| calendar.coordinate(v))
            .collect();
        let serials = positions.iter().map(|&v| calendar.serial(v)).collect();
        Ok(Some(Self {
            positions,
            serials,
            calendar,
            limits: [calendar.coordinate(0.), calendar.coordinate(2_958_465.)],
        }))
    }

    pub fn serial(&self, position: f64) -> Option<f64> {
        // Check before converting to integer calendar fields (including forecast
        // input), so extreme OOXML values cannot overflow calendar arithmetic.
        let [low, high] = self.limits;
        (low..=high)
            .contains(&position)
            .then(|| self.calendar.serial(position))
    }
}

pub(super) struct Categories {
    ticks: Vec<(f64, String)>,
    low: f64,
    padding: f64,
    pub bands: f64,
}

impl Categories {
    pub fn read(
        axis: Option<Node<'_, '_>>,
        series: &[&Series<'_>],
        mid: bool,
    ) -> Result<Option<Self>> {
        let Some(first) = series.iter().find(|s| s.dates.is_some()) else {
            return Ok(None);
        };
        let axis = axis.context("calendar data has no date axis")?;
        let calendar = first.dates.as_ref().unwrap().calendar;
        let format = date_format(axis, first.node);
        let positions = series
            .iter()
            .filter_map(|s| s.dates.as_ref())
            .flat_map(|d| &d.positions);
        let mut low = positions.clone().copied().fold(f64::INFINITY, f64::min);
        let mut high = positions.copied().fold(f64::NEG_INFINITY, f64::max);
        for trend in series.iter().flat_map(|s| &s.trendlines) {
            let [a, b] = trend.domain();
            // Native date axes reserve whole forecast periods. The upper
            // half-band absorbs up to half a period before adding another
            // band; the lower bound advances only by complete periods.
            low = low.min(a.ceil());
            high = high.max((b - 0.5).ceil());
        }
        if let Some(scaling) = child(axis, "scaling") {
            for (name, target) in [("min", &mut low), ("max", &mut high)] {
                if let Some(n) = child(scaling, name) {
                    let serial = number(n, "val", f64::NAN);
                    ensure!(
                        (0. ..=2_958_465.).contains(&serial),
                        "invalid date axis bound"
                    );
                    *target = calendar.coordinate(serial);
                }
            }
        }
        ensure!(high >= low, "date axis maximum precedes minimum");
        let padding = if mid && high > low { 0. } else { 0.5 };
        let bands = (high - low + 2. * padding).max(1.);
        let unit = match calendar.unit {
            Unit::Days => "days",
            Unit::Months => "months",
            Unit::Years => "years",
        };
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
        let mut tick = calendar.serial(low.ceil()).max(0.);
        let mut ticks = Vec::new();
        while tick <= 2_958_465. && calendar.coordinate(tick) <= high {
            ensure!(ticks.len() < 1000, "excessive date axis ticks");
            ticks.push((
                calendar.coordinate(tick),
                format_category(tick, format, calendar.epoch),
            ));
            let next = match major_unit {
                "months" | "years" => {
                    let (year, month) = year_month(tick, calendar.epoch);
                    let months = year * 12 + month - 1
                        + step as i32 * if major_unit == "years" { 12 } else { 1 };
                    month_serial(months / 12, months % 12 + 1, calendar.epoch)
                }
                _ => tick + step,
            };
            ensure!(next > tick, "date axis interval does not advance");
            tick = next;
        }
        Ok(Some(Self {
            ticks,
            low,
            padding,
            bands,
        }))
    }

    pub fn fraction(&self, value: f64, reversed: bool) -> f64 {
        let f = (value - self.low + self.padding) / self.bands;
        if reversed { 1. - f } else { f }
    }

    pub fn labels(&self, reversed: bool) -> impl Iterator<Item = (f64, String)> + '_ {
        self.ticks
            .iter()
            .map(move |(v, s)| (self.fraction(*v, reversed), s.clone()))
    }
}

fn date_format<'a>(axis: Node<'a, 'a>, series: Node<'a, 'a>) -> &'a str {
    child(axis, "numFmt")
        .and_then(|n| n.attribute("formatCode"))
        .or_else(|| {
            child(series, "cat")
                .and_then(|n| descendant(n, "formatCode"))
                .and_then(|n| n.text())
        })
        .unwrap_or("General")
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
