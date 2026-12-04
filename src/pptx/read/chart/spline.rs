//! Interpolating cubic paths, with clipping performed on the curve itself.
//! OOXML records smoothing as a boolean, not as saved control points. A
//! centripetal Catmull-Rom spline handles duplicate/reversed XY coordinates
//! without dividing by an x difference or replacing curves with straight lines.
use super::{Element, PathCommand, Rect, Stroke, VectorShape};
type Point = [f64; 2];
type Cubic = [Point; 4];

pub(super) fn draw(out: &mut Vec<Element>, points: &[Point], stroke: Option<Stroke>, area: Rect) {
    if stroke.is_none() {
        return;
    }
    let mut points = points.to_vec();
    points.dedup_by(|a, b| distance(*a, *b) < 1e-10);
    for i in 0..points.len().saturating_sub(1) {
        let a = points[i];
        let b = points[i + 1];
        let before = i.checked_sub(1).map_or(sub(mul(a, 2.), b), |i| points[i]);
        let after = points.get(i + 2).copied().unwrap_or(sub(mul(b, 2.), a));
        let d0 = distance(before, a).sqrt().max(1e-8);
        let d1 = distance(a, b).sqrt().max(1e-8);
        let d2 = distance(b, after).sqrt().max(1e-8);
        let tangent = |p: Point, q: Point, r: Point, u: f64, v: f64| {
            add(
                mul(sub(q, p), v / (u * (u + v))),
                mul(sub(r, q), u / (v * (u + v))),
            )
        };
        let c = [
            a,
            add(a, mul(tangent(before, a, b, d0, d1), d1 / 3.)),
            sub(b, mul(tangent(a, b, after, d1, d2), d1 / 3.)),
            b,
        ];
        for c in clipped(c, area) {
            let bounds = Rect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: area.height,
            };
            let local = |p: Point| [p[0] - bounds.x, p[1] - bounds.y];
            out.push(Element::Shape(VectorShape {
                bounds,
                commands: vec![
                    PathCommand::Move(local(c[0])),
                    PathCommand::Cubic([local(c[1]), local(c[2]), local(c[3])]),
                ],
                fill: None,
                stroke: stroke.clone(),
            }));
        }
    }
}
fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: Point, s: f64) -> Point {
    [a[0] * s, a[1] * s]
}
fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn mix(a: Point, b: Point, t: f64) -> Point {
    add(mul(a, 1. - t), mul(b, t))
}
fn split(c: Cubic, t: f64) -> (Cubic, Cubic) {
    let a = mix(c[0], c[1], t);
    let b = mix(c[1], c[2], t);
    let d = mix(c[2], c[3], t);
    let e = mix(a, b, t);
    let f = mix(b, d, t);
    let p = mix(e, f, t);
    ([c[0], a, e, p], [p, f, d, c[3]])
}
fn at(c: Cubic, t: f64) -> Point {
    split(c, t).0[3]
}
fn clipped(c: Cubic, r: Rect) -> Vec<Cubic> {
    let mut cuts = vec![0., 1.];
    for (dim, edge) in [(0, r.x), (0, r.right()), (1, r.y), (1, r.bottom())] {
        let v = c.map(|p| p[dim] - edge);
        let a = -v[0] + 3. * v[1] - 3. * v[2] + v[3];
        let b = 3. * v[0] - 6. * v[1] + 3. * v[2];
        let d = -3. * v[0] + 3. * v[1];
        let mut intervals = vec![0., 1.];
        // A cubic is monotone between derivative roots. Bisection within each
        // interval finds every crossing, including an excursion between data.
        if a.abs() < 1e-12 {
            if b.abs() > 1e-12 {
                intervals.push(-d / (2. * b));
            }
        } else {
            let disc = 4. * b * b - 12. * a * d;
            if disc >= 0. {
                for sign in [-1., 1.] {
                    intervals.push((-2. * b + sign * disc.sqrt()) / (6. * a));
                }
            }
        }
        intervals.retain(|x| (0. ..=1.).contains(x));
        intervals.sort_by(f64::total_cmp);
        for pair in intervals.windows(2) {
            let (mut lo, mut hi) = (pair[0], pair[1]);
            let f = |t: f64| ((a * t + b) * t + d) * t + v[0];
            let left = f(lo);
            if left.abs() < 1e-10 {
                cuts.push(lo);
            }
            if f(hi).abs() < 1e-10 {
                cuts.push(hi);
            }
            if left * f(hi) >= 0. {
                continue;
            }
            for _ in 0..48 {
                let mid = (lo + hi) / 2.;
                if f(mid) * left > 0. {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            cuts.push((lo + hi) / 2.);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-10);
    cuts.windows(2)
        .filter_map(|pair| {
            let p = at(c, (pair[0] + pair[1]) / 2.);
            if p[0] < r.x - 1e-8
                || p[0] > r.right() + 1e-8
                || p[1] < r.y - 1e-8
                || p[1] > r.bottom() + 1e-8
            {
                return None;
            }
            let right = split(c, pair[0]).1;
            Some(split(right, (pair[1] - pair[0]) / (1. - pair[0])).0)
        })
        .collect()
}
