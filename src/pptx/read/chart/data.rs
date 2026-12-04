//! Chart cache decoding, scalar options, and category formatting.
use super::{Node, Result, boolean, child, children, content, descendant, ensure, number};

pub(super) fn cache(node: Node<'_, '_>) -> Result<Vec<Option<String>>> {
    let data = if node.has_tag_name((content::C15, "dlblRangeCache")) {
        Some(node)
    } else {
        ["numCache", "strCache", "numLit", "strLit"]
            .iter()
            .find_map(|name| descendant(node, name))
            .or_else(|| {
                child(node, "multiLvlStrRef")
                    .and_then(|n| child(n, "multiLvlStrCache"))
                    .and_then(|n| child(n, "lvl"))
            })
    };
    let Some(data) = data else {
        return Ok(child(node, "v")
            .and_then(|n| n.text())
            .map(|s| vec![Some(content::xstring(s))])
            .unwrap_or_default());
    };
    let mut out = Vec::new();
    for p in children(data, "pt") {
        let index = number(p, "idx", 0.);
        ensure!(
            (0.0..100_000.0).contains(&index) && index.fract() == 0.,
            "invalid/excessive chart point index"
        );
        let index = index as usize;
        out.resize(out.len().max(index + 1), None);
        out[index] = child(p, "v").and_then(|n| n.text()).map(|s| {
            if matches!(data.tag_name().name(), "numCache" | "numLit") {
                s.into()
            } else {
                content::xstring(s)
            }
        });
    }
    let count = child(data, "ptCount")
        .map(|n| number(n, "val", 0.))
        .unwrap_or(out.len() as f64);
    ensure!(
        (0.0..=100_000.0).contains(&count),
        "excessive chart point count"
    );
    out.resize(out.len().max(count as usize), None);
    Ok(out)
}
pub(super) fn val<'a>(n: Node<'a, 'a>, name: &str, default: &'a str) -> &'a str {
    child(n, name)
        .and_then(|n| n.attribute("val"))
        .unwrap_or(default)
}
pub(super) fn value(n: Node<'_, '_>, name: &str, default: f64) -> f64 {
    child(n, name)
        .map(|n| number(n, "val", default))
        .unwrap_or(default)
}
pub(super) fn chart_percent(n: Node<'_, '_>, name: &str, default: f64) -> f64 {
    child(n, name)
        .and_then(|n| n.attribute("val"))
        .and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}
pub(super) fn flag(n: Node<'_, '_>, name: &str, default: bool) -> bool {
    child(n, name)
        .map(|n| boolean(n, "val", true))
        .unwrap_or(default)
}
pub(super) fn xy_plot(n: Node<'_, '_>) -> bool {
    matches!(n.tag_name().name(), "scatterChart" | "bubbleChart")
}
pub(super) fn nice_step(raw: f64) -> f64 {
    let magnitude = 10_f64.powf(raw.log10().floor());
    let ratio = raw / magnitude;
    [1., 2., 5., 10.]
        .into_iter()
        .find(|n| *n >= ratio)
        .unwrap_or(10.)
        * magnitude
}
pub(super) fn numeric(v: f64, percent: bool) -> String {
    if percent {
        return format!("{:.0}%", v * 100.);
    }
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}
pub(super) fn format_category(value: f64, format: &str, date1904: bool) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let format = format.to_ascii_lowercase();
    if matches!(
        format.as_str(),
        "m/d/yyyy"
            | "mm/dd/yyyy"
            | "yyyy-mm-dd"
            | "yyyy/m/d"
            | "d/m/yyyy"
            | "dd/mm/yyyy"
            | "m/d/yy"
            | "mm/dd/yy"
            | "mm-dd-yy"
            | "d-mmm"
            | "d-mmm-yy"
            | "mmm-yy"
            | "mmm"
            | "mmmm"
            | "yyyy"
            | "m/d"
            | "mm/dd"
            | "mm-dd"
    ) && (0.0..=2_958_465.0).contains(&value)
    {
        let mut day = value.floor() as i32;
        let mut year = if date1904 { 1904 } else { 1900 };
        let (month, date) = if !date1904 && day == 60 {
            (2, 29)
        } else {
            if !date1904 {
                day -= i32::from(day > 60) + 1;
            }
            if day < 0 {
                year = 1899;
                day = 364;
            }
            let leap = |y: i32| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
            while day >= if leap(year) { 366 } else { 365 } {
                day -= if leap(year) { 366 } else { 365 };
                year += 1;
            }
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
            let mut month = 0;
            while day >= months[month] {
                day -= months[month];
                month += 1;
            }
            (month + 1, day + 1)
        };
        let month_name = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ][month - 1];
        return match format.as_str() {
            "m/d/yy" => format!("{month}/{date}/{:02}", year % 100),
            "mm/dd/yy" => format!("{month:02}/{date:02}/{:02}", year % 100),
            "mm-dd-yy" => format!("{month:02}-{date:02}-{:02}", year % 100),
            "m/d" => format!("{month}/{date}"),
            "mm/dd" => format!("{month:02}/{date:02}"),
            "mm-dd" => format!("{month:02}-{date:02}"),
            "d-mmm" => format!("{date}-{}", &month_name[..3]),
            "d-mmm-yy" => format!("{date}-{}-{:02}", &month_name[..3], year % 100),
            "mmm-yy" => format!("{}-{:02}", &month_name[..3], year % 100),
            "mmm" => month_name[..3].into(),
            "mmmm" => month_name.into(),
            "yyyy" => year.to_string(),
            "mm/dd/yyyy" => format!("{month:02}/{date:02}/{year}"),
            "yyyy-mm-dd" => format!("{year}-{month:02}-{date:02}"),
            "yyyy/m/d" => format!("{year}/{month}/{date}"),
            "d/m/yyyy" => format!("{date}/{month}/{year}"),
            "dd/mm/yyyy" => format!("{date:02}/{month:02}/{year}"),
            _ => format!("{month}/{date}/{year}"),
        };
    }
    numeric(value, format.contains('%'))
}

#[cfg(test)]
mod tests {
    use super::format_category;
    #[test]
    fn cached_excel_dates_use_the_workbook_epoch_and_1900_leap_quirk() {
        assert_eq!(format_category(37261., "m/d/yyyy", false), "1/5/2002");
        assert_eq!(format_category(60., "yyyy-mm-dd", false), "1900-02-29");
        assert_eq!(format_category(61., "m/d/yyyy", false), "3/1/1900");
        assert_eq!(format_category(0., "yyyy-mm-dd", true), "1904-01-01");
        assert_eq!(format_category(0., "yyyy-mm-dd", false), "1899-12-31");
        assert_eq!(format_category(0.25, "0%", false), "25%");
    }
}
