//! Stretched picture fills, cropping, masks, and rotation.
use super::*;

pub(super) fn picture(
    ctx: &mut Context<'_>,
    node: Node<'_, '_>,
    fill: Node<'_, '_>,
    geometry: Option<Node<'_, '_>>,
    bounds: Rect,
    source_part: Option<&str>,
    transform: Option<Node<'_, '_>>,
) -> Result<Element> {
    ensure!(
        child(fill, "tile").is_none() && child(fill, "stretch").is_some(),
        "tiled pictures are unsupported"
    );
    stretched_picture(ctx, node, fill, geometry, bounds, source_part, transform)
}

// Picture chart markers use one stretched image even when their blipFill
// contains tile settings. Ordinary shape and picture fills validate that mode
// in `picture` before reaching this shared crop/effect implementation.
pub(super) fn stretched_picture(
    ctx: &mut Context<'_>,
    node: Node<'_, '_>,
    fill: Node<'_, '_>,
    geometry: Option<Node<'_, '_>>,
    bounds: Rect,
    source_part: Option<&str>,
    transform: Option<Node<'_, '_>>,
) -> Result<Element> {
    let offsets = |n| {
        [
            percent(n, "l", 0.),
            percent(n, "t", 0.),
            percent(n, "r", 0.),
            percent(n, "b", 0.),
        ]
    };
    let [fl, ft, fr, fb] = child(fill, "stretch")
        .and_then(|n| child(n, "fillRect"))
        .map_or([0.; 4], offsets);
    ensure!(
        1. - fl - fr > 0. && 1. - ft - fb > 0.,
        "picture fill rectangle has no visible area"
    );
    let blip = child(fill, "blip").context("picture has no image reference")?;
    let (mut extension, mut bytes, svg) = ctx.image_from(blip, source_part)?;
    picture_effects::apply(ctx, blip, &mut extension, &mut bytes, svg.as_deref())?;
    let crop = child(fill, "srcRect");
    let [l, t, r, b] = crop.map_or([0.; 4], |n| {
        [
            percent(n, "l", 0.),
            percent(n, "t", 0.),
            percent(n, "r", 0.),
            percent(n, "b", 0.),
        ]
    });
    ensure!(
        1. - l - r > 0. && 1. - t - b > 0.,
        "picture crop has no visible area"
    );
    let shapes = geometry::shapes(
        geometry,
        bounds,
        Some(Brush::Solid {
            color: [0, 0, 0, 255],
        }),
        None,
    )?;
    let mut mask: Vec<_> = shapes
        .into_iter()
        .filter_map(|s| match s {
            Element::Shape(s) if s.fill.is_some() => Some(s.commands),
            _ => None,
        })
        .flatten()
        .collect();
    let rotation = transform
        .filter(|_| !boolean(fill, "rotWithShape", true))
        .map_or(0., |t| {
            let reflection = boolean(t, "flipH", false) != boolean(t, "flipV", false);
            number(t, "rot", 0.) / 60_000. * if reflection { -1. } else { 1. }
        });
    let mut paint_bounds = bounds;
    if rotation.abs() > 1e-8 {
        let (sin, cos) = rotation.to_radians().sin_cos();
        paint_bounds.width = bounds.width * cos.abs() + bounds.height * sin.abs();
        paint_bounds.height = bounds.width * sin.abs() + bounds.height * cos.abs();
        paint_bounds.x += (bounds.width - paint_bounds.width) / 2.;
        paint_bounds.y += (bounds.height - paint_bounds.height) / 2.;
        let rotate = |p: &mut [f64; 2]| {
            let (x, y) = (p[0] - bounds.width / 2., p[1] - bounds.height / 2.);
            *p = [
                cos * x - sin * y + paint_bounds.width / 2.,
                sin * x + cos * y + paint_bounds.height / 2.,
            ];
        };
        for command in &mut mask {
            match command {
                PathCommand::Move(p) | PathCommand::Line(p) => rotate(p),
                PathCommand::Cubic(points) => points.iter_mut().for_each(rotate),
                PathCommand::Close => {}
            }
        }
    }
    let width = paint_bounds.width * (1. - fl - fr) / (1. - l - r);
    let height = paint_bounds.height * (1. - ft - fb) / (1. - t - b);
    let full = Rect {
        x: paint_bounds.x + fl * paint_bounds.width - l * width,
        y: paint_bounds.y + ft * paint_bounds.height - t * height,
        width,
        height,
    };
    let rectangular = rectangle_path(&mask, paint_bounds.width, paint_bounds.height);
    // Source cropping is stretched into fillRect, so neither the cropped
    // source pixels nor the picture geometry may paint into its margins.
    if [fl, ft, fr, fb].iter().any(|v| *v > 0.) {
        let (left, top) = (
            fl.max(0.) * paint_bounds.width,
            ft.max(0.) * paint_bounds.height,
        );
        let (right, bottom) = (
            (1. - fr.max(0.)) * paint_bounds.width,
            (1. - fb.max(0.)) * paint_bounds.height,
        );
        if rectangular {
            mask = vec![
                PathCommand::Move([left, top]),
                PathCommand::Line([right, top]),
                PathCommand::Line([right, bottom]),
                PathCommand::Line([left, bottom]),
                PathCommand::Close,
            ];
        } else {
            use crate::geometry::paths;
            let path = paths::shape_path(&VectorShape {
                bounds: paint_bounds,
                commands: mask,
                fill: None,
                stroke: None,
            })
            .context("empty picture mask")?;
            let crop = vec![vec![
                [left, top],
                [right, top],
                [right, bottom],
                [left, bottom],
            ]];
            let clipped = paths::intersect(&paths::contours(&path), &crop);
            mask = paths::clip_commands(
                &clipped,
                Rect {
                    x: 0.,
                    y: 0.,
                    ..paint_bounds
                },
            )
            .unwrap_or_default();
        }
    }
    let clip = if crop.is_some() || [fl, ft, fr, fb].iter().any(|v| *v != 0.) || !rectangular {
        let offset = |p: &mut [f64; 2]| {
            p[0] += paint_bounds.x - full.x;
            p[1] += paint_bounds.y - full.y;
        };
        for command in &mut mask {
            match command {
                PathCommand::Move(p) | PathCommand::Line(p) => offset(p),
                PathCommand::Cubic(points) => points.iter_mut().for_each(offset),
                PathCommand::Close => {}
            }
        }
        Some(mask)
    } else {
        None
    };
    let alt = descendant(node, "cNvPr")
        .and_then(|n| n.attribute("descr"))
        .map(str::to_owned);
    let picture = Element::Picture {
        bounds: full,
        clip,
        extension,
        alt,
        svg,
        bytes,
    };
    if rotation.abs() > 1e-8 {
        // The shape still rotates its mask and border. Counter-rotate only
        // the picture, whose stretch frame is the rotated shape's bounding box.
        Ok(Element::Group(ObjectGroup {
            bounds,
            content_bounds: bounds,
            rotation: -rotation,
            opacity: 1.,
            effect: None,
            flip_x: false,
            flip_y: false,
            elements: vec![picture],
        }))
    } else {
        Ok(picture)
    }
}

pub(super) fn rectangle_path(commands: &[PathCommand], width: f64, height: f64) -> bool {
    let [
        PathCommand::Move(a),
        PathCommand::Line(b),
        PathCommand::Line(c),
        PathCommand::Line(d),
        PathCommand::Close,
    ] = commands
    else {
        return false;
    };
    let points = [a, b, c, d];
    let near = |a: f64, b: f64| (a - b).abs() < 0.001;
    [[0., 0.], [width, 0.], [width, height], [0., height]]
        .iter()
        .all(|corner| {
            points
                .iter()
                .any(|p| near(p[0], corner[0]) && near(p[1], corner[1]))
        })
        && (0..4).all(|i| {
            near(points[i][0], points[(i + 1) % 4][0]) || near(points[i][1], points[(i + 1) % 4][1])
        })
}
