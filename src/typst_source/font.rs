//! Translate Office face names that encode a weight or a width and weight.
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
        let (family, width) = width_name.rsplit_once(' ').unwrap_or((width_name, ""));
        let (family, stretch) = match width.to_ascii_lowercase().as_str() {
            "condensed" => (family, Some("75%")),
            "semicondensed" => (family, Some("87.5%")),
            "semiexpanded" => (family, Some("112.5%")),
            "expanded" => (family, Some("125%")),
            // Office also uses weight-only face names such as Aptos Light.
            _ if weight == "light" => (width_name, None),
            _ => return plain,
        };
        if family.is_empty() {
            return plain;
        }
        Self {
            family,
            stretch,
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

#[cfg(test)]
mod tests {
    use super::Face;

    #[test]
    fn office_light_faces_keep_family_width_and_bold_override() {
        for (name, bold, family, stretch, weight) in [
            ("Aptos Light", false, "Aptos", None, "light"),
            ("Aptos Display Light", true, "Aptos Display", None, "bold"),
            (
                "Roboto Condensed Light",
                false,
                "Roboto",
                Some("75%"),
                "light",
            ),
        ] {
            let face = Face::new(name, bold);
            assert_eq!(
                (face.family, face.stretch, face.weight),
                (family, stretch, weight)
            );
        }
    }
}
