//! Capture Typst's semantic tags and display list from the SAME compilation.
//! Tag identity, rather than text/coordinate matching, connects the two.

pub use geometry::{filter_frame, transformed_rect};

use crate::ir::Rect;
use std::collections::{BTreeMap, HashMap, HashSet};
use typst::foundations::{Content, StyleChain, StyledElem, Value};
use typst::introspection::{Location, Tag};
use typst::layout::{Frame, FrameItem, GridCell, GridElem, Point, Sizing, Transform};
use typst::pdf::{ArtifactElem, ArtifactKind, PdfMarkerTag, PdfMarkerTagKind};
use typst_layout::PagedDocument;

mod geometry;
mod metadata;

pub(crate) fn page_decoration(content: &Content) -> bool {
    content.to_packed::<ArtifactElem>().is_some_and(|a| {
        matches!(
            a.kind.get(StyleChain::default()),
            ArtifactKind::Header
                | ArtifactKind::Footer
                | ArtifactKind::Background
                | ArtifactKind::Watermark
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    List,
    Enum,
    Label,
    ItemBody,
    Paragraph,
    Heading,
    Equation,
    Bibliography,
    BibEntry,
    Table,
    Cell,
    Other,
}

#[derive(Clone)]
pub struct Node {
    pub content: Content,
    pub kind: Kind,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub pages: BTreeMap<usize, NodePage>,
}

impl Node {
    pub fn id(&self) -> String {
        format!("{:?}", self.content.location().unwrap())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FrameGeometry {
    pub(crate) size: (f64, f64),
    pub(crate) transform: Transform,
}
impl FrameGeometry {
    fn bounds(&self, transform: Transform) -> Rect {
        transformed_rect(
            Point::zero(),
            self.size.0,
            self.size.1,
            transform.pre_concat(self.transform),
        )
    }
}

#[derive(Clone, Debug)]
pub struct NodePage {
    pub(crate) context_frame: FrameGeometry,
    pub(crate) layout_frames: Vec<FrameGeometry>,
    pub(crate) baseline_point: Option<Point>,
    pub origin: (f64, f64),
    pub end: Option<(f64, f64)>,
    pub baseline: Option<f64>,
    pub context: Rect,
    pub layout: Option<(usize, Rect)>,
    pub(crate) exact_table_region: bool,
    pub leaves: Vec<usize>,
}

#[derive(Clone)]
pub struct Leaf {
    pub(crate) frame_geometry: FrameGeometry,
    pub(crate) paint_geometry: FrameGeometry,
    pub item: FrameItem,
    pub position: (f64, f64),
    pub transform: Transform,
    pub clipped: bool,
    pub(crate) clips: Vec<crate::geometry::paths::Contours>,
    pub ancestors: Vec<usize>,
    pub frame: Rect,
    pub kerning: bool,
    /// Resolved source tracking in untransformed points. Glyph advances already
    /// include this spacing; it is retained separately for native text styles.
    pub tracking: f64,
    /// Resolved text baseline offset in untransformed points (positive down).
    pub text_baseline: f64,
}

impl NodePage {
    fn new(geometry: &FrameGeometry, context: Rect, origin: (f64, f64)) -> Self {
        Self {
            context_frame: geometry.clone(),
            layout_frames: Vec::new(),
            baseline_point: None,
            origin,
            end: None,
            baseline: None,
            context,
            layout: None,
            exact_table_region: false,
            leaves: Vec::new(),
        }
    }
}

struct FrameState<'a> {
    page: usize,
    depth: usize,
    transform: Transform,
    bounds: Rect,
    geometry: &'a FrameGeometry,
}

#[derive(Clone)]
struct TextState {
    location: Location,
    kerning: bool,
    tracking: f64,
    size: f64,
    baseline: f64,
}

#[derive(Clone)]
struct CellContinuation {
    stack: Vec<usize>,
    text_styles: Vec<TextState>,
}

#[derive(Clone)]
pub(crate) struct ChartSpan {
    pub page: usize,
    pub start: usize,
    pub end: Option<usize>,
    pub payload: String,
    pub transform: [f64; 6],
}

#[derive(Default, Clone)]
pub struct Capture {
    pub(crate) charts: Vec<ChartSpan>,
    chart_stack: Vec<usize>,
    /// An enclosing rotation/reflection requires tables to use native text and
    /// shapes, because PowerPoint ignores those transforms on graphic frames.
    pub(crate) grouped_tables: bool,
    /// Resolved targets indexed by the semantic link-marker node. Text and
    /// pictures share the same source identity, including internal references.
    pub(crate) link_targets: HashMap<usize, crate::ir::LinkTarget>,
    /// Equation nodes replaced by layout placeholders for SVG export.
    pub(crate) svg_math: HashSet<usize>,
    pub(crate) inline_objects: HashSet<(usize, usize)>,
    pub(crate) fixed_math_layout: HashSet<usize>,
    pub nodes: Vec<Node>,
    pub pages: Vec<Vec<Leaf>>,
    pub paragraph_alignment: HashMap<Location, String>,
    pub paragraph_rtl: HashMap<Location, bool>,
    pub equations: HashMap<Location, Content>,
    pub resolved: HashMap<Location, Content>,
    pub page_bounds: Vec<Rect>,
    /// Realized hard breaks: next display-list leaf and owning semantic node.
    pub line_breaks: Vec<Vec<(usize, Option<usize>)>>,
    pub horizontal_spaces: Vec<Vec<(usize, Option<usize>)>>,
    stack: Vec<usize>,
    text_styles: Vec<TextState>,
    /// Page decorations interrupt, but do not belong to, continued body tags.
    page_artifacts: Vec<(Location, Vec<usize>)>,
    /// Each split cell owns its open tags and styles across physical pages.
    /// They must not leak into table borders or neighboring cell fragments.
    cell_continuations: HashMap<usize, CellContinuation>,
    nodes_by_location: HashMap<Location, usize>,
}

impl Capture {
    pub fn new(document: &PagedDocument) -> Self {
        let mut result = Self::default();
        for (page, data) in document.pages().iter().enumerate() {
            result.pages.push(Vec::new());
            result.line_breaks.push(Vec::new());
            result.horizontal_spaces.push(Vec::new());
            result.page_bounds.push(Rect {
                x: 0.,
                y: 0.,
                width: data.frame.width().to_pt(),
                height: data.frame.height().to_pt(),
            });
            result.walk(&data.frame, Transform::identity(), &[], 0, page, None);
        }
        for leaves in &result.pages {
            for leaf in leaves {
                let FrameItem::Link(dest, _) = &leaf.item else {
                    continue;
                };
                let Some(&node) = leaf
                    .ancestors
                    .iter()
                    .rev()
                    .find(|&&i| result.nodes[i].content.elem().name() == "link-marker")
                else {
                    continue;
                };
                use typst::model::Destination;
                let target = match dest {
                    Destination::Url(url) => crate::ir::LinkTarget::Url(url.to_string()),
                    Destination::Position(p) => crate::ir::LinkTarget::Slide(p.page.get()),
                    Destination::Location(l) => {
                        let Some(p) = document.introspector().position(*l) else {
                            continue;
                        };
                        crate::ir::LinkTarget::Slide(p.page.get())
                    }
                };
                result.link_targets.insert(node, target);
            }
        }
        result
    }

    pub(crate) fn link_target(&self, leaf: &Leaf) -> Option<&crate::ir::LinkTarget> {
        leaf.ancestors
            .iter()
            .rev()
            .find_map(|i| self.link_targets.get(i))
    }

    fn resume_cell(&mut self, cell_index: usize) -> CellContinuation {
        let scope = match self.cell_continuations.remove(&cell_index) {
            Some(scope) => scope,
            None => {
                let mut ancestors = Vec::new();
                let mut current = Some(cell_index);
                while let Some(node_index) = current {
                    ancestors.push(node_index);
                    current = self.nodes[node_index].parent;
                }
                ancestors.reverse();
                CellContinuation {
                    stack: ancestors,
                    text_styles: self.text_styles.clone(),
                }
            }
        };
        scope.exchange_with(self)
    }

    fn walk(
        &mut self,
        frame: &Frame,
        transform: Transform,
        clips: &[crate::geometry::paths::Contours],
        depth: usize,
        page: usize,
        paint_geometry: Option<&FrameGeometry>,
    ) {
        let bounds = transformed_rect(
            Point::zero(),
            frame.size().x.to_pt(),
            frame.size().y.to_pt(),
            transform,
        );
        let geometry = FrameGeometry {
            size: (frame.width().to_pt(), frame.height().to_pt()),
            transform,
        };
        let paint_geometry = if frame.kind() == typst::layout::FrameKind::Hard {
            &geometry
        } else {
            paint_geometry.unwrap_or(&geometry)
        };
        let state = FrameState {
            page,
            depth,
            transform,
            bounds,
            geometry: &geometry,
        };
        for (position, item) in frame.items() {
            let position_global = position.transform(transform);
            let page_position = (position_global.x.to_pt(), position_global.y.to_pt());
            match item {
                FrameItem::Tag(Tag::Start(content, _)) => {
                    if self.capture_metadata(content, *position, &state) {
                        continue;
                    }
                    let location = content.location().unwrap();
                    if depth == 0 && page_decoration(content) {
                        self.page_artifacts
                            .push((location, std::mem::take(&mut self.stack)));
                    }
                    let node_index =
                        if let Some(&node_index) = self.nodes_by_location.get(&location) {
                            node_index
                        } else {
                            let node_index = self.nodes.len();
                            let parent = self.stack.last().copied();
                            self.nodes.push(Node {
                                content: content.clone(),
                                kind: kind(content),
                                parent,
                                children: Vec::new(),
                                pages: BTreeMap::new(),
                            });
                            self.nodes_by_location.insert(location, node_index);
                            if let Some(parent) = parent {
                                self.nodes[parent].children.push(node_index);
                            }
                            node_index
                        };
                    self.nodes[node_index]
                        .pages
                        .entry(page)
                        .or_insert_with(|| NodePage::new(&geometry, bounds, page_position));
                    self.stack.push(node_index);
                }
                FrameItem::Tag(Tag::End(location, ..)) => {
                    if let Some(at) = self
                        .text_styles
                        .iter()
                        .rposition(|style| &style.location == location)
                    {
                        self.text_styles.remove(at);
                    }
                    if let Some(&node_index) = self.nodes_by_location.get(location)
                        && let Some(at) = self.stack.iter().rposition(|&v| v == node_index)
                    {
                        if let Some(node_page) = self.nodes[node_index].pages.get_mut(&page) {
                            node_page.end = Some(page_position);
                        }
                        self.stack.remove(at);
                    }
                    if self
                        .page_artifacts
                        .last()
                        .is_some_and(|(loc, _)| loc == location)
                    {
                        self.stack = self.page_artifacts.pop().unwrap().1;
                    }
                }
                FrameItem::Group(group) => {
                    // Page overlays may keep their artifact tags inside a
                    // group, or flatten them directly into the page frame.
                    // Isolate the whole group before recording its bounds.
                    let decoration_stack = (depth == 0
                        && group.frame.items().any(|(_, item)| {
                            matches!(item, FrameItem::Tag(Tag::Start(c, _)) if page_decoration(c))
                        }))
                    .then(|| std::mem::take(&mut self.stack));
                    // Split cells use FrameParent instead of surrounding tags.
                    let inherited_cell = group
                        .parent
                        .and_then(|parent| self.nodes_by_location.get(&parent.location).copied())
                        .filter(|&node_index| {
                            self.nodes[node_index].kind == Kind::Cell
                                && !self.stack.contains(&node_index)
                        });
                    let outer_cell_scope =
                        inherited_cell.map(|cell_index| self.resume_cell(cell_index));
                    let group_transform = transform
                        .pre_concat(Transform::translate(position.x, position.y))
                        .pre_concat(group.transform);
                    let group_bounds = transformed_rect(
                        Point::zero(),
                        group.frame.width().to_pt(),
                        group.frame.height().to_pt(),
                        group_transform,
                    );
                    let layout_frame = FrameGeometry {
                        size: (group.frame.width().to_pt(), group.frame.height().to_pt()),
                        transform: group_transform,
                    };
                    let baseline_point =
                        Point::with_y(group.frame.baseline()).transform(group_transform);
                    for &node_index in &self.stack {
                        let node_page =
                            self.nodes[node_index].pages.entry(page).or_insert_with(|| {
                                NodePage::new(&geometry, bounds, (group_bounds.x, group_bounds.y))
                            });
                        node_page.include_layout_frame(
                            &layout_frame,
                            group_bounds,
                            depth,
                            baseline_point,
                        );
                    }
                    let mut child_clips = clips.to_vec();
                    if let Some(clip) = &group.clip
                        && let Some(path) = crate::geometry::paths::curve(clip, group_transform)
                    {
                        child_clips.push(crate::geometry::paths::simplify(&path, false));
                    }
                    self.walk(
                        &group.frame,
                        group_transform,
                        &child_clips,
                        depth + 1,
                        page,
                        Some(paint_geometry),
                    );
                    if let Some((cell_index, outer_scope)) = inherited_cell.zip(outer_cell_scope) {
                        let continued_scope = outer_scope.exchange_with(self);
                        self.cell_continuations.insert(cell_index, continued_scope);
                    }
                    if let Some(stack) = decoration_stack {
                        self.stack = stack;
                    }
                }
                _ => {
                    let index = self.pages[page].len();
                    for &node_index in &self.stack {
                        let node_page = self.nodes[node_index]
                            .pages
                            .entry(page)
                            .or_insert_with(|| NodePage::new(&geometry, bounds, page_position));
                        node_page.leaves.push(index);
                    }
                    self.pages[page].push(Leaf {
                        frame_geometry: geometry.clone(),
                        paint_geometry: paint_geometry.clone(),
                        item: item.clone(),
                        position: page_position,
                        transform,
                        clipped: !clips.is_empty(),
                        clips: clips.to_vec(),
                        ancestors: self.stack.clone(),
                        frame: bounds,
                        kerning: self.text_styles.last().is_none_or(|style| style.kerning),
                        text_baseline: self.text_styles.last().map_or(0., |style| style.baseline),
                        // Typst resolves tracking before synthesizing script
                        // glyph sizes, then stores it in em advances. Apply
                        // the same glyph-size ratio for the native text style.
                        tracking: self.text_styles.last().map_or(0., |style| {
                            if let FrameItem::Text(text) = item
                                && style.size > 0.
                            {
                                style.tracking * text.size.to_pt() / style.size
                            } else {
                                style.tracking
                            }
                        }),
                    });
                }
            }
        }
    }
}

fn kind(content: &Content) -> Kind {
    if let Some(marker) = content.to_packed::<PdfMarkerTag>() {
        return match marker.kind {
            PdfMarkerTagKind::Bibliography(true) => Kind::Bibliography,
            PdfMarkerTagKind::BibEntry => Kind::BibEntry,
            PdfMarkerTagKind::ListItemLabel => Kind::Label,
            PdfMarkerTagKind::ListItemBody => Kind::ItemBody,
            _ => Kind::Other,
        };
    }
    match content.elem().name() {
        "list" => Kind::List,
        "enum" => Kind::Enum,
        "par" => Kind::Paragraph,
        "heading" => Kind::Heading,
        "equation" => Kind::Equation,
        "table" => Kind::Table,
        "cell" => Kind::Cell,
        _ => Kind::Other,
    }
}

impl CellContinuation {
    /// Activate this cell's open tags and styles, returning the caller's scope.
    fn exchange_with(mut self, capture: &mut Capture) -> Self {
        std::mem::swap(&mut self.stack, &mut capture.stack);
        std::mem::swap(&mut self.text_styles, &mut capture.text_styles);
        self
    }
}

impl NodePage {
    fn include_layout_frame(
        &mut self,
        frame: &FrameGeometry,
        bounds: Rect,
        depth: usize,
        baseline: Point,
    ) {
        if self.exact_table_region {
            return;
        }
        match self.layout {
            Some((recorded_depth, _)) if recorded_depth < depth => {}
            Some((recorded_depth, previous_bounds)) if recorded_depth == depth => {
                self.layout = Some((depth, previous_bounds.union(bounds)));
                self.layout_frames.push(frame.clone());
            }
            _ => {
                self.layout = Some((depth, bounds));
                self.layout_frames = vec![frame.clone()];
                self.baseline_point = Some(baseline);
                self.baseline = Some(baseline.y.to_pt());
            }
        }
    }
}
