//! A chart retains its data and OOXML dependencies independently of its preview.
use super::{Element, Rect};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Chart {
    pub bounds: Rect,
    pub source: ChartSource,
    /// Data caches, including categories, series titles, error bars and labels.
    /// The XML path identifies the corresponding cache without guessing by text.
    pub data: Vec<ChartData>,
    /// Editable vectors used when displaying the chart in Typst.
    pub preview: Vec<Element>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChartData {
    pub path: Vec<usize>,
    pub role: String,
    pub formula: Option<String>,
    pub format_code: Option<String>,
    /// ChartEx dimensions may select one row/column of a rectangular range.
    #[serde(default)]
    pub level: Option<usize>,
    #[serde(default)]
    pub by_row: bool,
    pub values: ChartValues,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "points", rename_all = "snake_case")]
pub enum ChartValues {
    Numbers(Vec<Option<f64>>),
    Strings(Vec<Option<String>>),
    Categories(Vec<Vec<Option<String>>>),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChartSource {
    pub root: String,
    pub relationship_type: String,
    pub namespace: String,
    pub parts: Vec<ChartPart>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChartPart {
    pub path: String,
    pub content_type: String,
    #[serde(with = "encoded")]
    pub data: Vec<u8>,
    pub relationships: Vec<ChartRelationship>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ChartRelationship {
    pub id: String,
    pub kind: String,
    /// Package path for an internal relationship, URL for an external one.
    pub target: String,
    pub external: bool,
}

mod encoded {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let value = String::deserialize(deserializer)?;
        STANDARD.decode(value).map_err(serde::de::Error::custom)
    }
}
