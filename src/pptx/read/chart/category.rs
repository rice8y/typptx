//! A multi-level category cache stores leaves first, then their ancestors.
//! Sparse ancestor points start a group that ends at the next point's index.
use super::*;

pub(super) struct Hierarchy {
    levels: Vec<BTreeMap<usize, String>>,
    count: usize,
    flat: Vec<String>,
}

impl Hierarchy {
    pub fn read(source: Option<Node<'_, '_>>, fallback_count: usize) -> Result<Option<Self>> {
        let Some(reference) = source.and_then(|n| child(n, "multiLvlStrRef")) else {
            return Ok(None);
        };
        let cache = child(reference, "multiLvlStrCache")
            .context("multi-level categories have no cached labels")?;
        let declared = child(cache, "ptCount").map(|n| number(n, "val", f64::NAN));
        ensure!(
            declared.is_none_or(|n| (0. ..=100_000.).contains(&n) && n.fract() == 0.),
            "invalid/excessive multi-level category count"
        );
        let mut count = declared.map_or(fallback_count, |n| n as usize);
        let mut levels = Vec::new();
        let mut total = 0;
        for level in children(cache, "lvl") {
            ensure!(levels.len() < 64, "excessive category hierarchy depth");
            let mut points = BTreeMap::new();
            for p in children(level, "pt") {
                total += 1;
                ensure!(total <= 100_000, "excessive category hierarchy points");
                let index = number(p, "idx", f64::NAN);
                ensure!(
                    (0. ..100_000.).contains(&index) && index.fract() == 0.,
                    "invalid/excessive category hierarchy index"
                );
                let index = index as usize;
                let value = child(p, "v").context("category hierarchy point has no value")?;
                let value = content::xstring(value.text().unwrap_or(""));
                ensure!(
                    points.insert(index, value).is_none(),
                    "duplicate category hierarchy index"
                );
                count = count.max(index + 1);
            }
            levels.push(points);
        }
        ensure!(
            !levels.is_empty(),
            "multi-level categories have no cached levels"
        );
        // Flattening repeats ancestor text. Bound the expanded size as well as
        // the input point count so a short sparse cache cannot allocate gigabytes.
        let mut flat = Vec::with_capacity(count);
        let mut bytes = 0usize;
        for index in 0..count {
            let parts: Vec<_> = levels
                .iter()
                .enumerate()
                .rev()
                .filter_map(|(level, points)| {
                    if level == 0 {
                        points.get(&index)
                    } else {
                        points.range(..=index).next_back().map(|(_, s)| s)
                    }
                })
                .filter(|s| !s.is_empty())
                .map(String::as_str)
                .collect();
            bytes = bytes.saturating_add(parts.iter().map(|s| s.len() + 1).sum::<usize>());
            ensure!(
                bytes <= 16 * 1024 * 1024,
                "excessive expanded category labels"
            );
            flat.push(parts.join(" "));
        }
        Ok(Some(Self {
            levels,
            count,
            flat,
        }))
    }

    /// Non-axis consumers (data labels, pie legends, radar labels) need a
    /// complete category name even though they have no place for tier guides.
    pub fn flattened(&self, index: usize) -> &str {
        self.flat.get(index).map(String::as_str).unwrap_or("")
    }

    fn tiers(&self, axis: Node<'_, '_>, count: usize) -> Vec<Vec<Span<'_>>> {
        let count = count.min(self.count);
        if flag(axis, "noMultiLvlLbl", false) {
            return vec![
                (0..count)
                    .map(|i| Span {
                        start: i,
                        end: i + 1,
                        text: self.flattened(i).into(),
                    })
                    .collect(),
            ];
        }
        self.levels
            .iter()
            .enumerate()
            .map(|(level, points)| {
                let entries: Vec<_> = points.range(..count).collect();
                entries
                    .iter()
                    .enumerate()
                    .map(|(i, &(start, text))| Span {
                        start: *start,
                        end: if level == 0 {
                            start + 1
                        } else {
                            entries.get(i + 1).map_or(count, |(index, _)| **index)
                        },
                        text: text.as_str().into(),
                    })
                    .collect()
            })
            .collect()
    }

    fn sizes(tiers: &[Vec<Span<'_>>], size: f64, horizontal: bool) -> Vec<f64> {
        tiers
            .iter()
            .map(|tier| {
                if horizontal {
                    tier.iter()
                        .map(|p| text_width(&p.text, size))
                        .fold(size, f64::max)
                        + 8.
                } else {
                    size * 1.2
                        * tier
                            .iter()
                            .map(|p| p.text.lines().count())
                            .max()
                            .unwrap_or(1)
                            .max(1) as f64
                        + 4.
                }
            })
            .collect()
    }

    pub fn extent(&self, axis: Node<'_, '_>, size: f64, horizontal: bool) -> f64 {
        Self::sizes(&self.tiers(axis, self.count), size, horizontal)
            .iter()
            .sum::<f64>()
            + offset(axis, size)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        ctx: &Context<'_>,
        out: &mut Vec<Element>,
        axis: Node<'_, '_>,
        area: Rect,
        count: usize,
        coordinate: impl Fn(f64) -> f64,
        horizontal: bool,
        style: &TextStyle,
    ) -> Result<()> {
        let side = side(axis, horizontal);
        let negative = matches!(side, "l" | "t");
        let direction = if negative { -1. } else { 1. };
        let origin = match side {
            "l" => area.x,
            "r" => area.right(),
            "t" => area.y,
            _ => area.bottom(),
        };
        let (low, high) = if horizontal {
            (area.y, area.bottom())
        } else {
            (area.x, area.right())
        };
        let along = |start: usize, end: usize| {
            let a = coordinate(start as f64 + 0.5).clamp(low, high);
            let b = coordinate(end as f64 + 0.5).clamp(low, high);
            [a.min(b), a.max(b)]
        };
        let point = |along: f64, away: f64| {
            let across = origin + direction * away;
            if horizontal {
                [across, along]
            } else {
                [along, across]
            }
        };
        let stroke = child(axis, "spPr")
            .and_then(|n| child(n, "ln"))
            .map_or_else(
                || Some(default_grid_stroke()),
                |n| ctx.theme.stroke(n, None),
            );
        let skip = value(axis, "tickLblSkip", 1.);
        ensure!(
            (1. ..=100_000.).contains(&skip) && skip.fract() == 0.,
            "invalid category label interval"
        );
        let skip = skip as usize;
        let tiers = self.tiers(axis, count);
        let sizes = Self::sizes(&tiers, style.size, horizontal);
        let gap = offset(axis, style.size);
        let mut distance = gap;
        for (level, (tier, &size)) in tiers.iter().zip(&sizes).enumerate() {
            for span in tier {
                if level == 0 && span.start % skip != 0 {
                    continue;
                }
                // An on-tick category axis puts its endpoint marks on the plot
                // edge. Keep the whole leaf cell so its label stays centered
                // on that mark; only ancestor spans and guides are clipped.
                let [a, b] = if level == 0 {
                    let a = coordinate(span.start as f64 + 0.5);
                    let b = coordinate(span.end as f64 + 0.5);
                    [a.min(b), a.max(b)]
                } else {
                    along(span.start, span.end)
                };
                if b <= a {
                    continue;
                }
                let at = origin + direction * distance;
                let text_height = style.size * 1.2 * span.text.lines().count().max(1) as f64;
                let bounds = if horizontal {
                    Rect {
                        x: if negative { at - size } else { at },
                        y: (a + b - text_height) / 2.,
                        width: size - 4.,
                        height: text_height + 2.,
                    }
                } else {
                    Rect {
                        x: a,
                        y: if negative { at - size } else { at },
                        width: b - a,
                        height: size,
                    }
                };
                label(
                    out,
                    &ctx.source,
                    bounds,
                    &span.text,
                    style,
                    if horizontal && level == 0 {
                        if negative { "r" } else { "l" }
                    } else {
                        "ctr"
                    },
                );
            }
            // Each ancestor brackets its child span. Explicit blank or equal
            // labels still carry boundaries; they are not merged by text.
            if level > 0
                && let Some(stroke) = &stroke
            {
                let previous = sizes[level - 1];
                // Text is top/left anchored inside each cell, including on
                // the top/left axes. Put the divider in the unused padding
                // between cells, not across the next label's first glyphs.
                let edge = distance + if negative { 2. } else { -2. };
                let mut boundaries = std::collections::BTreeSet::new();
                for span in tier {
                    let [a, b] = along(span.start, span.end);
                    if b <= a {
                        continue;
                    }
                    polyline(
                        out,
                        vec![point(a, edge), point(b, edge)],
                        None,
                        Some(stroke.clone()),
                        false,
                    );
                    boundaries.insert(span.start);
                    boundaries.insert(span.end);
                }
                for index in boundaries {
                    let a = coordinate(index as f64 + 0.5);
                    // A clipped outer cell ends at the endpoint label's
                    // center. Drawing its stem there would strike the text.
                    if !(low..=high).contains(&a) {
                        continue;
                    }
                    polyline(
                        out,
                        vec![point(a, (edge - previous).max(0.)), point(a, edge)],
                        None,
                        Some(stroke.clone()),
                        false,
                    );
                }
            }
            distance += size;
        }
        Ok(())
    }
}

struct Span<'a> {
    start: usize,
    end: usize,
    text: std::borrow::Cow<'a, str>,
}

pub(super) fn side(axis: Node<'_, '_>, horizontal: bool) -> &'static str {
    match (horizontal, val(axis, "tickLblPos", "nextTo")) {
        (true, "high") => "r",
        (true, "low") => "l",
        (false, "high") => "t",
        (false, "low") => "b",
        (true, _) if val(axis, "axPos", "l") == "r" => "r",
        (false, _) if val(axis, "axPos", "b") == "t" => "t",
        (true, _) => "l",
        _ => "b",
    }
}

fn offset(axis: Node<'_, '_>, size: f64) -> f64 {
    size * chart_percent(axis, "lblOffset", 100.).clamp(0., 1000.) / 100.
}

fn text_width(text: &str, size: f64) -> f64 {
    text.lines()
        .map(|line| {
            line.chars()
                .map(|c| if c.is_ascii() { 0.6 } else { 1. })
                .sum::<f64>()
                * size
        })
        .fold(0., f64::max)
}
