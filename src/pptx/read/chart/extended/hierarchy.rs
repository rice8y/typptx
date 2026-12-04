use super::{
    BTreeMap, Brush, Context, Data, Element, Rect, Result, TextStyle, child, ensure, label,
    line_style, palette, polyline, rectangle,
};

#[derive(Default)]
struct Branch {
    name: String,
    value: f64,
    index: usize,
    children: Vec<Branch>,
    positions: BTreeMap<String, usize>,
}
impl Branch {
    fn insert(&mut self, path: &[String], index: usize, value: f64) {
        self.value += value;
        if let Some((name, rest)) = path.split_first() {
            let pos = if let Some(pos) = self.positions.get(name) {
                *pos
            } else {
                let pos = self.children.len();
                self.children.push(Branch {
                    name: name.clone(),
                    index,
                    ..Default::default()
                });
                self.positions.insert(name.clone(), pos);
                pos
            };
            self.children[pos].insert(rest, index, value);
        }
    }
    fn depth(&self) -> usize {
        1 + self.children.iter().map(Self::depth).max().unwrap_or(0)
    }
}

pub(super) fn draw(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    series: &[Data<'_>],
    area: Rect,
    base: &TextStyle,
    sunburst: bool,
) -> Result<()> {
    ensure!(series.len() == 1, "hierarchical charts require one series");
    let s = &series[0];
    ensure!(
        !s.categories.is_empty(),
        "hierarchical chart has no category levels"
    );
    let mut root = Branch::default();
    for (i, v) in s.values.iter().enumerate() {
        if let Some(v) = v {
            ensure!(*v >= 0., "hierarchical chart contains a negative weight");
            if *v == 0. {
                continue;
            }
            let path: Vec<_> = s
                .categories
                .iter()
                .filter_map(|l| l.get(i))
                .filter(|n| !n.is_empty())
                .cloned()
                .collect();
            ensure!(
                !path.is_empty(),
                "hierarchical chart has an unlabelled positive weight"
            );
            root.insert(&path, i, *v);
        }
    }
    ensure!(
        root.value > 0. && root.value.is_finite(),
        "hierarchical chart requires a positive finite total"
    );
    if sunburst {
        let center = [area.x + area.width / 2., area.y + area.height / 2.];
        let radius = area.width.min(area.height) / 2.;
        let levels = root.depth() - 1;
        rings(
            ctx,
            out,
            s,
            &root.children,
            center,
            [0., std::f64::consts::TAU],
            radius / levels as f64,
            0,
            None,
            base,
        )?;
    } else {
        tiles(ctx, out, s, &root.children, area, None, base)?;
    }
    Ok(())
}
fn shade(paint: Brush, level: usize) -> Brush {
    match paint {
        Brush::Solid { mut color } => {
            let f = (level as f64 * 0.12).min(0.55);
            for c in &mut color[..3] {
                *c = (*c as f64 * (1. - f) + 255. * f).round() as u8;
            }
            Brush::Solid { color }
        }
        p => p,
    }
}
#[allow(clippy::too_many_arguments)]
fn rings(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    s: &Data<'_>,
    nodes: &[Branch],
    center: [f64; 2],
    span: [f64; 2],
    step: f64,
    level: usize,
    color: Option<Brush>,
    base: &TextStyle,
) -> Result<()> {
    let total = nodes.iter().map(|n| n.value).sum::<f64>();
    let mut start = span[0];
    for (i, n) in nodes.iter().enumerate() {
        let sweep = (span[1] - span[0]) * n.value / total;
        let paint = color.clone().unwrap_or_else(|| palette(ctx, i));
        let inner = level as f64 * step;
        let outer = inner + step;
        let count = (sweep * outer / 4.).ceil().clamp(2., 1024.) as usize;
        let mut pts = Vec::new();
        for j in 0..=count {
            let a = start + sweep * j as f64 / count as f64 - std::f64::consts::FRAC_PI_2;
            pts.push([center[0] + outer * a.cos(), center[1] + outer * a.sin()]);
        }
        for j in (0..=count).rev() {
            let a = start + sweep * j as f64 / count as f64 - std::f64::consts::FRAC_PI_2;
            pts.push([center[0] + inner * a.cos(), center[1] + inner * a.sin()]);
        }
        polyline(
            out,
            pts,
            Some(s.paint(ctx, n.index, shade(paint.clone(), level))),
            Some(line_style(Brush::Solid { color: [255; 4] }, 0.5)),
            true,
        );
        let a = start + sweep / 2. - std::f64::consts::FRAC_PI_2;
        let r = (inner + outer) / 2.;
        if sweep * r > base.size * 2. && step > base.size * 1.2 {
            label(
                out,
                &ctx.source,
                Rect {
                    x: center[0] + r * a.cos() - step / 2.,
                    y: center[1] + r * a.sin() - base.size / 2.,
                    width: step,
                    height: base.size * 2.,
                },
                &n.name,
                base,
                "ctr",
            );
        }
        if !n.children.is_empty() {
            rings(
                ctx,
                out,
                s,
                &n.children,
                center,
                [start, start + sweep],
                step,
                level + 1,
                Some(paint),
                base,
            )?;
        }
        start += sweep;
    }
    Ok(())
}
fn worst(row: &[(&Branch, f64)], side: f64) -> f64 {
    let sum = row.iter().map(|(_, a)| a).sum::<f64>();
    let min = row.iter().map(|(_, a)| *a).fold(f64::INFINITY, f64::min);
    let max = row.iter().map(|(_, a)| *a).fold(0., f64::max);
    (side * side * max / (sum * sum)).max(sum * sum / (side * side * min))
}
fn squarify(nodes: &[Branch], mut area: Rect) -> Vec<(&Branch, Rect)> {
    let sum = nodes.iter().map(|n| n.value).sum::<f64>();
    let mut entries: Vec<_> = nodes
        .iter()
        .map(|n| (n, n.value / sum * area.width * area.height))
        .collect();
    entries.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = Vec::new();
    let mut cursor = 0;
    while cursor < entries.len() {
        let begin = cursor;
        cursor += 1;
        let side = area.width.min(area.height);
        while cursor < entries.len()
            && worst(&entries[begin..=cursor], side) <= worst(&entries[begin..cursor], side)
        {
            cursor += 1;
        }
        let row = &entries[begin..cursor];
        let total = row.iter().map(|(_, a)| a).sum::<f64>();
        let thickness = total / side;
        let horizontal = area.width >= area.height;
        let mut offset = 0.;
        for (n, a) in row {
            let length = a / thickness;
            let r = if horizontal {
                Rect {
                    x: area.x,
                    y: area.y + offset,
                    width: thickness,
                    height: length,
                }
            } else {
                Rect {
                    x: area.x + offset,
                    y: area.y,
                    width: length,
                    height: thickness,
                }
            };
            out.push((*n, r));
            offset += length;
        }
        if horizontal {
            area.x += thickness;
            area.width = (area.width - thickness).max(0.);
        } else {
            area.y += thickness;
            area.height = (area.height - thickness).max(0.);
        }
    }
    out
}
fn tiles(
    ctx: &mut Context<'_>,
    out: &mut Vec<Element>,
    s: &Data<'_>,
    nodes: &[Branch],
    area: Rect,
    color: Option<Brush>,
    base: &TextStyle,
) -> Result<()> {
    let mode = s
        .layout()
        .and_then(|n| child(n, "parentLabelLayout"))
        .and_then(|n| n.attribute("val"))
        .unwrap_or("banner");
    for (n, r) in squarify(nodes, area) {
        let paint = color.clone().unwrap_or_else(|| {
            palette(ctx, nodes.iter().position(|p| std::ptr::eq(p, n)).unwrap())
        });
        rectangle(
            out,
            r,
            Some(s.paint(ctx, n.index, paint.clone())),
            Some(line_style(Brush::Solid { color: [255; 4] }, 0.75)),
        );
        let has_children = !n.children.is_empty();
        let banner = has_children && mode == "banner";
        let h = if banner {
            (base.size + 5.).min(r.height)
        } else {
            0.
        };
        if has_children && r.width > 4. && r.height > h + 4. {
            tiles(
                ctx,
                out,
                s,
                &n.children,
                Rect {
                    x: r.x + 1.,
                    y: r.y + h + 1.,
                    width: r.width - 2.,
                    height: r.height - h - 2.,
                },
                Some(shade(paint, 1)),
                base,
            )?;
        }
        if (!has_children || mode != "none")
            && r.width > base.size * 2.
            && r.height > base.size * 1.3
        {
            let bounds = Rect {
                x: r.x + 3.,
                y: r.y + 2.,
                width: r.width - 6.,
                height: if banner { h } else { r.height - 4. },
            };
            label(out, &ctx.source, bounds, &n.name, base, "l");
        }
    }
    Ok(())
}
