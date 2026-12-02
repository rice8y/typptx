//! Portable equation content and Office Math layout settings.
use super::Brush;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU8, str::FromStr};

/// The two document math properties permitted by the DrawingML host profile.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MathSettings {
    pub break_binary: MathBinaryBreak,
    pub break_subtraction: MathSubtractionBreak,
}

/// Keep run breaks separate from box properties that PowerPoint may ignore.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MathBreakTarget {
    #[default]
    Run,
    Box {
        operator_emulator: bool,
    },
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MathJustification {
    Left,
    Right,
    Center,
    #[default]
    CenterGroup,
}

impl MathJustification {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Center => "center",
            Self::CenterGroup => "centerGroup",
        }
    }
}

impl FromStr for MathJustification {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "center" => Ok(Self::Center),
            "centerGroup" => Ok(Self::CenterGroup),
            _ => anyhow::bail!("invalid math justification: {value}"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MathBinaryBreak {
    #[default]
    Before,
    After,
    Repeat,
}

impl MathBinaryBreak {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
            Self::Repeat => "repeat",
        }
    }
}

impl FromStr for MathBinaryBreak {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "before" => Ok(Self::Before),
            "after" => Ok(Self::After),
            "repeat" => Ok(Self::Repeat),
            _ => anyhow::bail!("invalid math binary break: {value}"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum MathSubtractionBreak {
    #[default]
    #[serde(rename = "--")]
    MinusMinus,
    #[serde(rename = "-+")]
    MinusPlus,
    #[serde(rename = "+-")]
    PlusMinus,
}

impl MathSubtractionBreak {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MinusMinus => "--",
            Self::MinusPlus => "-+",
            Self::PlusMinus => "+-",
        }
    }
}

impl FromStr for MathSubtractionBreak {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "--" => Ok(Self::MinusMinus),
            "-+" => Ok(Self::MinusPlus),
            "+-" => Ok(Self::PlusMinus),
            _ => anyhow::bail!("invalid math subtraction break: {value}"),
        }
    }
}

/// Equations remain structured Office Math rather than positioned glyphs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum MathExpr {
    Text(String),
    /// An alignment/spacer marker within a multiline equation array.
    AlignPoint,
    /// Hidden content whose full mathematical dimensions still occupy space.
    Phantom {
        body: Box<MathExpr>,
    },
    Sized {
        body: Box<MathExpr>,
        scale: f64,
        /// Vertical offset as a fraction of the enclosing em.
        #[serde(default)]
        offset: f64,
    },
    Cancel {
        body: Box<MathExpr>,
        rising: bool,
        falling: bool,
        horizontal: bool,
        vertical: bool,
    },
    Sequence(Vec<MathExpr>),
    Rows(Vec<MathExpr>),
    /// Independent oMath zones in one display-math paragraph.
    Equations(Vec<MathExpr>),
    /// A manual break immediately before the body, optionally aligned to an
    /// operator on the preceding line (OMML's one-based alnAt index).
    Break {
        body: Box<MathExpr>,
        align_at: Option<NonZeroU8>,
        #[serde(default)]
        target: MathBreakTarget,
    },
    Fraction {
        numerator: Box<MathExpr>,
        denominator: Box<MathExpr>,
        format: String,
    },
    Scripts {
        base: Box<MathExpr>,
        sub: Option<Box<MathExpr>>,
        sup: Option<Box<MathExpr>>,
    },
    PreScripts {
        base: Box<MathExpr>,
        sub: Option<Box<MathExpr>>,
        sup: Option<Box<MathExpr>>,
    },
    Bar {
        body: Box<MathExpr>,
        top: bool,
    },
    Group {
        body: Box<MathExpr>,
        character: String,
        top: bool,
    },
    Root {
        body: Box<MathExpr>,
        index: Option<Box<MathExpr>>,
    },
    Delimiter {
        open: String,
        close: String,
        body: Box<MathExpr>,
        /// Minimum fence extents, in local em, captured from the source glyphs.
        /// Native Office delimiters may grow further when their contents grow.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_size: Option<MathSize>,
    },
    /// Delimited expressions separated by a shared, vertically stretching glyph.
    DelimitedParts {
        open: String,
        close: String,
        separator: String,
        parts: Vec<MathExpr>,
    },
    Matrix {
        rows: Vec<Vec<MathExpr>>,
        alignment: String,
        /// Column boundaries with native stretching vertical separators.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        separators: Vec<usize>,
    },
    Styled {
        body: Box<MathExpr>,
        style: MathStyle,
    },
    Limits {
        base: Box<MathExpr>,
        sub: Option<Box<MathExpr>>,
        sup: Option<Box<MathExpr>>,
    },
    /// A native Office n-ary operator. Its operand stays a sibling expression:
    /// Typst has no operand boundary for an operator, so we do not invent one.
    Operator {
        character: String,
        sub: Option<Box<MathExpr>>,
        sup: Option<Box<MathExpr>>,
        limits: bool,
    },
    Accent {
        character: String,
        body: Box<MathExpr>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct MathSize {
    pub ascent: f64,
    pub descent: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MathStyle {
    pub bold: bool,
    pub italic: Option<bool>,
    pub variant: Option<String>,
    pub normal: bool,
    /// Local equation paint, independent of the surrounding text run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Brush>,
}
