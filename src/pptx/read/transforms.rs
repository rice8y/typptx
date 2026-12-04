//! DrawingML resizes frames before laying out text. The shared IR instead uses
//! affine groups, so resolve group sizes here without scaling font metrics.
use crate::ir::{Element, ObjectGroup, PathCommand, Rect};

pub(super) fn group(mut group: ObjectGroup) -> ObjectGroup {
    let from = group.content_bounds;
    let to = group.bounds;
    if to.width > 0. && to.height > 0. {
        let scale = [to.width / from.width, to.height / from.height];
        let offset = [to.x - from.x * scale[0], to.y - from.y * scale[1]];
        for element in &mut group.elements {
            resize(element, scale, offset);
        }
        group.content_bounds = to;
    }
    if group.flip_x != group.flip_y {
        for element in &mut group.elements {
            unmirror_text(element);
        }
    }
    group
}

fn rect(rect: &mut Rect, scale: [f64; 2], offset: [f64; 2]) {
    rect.x = rect.x * scale[0] + offset[0];
    rect.y = rect.y * scale[1] + offset[1];
    rect.width *= scale[0];
    rect.height *= scale[1];
}

fn path(commands: &mut [PathCommand], scale: [f64; 2]) {
    let point = |p: &mut [f64; 2]| {
        p[0] *= scale[0];
        p[1] *= scale[1];
    };
    for command in commands {
        match command {
            PathCommand::Move(p) | PathCommand::Line(p) => point(p),
            PathCommand::Cubic(points) => points.iter_mut().for_each(point),
            PathCommand::Close => {}
        }
    }
}

fn resize(element: &mut Element, scale: [f64; 2], offset: [f64; 2]) {
    match element {
        Element::Linked { element, .. } => resize(element, scale, offset),
        Element::Group(group) => {
            // Child rotations stay rotations: DrawingML applies the parent's
            // size to the child's frame, not as a shear of its rotated outline.
            rect(&mut group.bounds, scale, offset);
            rect(&mut group.content_bounds, scale, offset);
            for child in &mut group.elements {
                resize(child, scale, offset);
            }
        }
        Element::Text(text) => {
            rect(&mut text.bounds, scale, offset);
            if let Some(clip) = &mut text.clip {
                rect(clip, scale, offset);
            }
        }
        Element::Shape(shape) => {
            rect(&mut shape.bounds, scale, offset);
            path(&mut shape.commands, scale);
        }
        Element::Table(table) => {
            rect(&mut table.bounds, scale, offset);
            table.column_widths.iter_mut().for_each(|w| *w *= scale[0]);
            table.row_heights.iter_mut().for_each(|h| *h *= scale[1]);
        }
        Element::Chart(chart) => {
            rect(&mut chart.bounds, scale, offset);
            for child in &mut chart.preview {
                resize(child, scale, offset);
            }
        }
        Element::Picture { bounds, clip, .. } => {
            rect(bounds, scale, offset);
            if let Some(clip) = clip {
                path(clip, scale);
            }
        }
        Element::Drawing { bounds, .. } | Element::MathSvg { bounds, .. } => {
            rect(bounds, scale, offset);
        }
    }
}

fn unmirror_text(element: &mut Element) {
    match element {
        Element::Linked { element, .. } => unmirror_text(element),
        Element::Group(group) => group.elements.iter_mut().for_each(unmirror_text),
        // PowerPoint reflects the frame, but keeps glyphs readable. A vertical
        // reflection is therefore a half turn; two reflections also rotate 180°.
        Element::Text(text) => text.mirror_x = !text.mirror_x,
        _ => {}
    }
}
