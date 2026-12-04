//! Translate Office face names that include both a width and a weight.
//! Typst selects these variants through OpenType family, stretch and weight.
use super::quote;

pub(super) struct Face<'a> {
    pub family: &'a str,
    pub stretch: Option<&'static str>,
    pub weight: &'static str,
}

impl<'a> Face<'a> {
    pub fn new(name: &'a str, bold: bool) -> Self {
        let plain = Self {
            family: name,
            stretch: None,
            weight: if bold { "bold" } else { "regular" },
        };
        let Some((width_name, weight)) = name.rsplit_once(' ') else {
            return plain;
        };
        let weight = match weight.to_ascii_lowercase().as_str() {
            "light" => "light",
            "regular" => "regular",
            "medium" => "medium",
            "semibold" => "semibold",
            "bold" => "bold",
            "black" => "black",
            _ => return plain,
        };
        let Some((family, width)) = width_name.rsplit_once(' ') else {
            return plain;
        };
        let stretch = match width.to_ascii_lowercase().as_str() {
            "condensed" => "75%",
            "semicondensed" => "87.5%",
            "semiexpanded" => "112.5%",
            "expanded" => "125%",
            _ => return plain,
        };
        if family.is_empty() {
            return plain;
        }
        Self {
            family,
            stretch: Some(stretch),
            weight: if bold { "bold" } else { weight },
        }
    }

    pub fn arguments(&self) -> String {
        let mut args = format!("font: {}", quote(self.family));
        if let Some(stretch) = self.stretch {
            args.push_str(&format!(", stretch: {stretch}"));
        }
        if self.weight != "regular" {
            args.push_str(&format!(", weight: {}", quote(self.weight)));
        }
        args
    }
}
