//! Portable presentation model. All geometry uses typographic points (1/72 inch).

pub use chart::{Chart, ChartData, ChartPart, ChartRelationship, ChartSource, ChartValues};

pub use math::{
    MathBinaryBreak, MathBreakTarget, MathExpr, MathJustification, MathSettings, MathSize,
    MathStyle, MathSubtractionBreak,
};
use serde::{Deserialize, Serialize};

mod chart;
mod math;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            width: self.right().max(other.right()) - x,
            height: self.bottom().max(other.bottom()) - y,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextStyle {
    /// DrawingML capitalization: `all`, `small`, or absent for unchanged case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capitalization: Option<String>,
    #[serde(default)]
    pub rtl: bool,
    pub font: String,
    /// DrawingML pitch/family hint, used when Office substitutes a missing font.
    #[serde(default)]
    pub pitch_family: u8,
    pub size: f64,
    /// Baseline shift in points; positive raises the text.
    #[serde(default)]
    pub baseline: f64,
    /// Whether the source enables font kerning.
    #[serde(default)]
    pub kerning: bool,
    /// Extra character spacing in points.
    #[serde(default)]
    pub letter_spacing: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// RGBA, including alpha. No theme-dependent colors.
    pub color: [u8; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Brush>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<Stroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<[u8; 4]>,
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Run {
    pub text: String,
    /// Starting number of the presentation when this run is a slide-number field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_slide_number: Option<i64>,
    pub style: TextStyle,
    pub hyperlink: Option<LinkTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub math: Option<MathExpr>,
    /// Keep an inline equation inline even when it occupies a whole paragraph.
    #[serde(default)]
    pub math_inline: bool,
    /// Office Math justification, independent of the surrounding prose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub math_justification: Option<MathJustification>,
    /// Unambiguous character advances from the source shaper, in em units.
    /// Empty for ligatures, reordered glyphs and other complex clusters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advances: Vec<TextAdvance>,
    /// Source visual line within the containing paragraph. This is layout
    /// evidence, not a request to insert a hard break into editable prose.
    #[serde(default)]
    pub source_line: usize,
    /// Realized horizontal advance in units of this run's font size. Kept even
    /// for clusters that must be shaped natively and for inline equations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_width: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextAdvance {
    pub character: char,
    pub nominal: f64,
    pub shaped: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Brush {
    Solid {
        color: [u8; 4],
    },
    Linear {
        stops: Vec<(f64, [u8; 4])>,
        angle: f64,
    },
    Radial {
        stops: Vec<(f64, [u8; 4])>,
        center: [f64; 2],
        radius: f64,
        focal: [f64; 2],
        inner_radius: f64,
        /// Maps gradient coordinates into normalized shape coordinates.
        transform: Box<[f64; 6]>,
    },
    Conic {
        stops: Vec<(f64, [u8; 4])>,
        center: [f64; 2],
        angle: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "points", rename_all = "snake_case")]
pub enum PathCommand {
    Move([f64; 2]),
    Line([f64; 2]),
    Cubic([[f64; 2]; 3]),
    Close,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Stroke {
    pub paint: Brush,
    pub width: f64,
    pub cap: String,
    pub join: String,
    pub dash: Vec<f64>,
    pub miter_limit: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VectorShape {
    pub bounds: Rect,
    pub commands: Vec<PathCommand>,
    pub fill: Option<Brush>,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Bullet {
    Picture {
        size: f64,
        extension: String,
        #[serde(skip)]
        bytes: Vec<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        svg: Option<String>,
    },
    Character {
        character: String,
        font: String,
        color: [u8; 4],
        size: f64,
    },
    Number {
        scheme: String,
        start: Option<u32>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Paragraph {
    #[serde(default)]
    pub rtl: bool,
    #[serde(default)]
    pub margin_right: f64,
    pub runs: Vec<Run>,
    /// Fixed source lines around independently positioned SVG equations.
    /// Empty for ordinary, reflowable native paragraphs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<ParagraphLine>,
    pub level: u8,
    pub bullet: Option<Bullet>,
    /// Position of text and marker relative to the text box's left edge.
    pub margin_left: f64,
    pub indent: f64,
    pub alignment: String,
    pub line_spacing: f64,
    pub space_before: f64,
    pub space_after: f64,
    #[serde(default)]
    pub tab_stops: Vec<f64>,
    #[serde(default)]
    pub break_latin: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ParagraphLine {
    /// Realized start of the line in slide coordinates.
    pub x: f64,
    #[serde(default)]
    pub right: f64,
    pub tab_stops: Vec<f64>,
    /// Distance from the preceding baseline; the first line uses paragraph spacing.
    pub spacing: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextBlock {
    /// Original PowerPoint placeholder role, before resolving it to text/list.
    /// This is evidence for reconstruction, not a request to preserve line layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// Independent clockwise text-body rotation in degrees (DrawingML).
    #[serde(default)]
    pub text_rotation: f64,
    /// Text-frame margins in top, right, bottom, left order.
    #[serde(default)]
    pub inset: [f64; 4],
    /// DrawingML vertical anchoring; absent uses the export role's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_alignment: Option<String>,
    /// Mirror the glyphs as well as their enclosing horizontal reflection.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror_x: bool,
    /// DrawingML text orientation; absent for ordinary horizontal paragraphs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<String>,
    /// Rectangular clipping in slide coordinates; text and its layout stay intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Rect>,
    /// Native text fitting for bounded code blocks (1.0 keeps the source size).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale: Option<f64>,
    /// DrawingML text columns; zero/one uses a single frame.
    #[serde(default)]
    pub columns: u32,
    #[serde(default)]
    pub column_spacing: f64,
    /// Plain WordArt stretches its glyph bounds to the shape rectangle.
    #[serde(default)]
    pub fit_to_frame: bool,
    pub source_id: String,
    pub role: String,
    pub bounds: Rect,
    pub paragraphs: Vec<Paragraph>,
    pub wrap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TableCell {
    /// Rotated horizontal text (`vert` or `vert270`), not CJK vertical typesetting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<String>,
    pub wrap: bool,
    pub row: usize,
    pub column: usize,
    pub row_span: usize,
    pub column_span: usize,
    pub paragraphs: Vec<Paragraph>,
    pub inset: [f64; 4],
    /// DrawingML uses full font line metrics; Typst commonly uses cap height.
    pub text_inset: [f64; 4],
    pub fill: Option<Brush>,
    pub vertical_alignment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Table {
    pub source_id: String,
    pub bounds: Rect,
    pub column_widths: Vec<f64>,
    pub row_heights: Vec<f64>,
    pub cells: Vec<TableCell>,
    /// Resolved edges, including the outer border and segments beside merges.
    pub horizontal_borders: Vec<Vec<Option<Stroke>>>,
    pub vertical_borders: Vec<Vec<Option<Stroke>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Element {
    /// A hyperlink owned by its object, so moving or deleting the object also
    /// moves or removes its click target. This adds no PowerPoint shape.
    Linked {
        target: LinkTarget,
        element: Box<Element>,
    },
    /// A native PowerPoint group. Child objects remain independently editable.
    Group(ObjectGroup),
    Text(TextBlock),
    Table(Table),
    Chart(Box<Chart>),
    Shape(VectorShape),
    /// Each imported asset stays one PowerPoint picture. Vector assets carry
    /// SVG with a PNG preview for Office versions without SVG support.
    Picture {
        bounds: Rect,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<Vec<PathCommand>>,
        extension: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        svg: Option<String>,
        #[serde(skip)]
        bytes: Vec<u8>,
    },
    /// A contiguous section of the original display list. PNG is the fallback
    /// for Office versions without SVG support; both have identical geometry.
    Drawing {
        bounds: Rect,
        svg: String,
        #[serde(skip)]
        png: Vec<u8>,
    },
    /// An explicitly requested Typst equation image, not an unsupported fallback.
    MathSvg {
        source_id: String,
        bounds: Rect,
        svg: String,
        #[serde(skip)]
        png: Vec<u8>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ObjectGroup {
    pub bounds: Rect,
    pub content_bounds: Rect,
    pub rotation: f64,
    #[serde(default = "full_opacity")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
    pub flip_x: bool,
    pub flip_y: bool,
    pub elements: Vec<Element>,
}

impl Element {
    /// Compare rendered objects independently of their compiler locations.
    pub(crate) fn visual_key(&self) -> Self {
        let mut key = self.clone();
        key.clear_source_ids();
        key
    }

    fn clear_source_ids(&mut self) {
        match self {
            Self::Linked { element, .. } => element.clear_source_ids(),
            Self::Group(g) => g.elements.iter_mut().for_each(Self::clear_source_ids),
            Self::Text(t) => t.source_id.clear(),
            Self::Table(t) => t.source_id.clear(),
            Self::Chart(c) => c.preview.iter_mut().for_each(Self::clear_source_ids),
            Self::MathSvg { source_id, .. } => source_id.clear(),
            _ => {}
        }
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Self::Linked { element, .. } => element.bounds(),
            Self::Group(g) => g.bounds,
            Self::Text(t) => t.bounds,
            Self::Table(t) => t.bounds,
            Self::Chart(c) => c.bounds,
            Self::Shape(s) => s.bounds,
            Self::Picture { bounds, .. }
            | Self::Drawing { bounds, .. }
            | Self::MathSvg { bounds, .. } => *bounds,
        }
    }

    pub fn group(elements: Vec<Self>) -> Self {
        let bounds = elements
            .iter()
            .map(Self::bounds)
            .reduce(Rect::union)
            .unwrap_or_default();
        Self::Group(ObjectGroup {
            bounds,
            content_bounds: bounds,
            rotation: 0.,
            opacity: 1.,
            effect: None,
            flip_x: false,
            flip_y: false,
            elements,
        })
    }

    pub fn walk(&self) -> impl Iterator<Item = &Self> {
        self.walk_with_previews(true)
    }

    /// Objects written to PowerPoint; excludes a native chart's Typst preview.
    pub fn walk_native(&self) -> impl Iterator<Item = &Self> {
        self.walk_with_previews(false)
    }

    fn walk_with_previews(&self, previews: bool) -> impl Iterator<Item = &Self> {
        let mut stack = vec![self];
        std::iter::from_fn(move || {
            loop {
                let next = stack.pop()?;
                if let Self::Linked { element, .. } = next {
                    stack.push(element);
                    continue;
                }
                if let Self::Group(g) = next {
                    stack.extend(g.elements.iter().rev());
                }
                if let Self::Chart(c) = next
                    && previews
                {
                    stack.extend(c.preview.iter().rev());
                }
                return Some(next);
            }
        })
    }
}

/// Native effects keep the underlying shapes and paragraphs editable.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    Blur {
        radius: f64,
    },
    Shadow {
        radius: f64,
        offset: [f64; 2],
        color: [u8; 4],
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Slide {
    pub width: f64,
    pub height: f64,
    pub background: Option<[u8; 4]>,
    pub elements: Vec<Element>,
    /// Plain text in the editable PowerPoint speaker notes body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Independent clickable regions with no drawable source object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<SlideLink>,
    /// Ordered click states. Indices refer to this slide's top-level elements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation: Option<Animation>,
    /// Semantic page-decoration provenance, independent of the source template.
    /// Elements remain in paint order; the writer shares eligible decorations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_style: Option<PageStyle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageStyle {
    /// Display name of the originating PowerPoint layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_name: Option<String>,
    /// DrawingML layout type, independent of the localized layout name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout_type: Option<String>,
    /// Multiple placeholders are positioned relative to template artwork or a picture slot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub template_positioned: bool,
    /// One-based first source page of the logical slide, shared by overlays.
    pub source_slide: usize,
    /// Indices of top-level elements originating in page decorations.
    pub decorations: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Animation {
    /// One-based source pages, including the initially visible state.
    pub source_pages: Vec<usize>,
    pub steps: Vec<AnimationStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimationStep {
    /// Elements visible at this step, in their original stacking order.
    pub visible: Vec<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlideLink {
    pub target: LinkTarget,
    pub region: VectorShape,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum LinkTarget {
    /// One-based destination slide number.
    Slide(usize),
    Url(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceLocation {
    /// Absolute project path, or a package-qualified path such as @preview/pkg:1.0.0/file.typ.
    pub file: String,
    /// One-based lines and Unicode character columns; the end is exclusive.
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub page: usize,
    pub source_id: String,
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceLocation>,
    /// Resolved by the compiler host before serializing the report.
    #[serde(skip)]
    pub(crate) span: Option<typst::syntax::Span>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Presentation {
    pub schema_version: u32,
    pub slides: Vec<Slide>,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default)]
    pub fonts: Vec<EmbeddedFont>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub math_settings: Option<MathSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedFont {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    /// Complete font, so newly typed characters remain available.
    #[serde(skip)]
    pub data: Vec<u8>,
}

fn full_opacity() -> f64 {
    1.
}
