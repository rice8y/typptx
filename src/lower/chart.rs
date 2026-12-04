use super::{BTreeMap, Capture, Chart, Element, Result, decorations, ensure};
use anyhow::Context;

pub(super) fn prepare(
    capture: &Capture,
    page: usize,
    used: &mut [bool],
    native: &mut BTreeMap<usize, (Vec<Element>, bool)>,
) -> Result<()> {
    for span in capture.charts.iter().filter(|s| s.page == page) {
        let end = span
            .end
            .context("native chart has no closing metadata on its page")?;
        ensure!(
            end >= span.start && end <= used.len(),
            "invalid native chart display range"
        );
        ensure!(
            used[span.start..end].iter().all(|u| !u),
            "nested native charts are not supported"
        );
        let mut chart: Chart =
            serde_json::from_str(&span.payload).context("invalid native chart metadata")?;
        ensure!(
            chart.bounds.width.is_finite()
                && chart.bounds.height.is_finite()
                && chart.bounds.width > 0.
                && chart.bounds.height > 0.,
            "invalid native chart dimensions"
        );
        chart.bounds.x = 0.;
        chart.bounds.y = 0.;
        let m = span.transform;
        let element = if m[..4] == [1., 0., 0., 1.] {
            chart.bounds.x = m[4];
            chart.bounds.y = m[5];
            Element::Chart(Box::new(crate::pptx::chart::refreshed(&chart)?))
        } else {
            let chart = crate::pptx::chart::refreshed(&chart)?;
            crate::geometry::transforms::apply(vec![Element::Chart(Box::new(chart))], m)
        };
        used[span.start..end].fill(true);
        let ids = (span.start..end).collect::<Vec<_>>();
        native.insert(
            span.start,
            (vec![element], decorations::decoration(capture, page, &ids)),
        );
    }
    Ok(())
}
