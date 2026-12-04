use super::{Asset, Chart, Result, Writer, number, quote};

impl Writer {
    pub(super) fn chart(&mut self, chart: &Chart) -> Result<String> {
        let mut transport = chart.clone();
        // The native chart is authoritative. Its display list is regenerated
        // when importing the metadata, so binary preview assets need no JSON copy.
        transport.preview.clear();
        transport.bounds.x = 0.;
        transport.bounds.y = 0.;
        let path = format!("{}/chart-{:03}.json", self.directory, self.assets.len() + 1);
        self.assets.push(Asset {
            path: path.clone(),
            bytes: serde_json::to_vec_pretty(&transport)?,
        });
        let display = crate::pptx::chart::refreshed(chart)?;
        let body = display
            .preview
            .iter()
            .map(|e| self.element(e, [chart.bounds.x, chart.bounds.y]))
            .collect::<Result<Vec<_>>>()?
            .join("");
        Ok(format!(
            "#block(width: {}pt, height: {}pt, breakable: false)[\n#metadata((typptx: \"chart-start\", payload: read({})))\n{body}#metadata((typptx: \"chart-end\"))\n]",
            number(chart.bounds.width),
            number(chart.bounds.height),
            quote(&self.asset_reference(&path))
        ))
    }
}
