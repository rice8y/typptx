//! Compiler metadata markers for native objects and resolved text styles.
use super::{
    Capture, ChartSpan, Content, FrameGeometry, FrameState, Location, NodePage, Point, TextState,
    Transform, Value,
};

fn metadata_number(value: &typst::foundations::Dict, key: &str) -> f64 {
    match value.get(key) {
        Ok(Value::Float(value)) => *value,
        _ => 0.,
    }
}

impl Capture {
    pub(super) fn capture_metadata(
        &mut self,
        content: &Content,
        position: Point,
        state: &FrameState<'_>,
    ) -> bool {
        if content.elem().name() != "metadata" {
            return false;
        }
        let Ok(Value::Dict(value)) = content.field_by_name("value") else {
            return false;
        };
        let FrameState {
            page,
            depth,
            transform,
            bounds,
            geometry,
        } = *state;
        let global = position.transform(transform);
        let xy = (global.x.to_pt(), global.y.to_pt());
        if let Ok(Value::Str(kind)) = value.get("typptx") {
            if kind.as_str() == "chart-start" {
                let payload = match value.get("payload") {
                    Ok(Value::Str(s)) => s.to_string(),
                    _ => String::new(),
                };
                self.chart_stack.push(self.charts.len());
                self.charts.push(ChartSpan {
                    page,
                    start: self.pages[page].len(),
                    end: None,
                    payload,
                    transform: [
                        transform.sx.get(),
                        transform.ky.get(),
                        transform.kx.get(),
                        transform.sy.get(),
                        xy.0,
                        xy.1,
                    ],
                });
                return true;
            }
            if kind.as_str() == "chart-end" {
                if let Some(index) = self.chart_stack.pop()
                    && self.charts[index].page == page
                {
                    self.charts[index].end = Some(self.pages[page].len());
                }
                return true;
            }
        }
        if let Ok(source) = value.get("typptx-table-region")
            && let Ok(location) = source.clone().cast::<Location>()
            && let (Ok(Value::Float(width)), Ok(Value::Float(height))) =
                (value.get("width"), value.get("height"))
        {
            if let Some(&idx) = self.nodes_by_location.get(&location) {
                let region = FrameGeometry {
                    size: (*width, *height),
                    transform: transform.pre_concat(Transform::translate(position.x, position.y)),
                };
                let rect = region.bounds(Transform::identity());
                let np = self.nodes[idx]
                    .pages
                    .entry(page)
                    .or_insert_with(|| NodePage::new(geometry, bounds, xy));
                np.layout = Some((depth, rect));
                np.layout_frames = vec![region];
                np.exact_table_region = true;
            }
            return true;
        }
        if let Ok(Value::Bool(kerning)) = value.get("typptx-kerning") {
            self.text_styles.push(TextState {
                location: content.location().unwrap(),
                kerning: *kerning,
                tracking: metadata_number(&value, "typptx-tracking"),
                size: metadata_number(&value, "typptx-text-size"),
                baseline: metadata_number(&value, "typptx-text-baseline"),
            });
            return true;
        }
        if matches!(value.get("typptx-hspace"), Ok(Value::Bool(true))) {
            self.horizontal_spaces[page].push((self.pages[page].len(), self.stack.last().copied()));
            return true;
        }
        if matches!(value.get("typptx-linebreak"), Ok(Value::Bool(true))) {
            self.line_breaks[page].push((self.pages[page].len(), self.stack.last().copied()));
            return true;
        }
        if let Ok(source) = value.get("typptx-source")
            && let Ok(location) = source.clone().cast::<Location>()
            && let Ok(Value::Str(alignment)) = value.get("alignment")
        {
            self.paragraph_alignment
                .insert(location, alignment.to_string());
            if let Ok(Value::Bool(rtl)) = value.get("rtl") {
                self.paragraph_rtl.insert(location, *rtl);
            }
            if let Ok(Value::Content(resolved)) = value.get("resolved") {
                self.resolved.insert(location, resolved.clone());
            }
            if let Ok(Value::Content(equation)) = value.get("equation") {
                self.equations.insert(location, equation.clone());
            }
            return true;
        }

        false
    }
}
