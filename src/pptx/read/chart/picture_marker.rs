//! Office picture markers use the image's physical size, not c:size. Keep one
//! editable picture per data point and reuse the ordinary crop/effect pipeline.
use super::*;
use typst::{
    foundations::Bytes,
    visualize::{ExchangeFormat, RasterImage},
};

#[derive(Default)]
pub(super) struct Markers {
    series: Option<Template>,
    points: BTreeMap<usize, Option<Template>>,
}

struct Template {
    bounds: Rect,
    elements: Vec<Element>,
}

impl Markers {
    pub fn read(ctx: &mut Context<'_>, series: Node<'_, '_>) -> Self {
        let inherited = child(series, "marker");
        let mut markers = Self {
            series: prepare(ctx, None, inherited),
            ..Self::default()
        };
        for point in children(series, "dPt") {
            let index = value(point, "idx", f64::NAN);
            if let Some(local) = child(point, "marker")
                && (0. ..100_000.).contains(&index)
                && index.fract() == 0.
            {
                markers
                    .points
                    .insert(index as usize, prepare(ctx, Some(local), inherited));
            }
        }
        markers
    }

    /// None selects the series marker for its legend key, without a point
    /// override. A failed or deliberately hidden picture is still handled.
    pub fn draw(
        &self,
        out: &mut Vec<Element>,
        index: Option<usize>,
        at: [f64; 2],
        limit: Option<f64>,
    ) -> bool {
        let marker = index
            .and_then(|i| self.points.get(&i))
            .unwrap_or(&self.series);
        let Some(marker) = marker else {
            return false;
        };
        if !marker.elements.is_empty() {
            let scale = limit.map_or(1., |max| {
                max / marker.bounds.width.max(marker.bounds.height)
            });
            let (width, height) = (marker.bounds.width * scale, marker.bounds.height * scale);
            out.push(Element::Group(ObjectGroup {
                bounds: Rect {
                    x: at[0] - width / 2.,
                    y: at[1] - height / 2.,
                    width,
                    height,
                },
                content_bounds: marker.bounds,
                rotation: 0.,
                opacity: 1.,
                effect: None,
                flip_x: false,
                flip_y: false,
                elements: marker.elements.clone(),
            }));
        }
        true
    }
}

fn prepare(
    ctx: &mut Context<'_>,
    local: Option<Node<'_, '_>>,
    inherited: Option<Node<'_, '_>>,
) -> Option<Template> {
    let symbol = local
        .and_then(|n| child(n, "symbol"))
        .or_else(|| inherited.and_then(|n| child(n, "symbol")))
        .and_then(|n| n.attribute("val"));
    if symbol != Some("picture") {
        return None;
    }
    let mut template = Template {
        bounds: Rect {
            x: 0.,
            y: 0.,
            width: 1.,
            height: 1.,
        },
        elements: Vec::new(),
    };
    let result = (|| -> Result<()> {
        let props = local.and_then(|n| child(n, "spPr"));
        let inherited_props = inherited.and_then(|n| child(n, "spPr"));
        let fill = props
            .and_then(super::super::inheritance::fill)
            .or_else(|| inherited_props.and_then(super::super::inheritance::fill))
            .context("picture marker has no image fill")?;
        if fill.tag_name().name() == "noFill" {
            return Ok(());
        }
        ensure!(
            fill.tag_name().name() == "blipFill",
            "picture marker has no image fill"
        );
        let blip = child(fill, "blip").context("picture marker has no image reference")?;
        let id = rel_id(blip, "embed")
            .or_else(|| rel_id(blip, "link"))
            .context("picture marker has no image relationship")?;
        let relationship = ctx
            .rels
            .get(id)
            .context("picture marker image relationship is missing")?;
        ensure!(
            relationship.is_type("image"),
            "invalid picture marker image relationship"
        );
        let (extension, bytes, svg) = ctx.image(blip)?;
        let [width, height] = intrinsic_size(&extension, bytes, svg.as_deref())?;
        template.bounds.width = width;
        template.bounds.height = height;
        let owner = local.or(inherited).unwrap();
        template.elements.push(super::super::stretched_picture(
            ctx,
            owner,
            fill,
            None,
            template.bounds,
            None,
            None,
        )?);
        let line = props
            .and_then(|p| child(p, "ln"))
            .or_else(|| inherited_props.and_then(|p| child(p, "ln")))
            .and_then(|n| ctx.theme.stroke(n, None));
        rectangle(&mut template.elements, template.bounds, None, line);
        Ok(())
    })();
    if let Err(error) = result {
        template.elements.clear();
        ctx.issue(
            "unsupported_pptx_chart",
            format!("Picture chart marker: {error:#}"),
        );
    }
    Some(template)
}

fn intrinsic_size(extension: &str, bytes: Vec<u8>, svg: Option<&str>) -> Result<[f64; 2]> {
    let format = match extension {
        "png" => Some(ExchangeFormat::Png),
        "jpg" | "jpeg" => Some(ExchangeFormat::Jpg),
        "gif" => Some(ExchangeFormat::Gif),
        "webp" => Some(ExchangeFormat::Webp),
        _ => None,
    };
    let size = if let Some(svg) = svg {
        // SVG extension content takes precedence over its PNG preview. SVG
        // lengths use 96 CSS pixels per inch, including absolute-unit roots.
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default())?;
        [
            tree.size().width() as f64 * 0.75,
            tree.size().height() as f64 * 0.75,
        ]
    } else if let Some(format) = format {
        let raster =
            RasterImage::plain(Bytes::new(bytes), format).map_err(|e| anyhow::anyhow!("{e}"))?;
        let scale = 72. / raster.dpi().unwrap_or(72.);
        [
            raster.width() as f64 * scale,
            raster.height() as f64 * scale,
        ]
    } else {
        anyhow::bail!("picture marker has no intrinsic dimensions");
    };
    ensure!(
        size.iter()
            .all(|v| v.is_finite() && (0. ..=1_000_000.).contains(v) && *v > 0.),
        "invalid picture marker dimensions"
    );
    Ok(size)
}
