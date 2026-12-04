//! Geometry queries and coordinate transforms for captured nodes.
use super::{
    Capture, Frame, FrameItem, GridCell, GridElem, Kind, Leaf, Point, Rect, Sizing, StyleChain,
    StyledElem, Transform,
};

impl Leaf {
    pub fn is_drawable(&self) -> bool {
        !matches!(self.item, FrameItem::Link(..))
    }
    pub fn plain_transform(&self) -> bool {
        (!self.clipped
            || self.ink_bounds().is_some_and(|b| {
                self.clips
                    .iter()
                    .all(|clip| crate::geometry::paths::contains_rect(clip, b))
            }))
            && self.unclipped_transform()
    }
    pub(crate) fn unclipped_transform(&self) -> bool {
        self.transform.sx.get() > 0.0
            && (self.transform.sx.get() - self.transform.sy.get()).abs() < 1e-6
            && self.transform.kx.get().abs() < 1e-6
            && self.transform.ky.get().abs() < 1e-6
    }
    pub fn scale(&self) -> f64 {
        self.transform.sx.get()
    }
    pub(crate) fn ink_bounds(&self) -> Option<Rect> {
        let leaf = self;
        let bbox = match &leaf.item {
            FrameItem::Text(text) => {
                let bbox = text.bbox();
                let pad = Point::splat(
                    text.stroke
                        .as_ref()
                        .map_or(typst::layout::Abs::zero(), |s| s.thickness / 2.),
                );
                typst::layout::Rect::new(bbox.min.min(bbox.max) - pad, bbox.min.max(bbox.max) + pad)
            }
            FrameItem::Shape(shape, _) => shape.bbox(true),
            FrameItem::Image(_, size, _) => {
                typst::layout::Rect::from_pos_size(Point::zero(), *size)
            }
            _ => return None,
        };
        let origin = Point::zero().transform(leaf.transform);
        let points = [
            bbox.min,
            bbox.max,
            Point::new(bbox.min.x, bbox.max.y),
            Point::new(bbox.max.x, bbox.min.y),
        ]
        .map(|p| p.transform(leaf.transform))
        .map(|p| {
            (
                p.x.to_pt() - origin.x.to_pt() + leaf.position.0,
                p.y.to_pt() - origin.y.to_pt() + leaf.position.1,
            )
        });
        let x = points.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let y = points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let right = points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let bottom = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        (x.is_finite() && y.is_finite() && right.is_finite() && bottom.is_finite()).then_some(
            Rect {
                x,
                y,
                width: right - x,
                height: bottom - y,
            },
        )
    }
}

impl Capture {
    pub(crate) fn untransformed(&self, page: usize, transform: Transform) -> Option<Self> {
        let inverse = transform.invert()?;
        let mut out = self.clone();
        let point = |p: (f64, f64)| {
            let p = Point::new(typst::layout::Abs::pt(p.0), typst::layout::Abs::pt(p.1))
                .transform(inverse);
            (p.x.to_pt(), p.y.to_pt())
        };
        for leaf in &mut out.pages[page] {
            leaf.position = point(leaf.position);
            for contour in leaf.clips.iter_mut().flatten() {
                for p in contour {
                    let q = point((p[0], p[1]));
                    *p = [q.0, q.1];
                }
            }
            leaf.transform = inverse.pre_concat(leaf.transform);
            leaf.frame = leaf.frame_geometry.bounds(inverse);
            leaf.frame_geometry.transform = inverse.pre_concat(leaf.frame_geometry.transform);
            leaf.paint_geometry.transform = inverse.pre_concat(leaf.paint_geometry.transform);
        }
        for node in &mut out.nodes {
            if let Some(np) = node.pages.get_mut(&page) {
                np.origin = point(np.origin);
                np.end = np.end.map(point);
                np.context = np.context_frame.bounds(inverse);
                np.context_frame.transform = inverse.pre_concat(np.context_frame.transform);
                if let Some(p) = np.baseline_point {
                    let p = p.transform(inverse);
                    np.baseline = Some(p.y.to_pt());
                    np.baseline_point = Some(p);
                }
                if let Some((depth, _)) = np.layout {
                    if let Some(bounds) = np
                        .layout_frames
                        .iter()
                        .map(|g| g.bounds(inverse))
                        .reduce(Rect::union)
                    {
                        np.layout = Some((depth, bounds));
                    }
                    for g in &mut np.layout_frames {
                        g.transform = inverse.pre_concat(g.transform);
                    }
                }
            }
        }
        Some(out)
    }

    pub fn descendants(&self, idx: usize) -> Vec<usize> {
        let mut result = Vec::new();
        for &child in &self.nodes[idx].children {
            result.push(child);
            result.extend(self.descendants(child));
        }
        result
    }

    pub fn nearest(&self, leaf: &Leaf, kind: Kind) -> Option<usize> {
        leaf.ancestors
            .iter()
            .rev()
            .copied()
            // Equation numbers are laid out as separate paragraphs inside the
            // equation's tag. Their text is not part of its mathematical body;
            // an inline equation within the number is found before this boundary.
            .take_while(|&i| kind != Kind::Equation || self.nodes[i].kind != Kind::Paragraph)
            .find(|&i| self.nodes[i].kind == kind)
    }

    pub(crate) fn is_svg_math(&self, leaf: &Leaf) -> bool {
        leaf.ancestors.iter().any(|i| self.svg_math.contains(i))
    }

    pub(crate) fn has_fixed_math_layout(&self, page: usize, ids: &[usize]) -> bool {
        ids.iter().any(|&id| {
            self.pages[page][id]
                .ancestors
                .iter()
                .any(|idx| self.fixed_math_layout.contains(idx))
        })
    }

    /// Keep the text containing an inline picture or SVG equation on its
    /// realized lines. Generic contexts can contain unrelated cells and even
    /// whole documents, so they must never propagate this text-layout mode.
    pub(crate) fn fix_inline_layout(&mut self, idx: usize) {
        let mut ancestor = Some(idx);
        while let Some(i) = ancestor {
            if self.nodes[i].kind == Kind::Table {
                break;
            }
            if matches!(
                self.nodes[i].kind,
                Kind::Equation
                    | Kind::Paragraph
                    | Kind::Heading
                    | Kind::List
                    | Kind::Enum
                    | Kind::Bibliography
                    | Kind::Cell
            ) {
                self.fixed_math_layout.insert(i);
            }
            ancestor = self.nodes[i].parent;
        }
    }

    /// Recover a grid cell's horizontal extent when Typst has flattened its
    /// frame into the grid. Semantic cell origins and resolved gutter tracks
    /// retain the boundary; the surrounding frame can cover several columns.
    pub fn grid_cell_extent(&self, mut idx: usize, page: usize) -> Option<(f64, f64)> {
        while !self.nodes[idx].content.is::<GridCell>() {
            idx = self.nodes[idx].parent?;
        }
        let cell = &self.nodes[idx];
        let column = cell.content.field_by_name("x").ok()?.cast::<usize>().ok()?;
        let span = cell
            .content
            .field_by_name("colspan")
            .ok()
            .and_then(|v| v.cast::<usize>().ok())
            .unwrap_or(1);
        let mut parent = cell.parent?;
        while !self.nodes[parent].content.is::<GridElem>() {
            parent = self.nodes[parent].parent?;
        }
        let node = &self.nodes[parent];
        let grid = node.content.to_packed::<GridElem>()?.grid.as_ref()?;
        let bounds = node.pages.get(&page)?.layout?.1;
        let rtl = node
            .content
            .location()
            .and_then(|loc| self.paragraph_rtl.get(&loc))
            .copied()
            .unwrap_or(false);
        let end_column = if rtl { column } else { column + span };
        let right =
            if (rtl && column == 0) || (!rtl && end_column == grid.non_gutter_column_count()) {
                bounds.right()
            } else {
                let next = node.children.iter().find_map(|&i| {
                    let next = &self.nodes[i];
                    let x = next.content.field_by_name("x").ok()?.cast::<usize>().ok()?;
                    let span = next
                        .content
                        .field_by_name("colspan")
                        .ok()
                        .and_then(|v| v.cast::<usize>().ok())
                        .unwrap_or(1);
                    (next.content.is::<GridCell>()
                        && if rtl {
                            x + span == end_column
                        } else {
                            x == end_column
                        })
                    .then(|| next.pages.get(&page).map(|p| p.origin.0))
                    .flatten()
                })?;
                let gutter = if grid.has_gutter {
                    match grid.cols.get(end_column * 2 - 1)? {
                        Sizing::Rel(size) if size.rel.get().abs() < 1e-6 => {
                            let resolved = self
                                .resolved
                                .get(&node.content.location()?)?
                                .to_packed::<StyledElem>()?;
                            let font_size = StyleChain::new(&resolved.styles)
                                .resolve(typst::text::TextElem::size);
                            size.abs.at(font_size).to_pt()
                        }
                        _ => return None,
                    }
                } else {
                    0.0
                };
                next - gutter
            };
        let left = cell.pages.get(&page)?.origin.0;
        (right > left).then_some((left, right))
    }
}

pub fn transformed_rect(origin: Point, width: f64, height: f64, ts: Transform) -> Rect {
    use typst::layout::Abs;
    let points = [(0.0, 0.0), (width, 0.0), (0.0, height), (width, height)]
        .map(|(x, y)| (origin + Point::new(Abs::pt(x), Abs::pt(y))).transform(ts));
    let x = points
        .iter()
        .map(|p| p.x.to_pt())
        .fold(f64::INFINITY, f64::min);
    let y = points
        .iter()
        .map(|p| p.y.to_pt())
        .fold(f64::INFINITY, f64::min);
    let right = points
        .iter()
        .map(|p| p.x.to_pt())
        .fold(f64::NEG_INFINITY, f64::max);
    let bottom = points
        .iter()
        .map(|p| p.y.to_pt())
        .fold(f64::NEG_INFINITY, f64::max);
    Rect {
        x,
        y,
        width: right - x,
        height: bottom - y,
    }
}

/// Retain original transforms, clipping, and paint order while selecting a
/// contiguous portion of the display list. Native objects replace other leaves.
pub fn filter_frame(frame: &Frame, wanted: &dyn Fn(usize) -> bool, cursor: &mut usize) -> Frame {
    let mut result = Frame::new(frame.size(), frame.kind());
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Group(group) => {
                let mut group = group.clone();
                group.frame = filter_frame(&group.frame, wanted, cursor);
                if !group.frame.is_empty() {
                    result.push(*pos, FrameItem::Group(group));
                }
            }
            FrameItem::Tag(_) => {}
            _ => {
                if wanted(*cursor) {
                    result.push(*pos, item.clone());
                }
                *cursor += 1;
            }
        }
    }
    result
}
