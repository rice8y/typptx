use super::{PathCommand, Rect, Result, number};
use base64::Engine as _;

pub(super) fn rectangle(commands: &[PathCommand]) -> Option<[f64; 4]> {
    let [
        PathCommand::Move(a),
        PathCommand::Line(b),
        PathCommand::Line(c),
        PathCommand::Line(d),
        PathCommand::Close,
    ] = commands
    else {
        return None;
    };
    let points = [a, b, c, d];
    let l = points.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let t = points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let r = points
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let b = points
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let near = |x: f64, y: f64| (x - y).abs() < 1e-6;
    let corners = [[l, t], [r, t], [r, b], [l, b]];
    (r > l
        && b > t
        && corners
            .iter()
            .all(|c| points.iter().any(|p| near(c[0], p[0]) && near(c[1], p[1])))
        && (0..4).all(|i| {
            near(points[i][0], points[(i + 1) % 4][0]) || near(points[i][1], points[(i + 1) % 4][1])
        }))
    .then_some([l, t, r, b])
}

// Keep the original asset alongside this vector mask; no rasterization is
// needed for arbitrary DrawingML image geometry or source cropping.
pub(super) fn masked_svg(
    bounds: Rect,
    commands: &[PathCommand],
    extension: &str,
    bytes: &[u8],
) -> Result<String> {
    let mime = match extension {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "gif" => "image/gif",
        "webp" => "image/webp",
        other => anyhow::bail!("unsupported masked image format: {other}"),
    };
    let mut path = String::new();
    for command in commands {
        path.push_str(&match command {
            PathCommand::Move(p) => format!("M{} {} ", number(p[0]), number(p[1])),
            PathCommand::Line(p) => format!("L{} {} ", number(p[0]), number(p[1])),
            PathCommand::Cubic(p) => format!(
                "C{} {} {} {} {} {} ",
                number(p[0][0]),
                number(p[0][1]),
                number(p[1][0]),
                number(p[1][1]),
                number(p[2][0]),
                number(p[2][1])
            ),
            PathCommand::Close => "Z ".into(),
        });
    }
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let w = number(bounds.width);
    let h = number(bounds.height);
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><clipPath id="mask"><path d="{path}"/></clipPath></defs><image width="{w}" height="{h}" preserveAspectRatio="none" clip-path="url(#mask)" xlink:href="data:{mime};base64,{data}"/></svg>"#
    ))
}
