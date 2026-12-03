use super::*;
use std::io::Read;

const DAYS: [f64; 5] = [45000., 45001., 45004., 45006., 45009.];
const MONTHS: [f64; 5] = [44927., 44958., 45047., 45108., 45200.];
const YEARS: [f64; 5] = [42005., 42370., 43466., 44197., 45292.];

fn date_axes(unit: &str, options: &str) -> String {
    format!(
        "<c:dateAx><c:axId val=\"1\"/>{options}<c:delete val=\"0\"/><c:axPos val=\"b\"/><c:numFmt formatCode=\"yyyy-mm-dd\" sourceLinked=\"0\"/><c:crossAx val=\"2\"/><c:baseTimeUnit val=\"{unit}\"/></c:dateAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:min val=\"0\"/><c:max val=\"14\"/></c:scaling><c:delete/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/><c:crossBetween val=\"between\"/></c:valAx>"
    )
}
fn date_series(xs: &[f64], ys: &[Option<f64>], trends: &str) -> String {
    series(
        &xs.iter().copied().map(Some).collect::<Vec<_>>(),
        ys,
        trends,
        false,
    )
}
fn read_dates(
    xs: &[f64],
    ys: &[Option<f64>],
    trends: &str,
    unit: &str,
    options: &str,
    epoch: bool,
) -> Presentation {
    let bytes = date_deck(
        &format!(
            "<c:lineChart>{}{IDS}</c:lineChart>",
            date_series(xs, ys, trends)
        ),
        &date_axes(unit, options),
        epoch,
    );
    let p = pptx::read(&bytes).unwrap();
    supported(&p);
    p
}
fn date_deck(plots: &str, axes: &str, epoch: bool) -> Vec<u8> {
    let bytes = deck(plots, axes, "");
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let mut value = Vec::new();
        file.read_to_end(&mut value).unwrap();
        if file.name() == "ppt/charts/chart.xml" {
            value = String::from_utf8(value)
                .unwrap()
                .replace(
                    "<c:chart>",
                    &format!("<c:date1904 val=\"{}\"/><c:chart>", u8::from(epoch)),
                )
                .into_bytes();
        }
        output
            .start_file(file.name(), zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&value).unwrap();
    }
    output.finish().unwrap().into_inner()
}
fn relative_points(p: &Presentation) -> Vec<[f64; 2]> {
    points(marks(p)[0])
        .into_iter()
        .map(|[x, y]| [(x - 110.) / 480., (380. - y) / 300. * 14.])
        .collect()
}

#[test]
fn calendar_days_use_serial_regression_and_keep_missing_day_spacing() {
    // PowerPoint: y = 0.7963x - 35831, R² = 0.8392 (rounded display).
    let p = read_dates(
        &DAYS,
        &Y,
        &trend("linear", "<c:dispEq/><c:dispRSqr/>"),
        "days",
        "",
        false,
    );
    let label = label_text(&p);
    assert!(label.contains("y = 0.7963x - 35830.7185"), "{label}");
    assert!(label.contains("R² = 0.8392"), "{label}");
    let ps = relative_points(&p);
    near(ps[0][0], 0.05);
    near(ps.last().unwrap()[0], 0.95);
    near(ps[0][1], 2.614814814814815);
    near(ps.last().unwrap()[1], 9.781481481481482);
    assert!(label.contains("2023-03-16"));
}

#[test]
fn moving_average_keeps_date_windows_and_missing_values() {
    for (ys, expected) in [
        (Y, [3.5, 4.5, 6., 9.]),
        (
            [Some(2.), None, Some(4.), Some(8.), Some(10.)],
            [2., 4., 6., 9.],
        ),
    ] {
        let p = read_dates(
            &DAYS,
            &ys,
            &trend("movingAvg", "<c:period val=\"2\"/>"),
            "days",
            "",
            false,
        );
        let ps = relative_points(&p);
        for ((p, y), x) in ps.iter().zip(expected).zip([0.15, 0.45, 0.65, 0.95]) {
            near(p[0], x);
            near(p[1], y);
        }
    }
}

#[test]
fn calendar_base_units_normalize_dates_before_regression() {
    for (unit, xs, offset) in [
        ("days", DAYS, 0.5),
        ("months", MONTHS, 10.),
        ("years", YEARS, 90.),
    ] {
        for epoch in [false, true] {
            let xs = xs.map(|v| v - if epoch { 1462. } else { 0. });
            let source = read_dates(
                &xs,
                &Y,
                &trend("poly", "<c:order val=\"2\"/><c:dispEq/><c:dispRSqr/>"),
                unit,
                "",
                epoch,
            );
            let shifted = read_dates(
                &xs.map(|v| v + offset),
                &Y,
                &trend("poly", "<c:order val=\"2\"/><c:dispEq/><c:dispRSqr/>"),
                unit,
                "",
                epoch,
            );
            assert_eq!(label_text(&source), label_text(&shifted), "{unit}, {epoch}");
            let a = relative_points(&source);
            let b = relative_points(&shifted);
            for (a, b) in a.iter().zip(b) {
                near(a[0], b[0]);
                near(a[1], b[1]);
            }
        }
    }
}

#[test]
fn calendar_month_forecasts_use_calendar_intervals_and_leap_days() {
    // 2024 Jan 1, Feb 1, Mar 1; y equals days since Jan 1. The April
    // forecast is 91, not 90 (a fixed 30-day month) or 92 (31-day month).
    let xs = [45292., 45323., 45352.];
    let ys = [Some(0.), Some(31. / 10.), Some(60. / 10.)];
    for epoch in [false, true] {
        let p = read_dates(
            &xs.map(|v| v - if epoch { 1462. } else { 0. }),
            &ys,
            &trend("linear", "<c:forward val=\"1\"/><c:backward val=\"1\"/>"),
            "months",
            "",
            epoch,
        );
        let ps = relative_points(&p);
        // The backward forecast is clipped where y reaches zero.
        near(ps[0][0], 0.3);
        near(ps[0][1], 0.);
        near(ps.last().unwrap()[0], 0.9);
        near(ps.last().unwrap()[1], 9.1);
        let text = label_text(&p);
        assert!(
            text.contains("2023-12-01") && text.contains("2024-04-01"),
            "{text}"
        );
    }
}

#[test]
fn calendar_forecasts_respect_reversal_and_explicit_clipping() {
    for reversed in [false, true] {
        let p = read_dates(
            &DAYS,
            &Y,
            &trend("linear", "<c:forward val=\"2\"/><c:backward val=\"1\"/>"),
            "days",
            &format!(
                "<c:scaling><c:orientation val=\"{}\"/><c:min val=\"45001\"/><c:max val=\"45006\"/></c:scaling>",
                if reversed { "maxMin" } else { "minMax" }
            ),
            false,
        );
        let ps = relative_points(&p);
        near(ps[0][0], if reversed { 1. } else { 0. });
        near(ps.last().unwrap()[0], if reversed { 0. } else { 1. });
        near(ps[0][1], 3.012962962962963);
        near(ps.last().unwrap()[1], 7.790740740740741);
    }
}

#[test]
fn dated_plot_groups_share_forecasts_and_keep_per_series_positions() {
    let a = date_series(
        &[45000., 45004.],
        &[Some(2.), Some(6.)],
        &trend("linear", "<c:forward val=\"2\"/>"),
    );
    let b = date_series(
        &[45001., 45002., 45003.],
        &[Some(2.), Some(4.), Some(6.)],
        &trend("movingAvg", "<c:period val=\"2\"/>"),
    );
    let plots = format!("<c:lineChart>{a}{IDS}</c:lineChart><c:lineChart>{b}{IDS}</c:lineChart>");
    let p = pptx::read(&date_deck(&plots, &date_axes("days", ""), false)).unwrap();
    supported(&p);
    let marks = marks(&p);
    assert_eq!(marks.len(), 2);
    let moving = points(marks[1]);
    near((moving[0][0] - 110.) / 480., 2.5 / 7.);
    near((moving[1][0] - 110.) / 480., 3.5 / 7.);
    let ps = points(marks[0]);
    near((ps[0][0] - 110.) / 480., 0.5 / 7.);
    near((ps.last().unwrap()[0] - 110.) / 480., 6.5 / 7.);
}

#[test]
fn date_axis_without_date_format_retains_category_regression() {
    let s = date_series(&DAYS, &Y, &trend("linear", "<c:dispEq/>"));
    let p = pptx::read(&date_deck(
        &format!("<c:lineChart>{s}{IDS}</c:lineChart>"),
        &axes(false).replace("catAx", "dateAx"),
        false,
    ))
    .unwrap();
    supported(&p);
    assert!(label_text(&p).contains("y = 1.9x + 0.1"));
}

#[test]
fn calendar_equation_and_paths_survive_editable_roundtrip() {
    let p = read_dates(
        &MONTHS,
        &Y,
        &trend(
            "poly",
            "<c:order val=\"2\"/><c:forward val=\"1\"/><c:dispEq/><c:dispRSqr/>",
        ),
        "months",
        "",
        false,
    );
    let (back, _) = compile_import(&p);
    assert_eq!(marks(&back).len(), 1);
    assert!(label_text(&back).contains("R² ="));
    let a = points(marks(&p)[0]);
    let b = points(marks(&back)[0]);
    for (a, b) in a.iter().zip(b) {
        assert!((a[0] - b[0]).abs() < 0.02);
        assert!((a[1] - b[1]).abs() < 0.02);
    }
}

#[test]
fn date_sized_exponential_and_power_fits_keep_finite_centered_equations() {
    for kind in ["exp", "power"] {
        let p = read_dates(
            &DAYS,
            &Y,
            &trend(kind, "<c:dispEq/><c:dispRSqr/>"),
            "days",
            "",
            false,
        );
        let text = label_text(&p);
        assert!(
            text.contains(if kind == "exp" {
                "(x - 45004.5)"
            } else {
                "(x / "
            }),
            "{text}"
        );
        assert!(text.contains("R² = 0.8435"), "{text}");
        let ps = relative_points(&p);
        assert!(ps.iter().all(|p| p[1] > 0. && p[1] < 14.));
    }
}

#[test]
fn date_forecast_outside_calendar_range_is_diagnosed_without_panicking() {
    let s = date_series(&DAYS, &Y, &trend("linear", "<c:forward val=\"1e300\"/>"));
    let p = pptx::read(&date_deck(
        &format!("<c:lineChart>{s}{IDS}</c:lineChart>"),
        &date_axes("months", ""),
        false,
    ))
    .unwrap();
    assert!(
        p.diagnostics
            .iter()
            .any(|d| d.code == "unsupported_pptx_chart" && d.message.contains("Trendline:"))
    );
    assert!(marks(&p).is_empty());
}

#[test]
fn unsorted_dates_are_sorted_before_moving_average() {
    let a = read_dates(
        &DAYS,
        &Y,
        &trend("movingAvg", "<c:period val=\"2\"/>"),
        "days",
        "",
        false,
    );
    let b = read_dates(
        &[45006., 45000., 45009., 45001., 45004.],
        &[Some(8.), Some(2.), Some(10.), Some(5.), Some(4.)],
        &trend("movingAvg", "<c:period val=\"2\"/>"),
        "days",
        "",
        false,
    );
    assert_eq!(relative_points(&a), relative_points(&b));
}

#[test]
fn fractional_date_forecasts_fill_the_half_bands() {
    let p = read_dates(
        &MONTHS,
        &Y,
        &trend(
            "linear",
            "<c:forward val=\"1.5\"/><c:backward val=\"0.5\"/>",
        ),
        "months",
        "",
        false,
    );
    let ps = relative_points(&p);
    near(ps[0][0], 0.);
    near(ps.last().unwrap()[0], 1.);
}

#[test]
fn fractional_date_forecasts_expand_past_the_upper_half_band() {
    // Native PowerPoint retains January at the lower edge and extends the
    // upper calendar bound to December for a 1.8-month forward forecast.
    let p = read_dates(
        &MONTHS,
        &Y,
        &trend(
            "linear",
            "<c:forward val=\"1.8\"/><c:backward val=\"0.9\"/>",
        ),
        "months",
        "",
        false,
    );
    let ps = relative_points(&p);
    near(ps[0][0], 0.);
    near(ps.last().unwrap()[0], 11.3 / 12.);
}

#[test]
fn date_axis_short_hyphen_format_keeps_date_labels() {
    let p = pptx::read(&date_deck(
        &format!(
            "<c:lineChart>{}{IDS}</c:lineChart>",
            date_series(&DAYS, &Y, &trend("linear", ""))
        ),
        &date_axes("days", "").replace("yyyy-mm-dd", "mm-dd"),
        false,
    ))
    .unwrap();
    supported(&p);
    let text = label_text(&p);
    assert!(text.contains("03-15") && text.contains("03-24"));
}
