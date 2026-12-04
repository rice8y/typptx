use super::package::{
    Package, Relationships, child, children, descendant, number, parse, percent, related,
    supported_element,
};
use crate::ir::{Brush, Stroke};
use roxmltree::Node;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) struct Theme {
    pub xml: String,
    /// Part that declares the effective format scheme and its image relationships.
    pub part: String,
    pub colors: BTreeMap<String, [u8; 4]>,
    pub map: BTreeMap<String, String>,
    pub major: String,
    pub minor: String,
    major_fonts: BTreeMap<String, String>,
    minor_fonts: BTreeMap<String, String>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            xml: String::new(),
            part: String::new(),
            colors: [
                ("dk1", [0, 0, 0, 255]),
                ("lt1", [255, 255, 255, 255]),
                ("dk2", [31, 73, 125, 255]),
                ("lt2", [238, 236, 225, 255]),
                ("accent1", [79, 129, 189, 255]),
                ("accent2", [192, 80, 77, 255]),
                ("accent3", [155, 187, 89, 255]),
                ("accent4", [128, 100, 162, 255]),
                ("accent5", [75, 172, 198, 255]),
                ("accent6", [247, 150, 70, 255]),
                ("hlink", [0, 0, 255, 255]),
                ("folHlink", [128, 0, 128, 255]),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect(),
            map: [
                ("bg1", "lt1"),
                ("tx1", "dk1"),
                ("bg2", "lt2"),
                ("tx2", "dk2"),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect(),
            major: "Arial".into(),
            minor: "Arial".into(),
            major_fonts: BTreeMap::new(),
            minor_fonts: BTreeMap::new(),
        }
    }
}

impl Theme {
    pub fn chart_override(&self, package: &Package) -> anyhow::Result<(String, Relationships)> {
        let escape = crate::pptx::xml::escape_attribute;
        let doc = (!self.xml.is_empty())
            .then(|| parse(&self.xml))
            .transpose()?;
        let mut xml = String::from(
            "<a:themeOverride xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"",
        );
        if let Some(doc) = &doc {
            for ns in doc
                .root_element()
                .namespaces()
                .filter(|n| n.name() != Some("a"))
            {
                xml.push_str(&format!(
                    " xmlns{}=\"{}\"",
                    ns.name().map_or(String::new(), |n| format!(":{n}")),
                    escape(ns.uri())
                ));
            }
        }
        xml.push_str("><a:clrScheme name=\"Imported\">");
        for key in [
            "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
            "accent6", "hlink", "folHlink",
        ] {
            if let Some(c) = self.colors.get(key) {
                xml.push_str(&format!(
                    "<a:{key}><a:srgbClr val=\"{:02X}{:02X}{:02X}\"/></a:{key}>",
                    c[0], c[1], c[2]
                ));
            }
        }
        xml.push_str("</a:clrScheme><a:fontScheme name=\"Imported\">");
        for (kind, latin, fonts) in [
            ("majorFont", &self.major, &self.major_fonts),
            ("minorFont", &self.minor, &self.minor_fonts),
        ] {
            xml.push_str(&format!(
                "<a:{kind}><a:latin typeface=\"{}\"/>",
                escape(latin)
            ));
            for key in ["ea", "cs"] {
                xml.push_str(&format!(
                    "<a:{key} typeface=\"{}\"/>",
                    escape(fonts.get(key).map_or("", String::as_str))
                ));
            }
            for (script, name) in fonts
                .iter()
                .filter(|(s, _)| !matches!(s.as_str(), "latin" | "ea" | "cs"))
            {
                xml.push_str(&format!(
                    "<a:font script=\"{}\" typeface=\"{}\"/>",
                    escape(script),
                    escape(name)
                ));
            }
            xml.push_str(&format!("</a:{kind}>"));
        }
        xml.push_str("</a:fontScheme>");
        if let Some(fmt) = doc
            .as_ref()
            .and_then(|d| descendant(d.root_element(), "fmtScheme"))
        {
            xml.push_str(&self.xml[fmt.range()]);
        }
        xml.push_str("</a:themeOverride>");
        let rels = if self.part.is_empty() {
            Relationships::new()
        } else {
            package.relationships(&self.part)?
        };
        Ok((xml, rels))
    }

    pub fn read(package: &Package, path: &str) -> anyhow::Result<Self> {
        let mut theme = Self::default();
        theme.overlay(package.xml(path)?, path)?;
        Ok(theme)
    }

    pub fn apply_override(
        &mut self,
        package: &Package,
        rels: &Relationships,
    ) -> anyhow::Result<()> {
        if let Some(path) = related(rels, "themeOverride") {
            self.overlay(package.xml(&path)?, &path)?;
        }
        Ok(())
    }

    fn overlay(&mut self, xml: String, part: &str) -> anyhow::Result<()> {
        let doc = parse(&xml)?;
        if let Some(scheme) = descendant(doc.root_element(), "clrScheme") {
            self.colors = Self::default().colors;
            for entry in scheme.children().filter(|n| supported_element(*n)) {
                if let Some(color) = self.color(entry, None) {
                    self.colors.insert(entry.tag_name().name().into(), color);
                }
            }
        }
        for (name, latin, fonts) in [
            ("majorFont", &mut self.major, &mut self.major_fonts),
            ("minorFont", &mut self.minor, &mut self.minor_fonts),
        ] {
            if let Some(collection) = descendant(doc.root_element(), name) {
                fonts.clear();
                if let Some(value) = child(collection, "latin")
                    .and_then(|n| n.attribute("typeface"))
                    .filter(|s| !s.is_empty())
                {
                    *latin = value.into();
                }
                for font in collection.children().filter(|n| supported_element(*n)) {
                    if let Some(value) = font.attribute("typeface").filter(|s| !s.is_empty()) {
                        let key = font.attribute("script").unwrap_or(font.tag_name().name());
                        fonts.insert(key.into(), value.into());
                    }
                }
            }
        }
        // A color/font-only override must keep the inherited format scheme,
        // including the base part used to resolve its image relationships.
        if descendant(doc.root_element(), "fmtScheme").is_some() {
            self.xml = xml;
            self.part = part.into();
        }
        Ok(())
    }

    pub fn apply_map(&mut self, node: Option<Node<'_, '_>>) {
        if let Some(node) = node {
            for attr in node.attributes() {
                self.map.insert(attr.name().into(), attr.value().into());
            }
        }
    }

    pub fn font(&self, value: &str) -> String {
        self.script_font(value, "Latn", "en")
    }

    pub fn script_font(&self, value: &str, script: &str, language: &str) -> String {
        let (latin, fonts) = if value.starts_with("+mj") {
            (&self.major, &self.major_fonts)
        } else if value.starts_with("+mn") || value.is_empty() {
            (&self.minor, &self.minor_fonts)
        } else {
            return value.into();
        };
        let slot = value.rsplit('-').next().unwrap_or("lt");
        if matches!(slot, "ea" | "cs") {
            if let Some(font) = fonts.get(slot) {
                return font.clone();
            }
            let script = match script {
                "Hira" | "Kana" => "Jpan",
                "Hani" if language.starts_with("ja") => "Jpan",
                "Hani" if language.starts_with("ko") => "Hang",
                "Hani"
                    if ["zh-TW", "zh-HK", "zh-MO", "zh-Hant"]
                        .iter()
                        .any(|s| language.starts_with(s)) =>
                {
                    "Hant"
                }
                "Hani" => "Hans",
                other => other,
            };
            if let Some(font) = fonts.get(script) {
                return font.clone();
            }
        }
        latin.clone()
    }

    pub fn color(&self, parent: Node<'_, '_>, placeholder: Option<[u8; 4]>) -> Option<[u8; 4]> {
        let color_node = |n: Node<'_, '_>| {
            supported_element(n)
                && matches!(
                    n.tag_name().name(),
                    "srgbClr" | "scrgbClr" | "sysClr" | "schemeClr" | "prstClr" | "hslClr"
                )
        };
        let n = if color_node(parent) {
            parent
        } else {
            parent
                .children()
                .find(|n| supported_element(*n) && color_node(*n))?
        };
        let mut c = match n.tag_name().name() {
            "srgbClr" => hex(n.attribute("val")?)?,
            "sysClr" => hex(n.attribute("lastClr").unwrap_or("000000"))?,
            "schemeClr" => {
                let key = n.attribute("val")?;
                if key == "phClr" {
                    placeholder.unwrap_or([0, 0, 0, 255])
                } else {
                    *self
                        .colors
                        .get(self.map.get(key).map_or(key, String::as_str))?
                }
            }
            "scrgbClr" => {
                let channel = |s| {
                    let x = percent(n, s, 0.).clamp(0., 1.);
                    let srgb = if x <= 0.0031308 {
                        12.92 * x
                    } else {
                        1.055 * x.powf(1. / 2.4) - 0.055
                    };
                    (srgb * 255.).round() as u8
                };
                [channel("r"), channel("g"), channel("b"), 255]
            }
            "hslClr" => hsl_to_rgb(
                number(n, "hue", 0.) / 60_000.,
                percent(n, "sat", 0.),
                percent(n, "lum", 0.),
            ),
            "prstClr" => preset(n.attribute("val")?)?,
            _ => return None,
        };
        for op in n.children().filter(|n| supported_element(*n)) {
            let p = percent(op, "val", 1.);
            match op.tag_name().name() {
                "alpha" => c[3] = byte(p * 255.),
                "alphaMod" => c[3] = byte(c[3] as f64 * p),
                "alphaOff" => c[3] = byte(c[3] as f64 + p * 255.),
                "tint" => {
                    for x in &mut c[..3] {
                        *x = byte(*x as f64 * p + 255. * (1. - p));
                    }
                }
                "shade" => {
                    for x in &mut c[..3] {
                        *x = byte(*x as f64 * p);
                    }
                }
                "lumMod" | "lumOff" | "satMod" | "satOff" | "hueMod" | "hueOff" => {
                    let (mut h, mut s, mut l) = rgb_to_hsl(c);
                    match op.tag_name().name() {
                        "lumMod" => l *= p,
                        "lumOff" => l += p,
                        "satMod" => s *= p,
                        "satOff" => s += p,
                        "hueMod" => h *= p,
                        "hueOff" => h += number(op, "val", 0.) / 60_000.,
                        _ => {}
                    }
                    let rgb = hsl_to_rgb(h, s, l);
                    c[..3].copy_from_slice(&rgb[..3]);
                }
                "redMod" | "greenMod" | "blueMod" | "redOff" | "greenOff" | "blueOff" => {
                    let idx = if op.tag_name().name().starts_with("red") {
                        0
                    } else if op.tag_name().name().starts_with("green") {
                        1
                    } else {
                        2
                    };
                    c[idx] = byte(if op.tag_name().name().ends_with("Mod") {
                        c[idx] as f64 * p
                    } else {
                        c[idx] as f64 + 255. * p
                    });
                }
                "inv" => {
                    for x in &mut c[..3] {
                        *x = 255 - *x;
                    }
                }
                "gray" => {
                    let v =
                        byte(0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64);
                    c[..3].fill(v);
                }
                "comp" => {
                    let (h, s, l) = rgb_to_hsl(c);
                    let rgb = hsl_to_rgb(h + 180., s, l);
                    c[..3].copy_from_slice(&rgb[..3]);
                }
                _ => {}
            }
        }
        Some(c)
    }

    pub fn brush(&self, parent: Node<'_, '_>, placeholder: Option<[u8; 4]>) -> Option<Brush> {
        let node = if supported_element(parent)
            && matches!(
                parent.tag_name().name(),
                "solidFill" | "gradFill" | "noFill"
            ) {
            parent
        } else {
            parent.children().find(|n| {
                supported_element(*n)
                    && matches!(n.tag_name().name(), "solidFill" | "gradFill" | "noFill")
            })?
        };
        match node.tag_name().name() {
            "solidFill" => self
                .color(node, placeholder)
                .map(|color| Brush::Solid { color }),
            "gradFill" => {
                let stops: Vec<_> = child(node, "gsLst")?
                    .children()
                    .filter(|n| supported_element(*n))
                    .filter_map(|n| {
                        Some((
                            percent(n, "pos", 0.).clamp(0., 1.),
                            self.color(n, placeholder)?,
                        ))
                    })
                    .collect();
                if stops.is_empty() {
                    return None;
                }
                if let Some(lin) = child(node, "lin") {
                    Some(Brush::Linear {
                        stops,
                        angle: number(lin, "ang", 0.) / 60_000.,
                    })
                } else {
                    let path = child(node, "path");
                    if path.is_some_and(|p| p.attribute("path").is_some_and(|p| p != "circle")) {
                        return None;
                    }
                    let center = gradient_center(path.and_then(|n| child(n, "fillToRect")));
                    if center.iter().any(|v| !(0.0..=1.0).contains(v)) {
                        return None;
                    }
                    Some(Brush::Radial {
                        stops,
                        center,
                        radius: 0.5,
                        focal: center,
                        inner_radius: 0.,
                        transform: Box::new([1., 0., 0., 1., 0., 0.]),
                    })
                }
            }
            _ => None,
        }
    }

    pub fn style_fill(&self, reference: Node<'_, '_>) -> Option<(String, Option<[u8; 4]>)> {
        let index = number(reference, "idx", 0.) as usize;
        if index == 0 {
            return None;
        }
        let color = self.color(reference, None);
        let doc = parse(&self.xml).ok()?;
        let (list, index) = if index >= 1001 {
            ("bgFillStyleLst", index - 1001)
        } else {
            ("fillStyleLst", index - 1)
        };
        let entry = descendant(doc.root_element(), list)?
            .children()
            .filter(|n| supported_element(*n))
            .nth(index)?;
        // Preserve namespace declarations inherited from the theme root when
        // parsing this fill independently for diagnostics.
        let namespaces = entry
            .namespaces()
            .map(|ns| {
                let name = ns
                    .name()
                    .map_or("xmlns".into(), |prefix| format!("xmlns:{prefix}"));
                format!(
                    "{name}=\"{}\"",
                    ns.uri().replace('&', "&amp;").replace('"', "&quot;")
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        Some((
            format!("<fill {namespaces}>{}</fill>", &self.xml[entry.range()]),
            color,
        ))
    }

    pub fn style_has_effects(&self, reference: Node<'_, '_>) -> bool {
        let index = number(reference, "idx", 0.) as usize;
        let Some(index) = index.checked_sub(1) else {
            return false;
        };
        let Ok(doc) = parse(&self.xml) else {
            return false;
        };
        descendant(doc.root_element(), "effectStyleLst")
            .and_then(|list| list.children().filter(|n| supported_element(*n)).nth(index))
            .is_some_and(|style| {
                style.children().any(|n| {
                    supported_element(n)
                        && (matches!(n.tag_name().name(), "scene3d" | "sp3d")
                            || n.children().any(supported_element))
                })
            })
    }

    pub fn stroke(&self, node: Node<'_, '_>, placeholder: Option<[u8; 4]>) -> Option<Stroke> {
        self.stroke_over(node, placeholder, None)
    }

    pub fn stroke_over(
        &self,
        node: Node<'_, '_>,
        placeholder: Option<[u8; 4]>,
        base: Option<Stroke>,
    ) -> Option<Stroke> {
        if child(node, "noFill").is_some() {
            return None;
        }
        let paint = self
            .brush(node, placeholder)
            .or_else(|| base.as_ref().map(|s| s.paint.clone()))
            .unwrap_or(Brush::Solid {
                color: placeholder.unwrap_or([0, 0, 0, 255]),
            });
        let width = (number(
            node,
            "w",
            base.as_ref().map_or(12700., |s| s.width * 12700.),
        ) / 12700.)
            .max(0.);
        let dash = child(node, "prstDash")
            .map(|n| match n.attribute("val").unwrap_or("solid") {
                "dot" | "sysDot" => vec![width, width * 3.],
                "dash" | "sysDash" => vec![width * 4., width * 3.],
                "lgDash" => vec![width * 8., width * 3.],
                "dashDot" | "sysDashDot" => vec![width * 4., width * 3., width, width * 3.],
                "lgDashDot" => vec![width * 8., width * 3., width, width * 3.],
                "lgDashDotDot" | "sysDashDotDot" => {
                    vec![width * 8., width * 3., width, width * 3., width, width * 3.]
                }
                _ => vec![],
            })
            .or_else(|| {
                child(node, "custDash").map(|n| {
                    children(n, "ds")
                        .flat_map(|d| [percent(d, "d", 1.) * width, percent(d, "sp", 1.) * width])
                        .collect()
                })
            })
            .unwrap_or_else(|| {
                base.as_ref()
                    .map(|s| {
                        s.dash
                            .iter()
                            .map(|v| v * width / s.width.max(1e-8))
                            .collect()
                    })
                    .unwrap_or_default()
            });
        Some(Stroke {
            paint,
            width,
            cap: node
                .attribute("cap")
                .unwrap_or_else(|| base.as_ref().map_or("flat", |s| s.cap.as_str()))
                .into(),
            join: if child(node, "round").is_some() {
                "round"
            } else if child(node, "bevel").is_some() {
                "bevel"
            } else if child(node, "miter").is_some() {
                "miter"
            } else {
                base.as_ref().map_or("miter", |s| s.join.as_str())
            }
            .into(),
            dash,
            miter_limit: child(node, "miter").map_or_else(
                || base.as_ref().map_or(4., |s| s.miter_limit),
                |m| percent(m, "lim", 4.),
            ),
        })
    }

    pub fn style_stroke(&self, reference: Node<'_, '_>) -> Option<Stroke> {
        let index = (number(reference, "idx", 0.) as usize).checked_sub(1)?;
        let doc = parse(&self.xml).ok()?;
        let entry = descendant(doc.root_element(), "lnStyleLst")?
            .children()
            .filter(|n| supported_element(*n))
            .nth(index)?;
        self.stroke(entry, self.color(reference, None))
    }

    pub fn style_line_ends(&self, reference: Node<'_, '_>) -> super::line_ends::Ends {
        let mut ends = super::line_ends::Ends::default();
        if let Some(index) = (number(reference, "idx", 0.) as usize).checked_sub(1)
            && let Ok(doc) = parse(&self.xml)
            && let Some(styles) = descendant(doc.root_element(), "lnStyleLst")
            && let Some(line) = styles
                .children()
                .filter(|n| supported_element(*n))
                .nth(index)
        {
            ends.overlay(line);
        }
        ends
    }
}

fn hex(value: &str) -> Option<[u8; 4]> {
    if value.len() != 6 || !value.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&value[0..2], 16).ok()?,
        u8::from_str_radix(&value[2..4], 16).ok()?,
        u8::from_str_radix(&value[4..6], 16).ok()?,
        255,
    ])
}
fn byte(v: f64) -> u8 {
    v.round().clamp(0., 255.) as u8
}
fn preset(name: &str) -> Option<[u8; 4]> {
    let value = match name {
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "008000",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "cyan" | "aqua" => "00ffff",
        "magenta" | "fuchsia" => "ff00ff",
        "gray" => "808080",
        "silver" => "c0c0c0",
        "maroon" => "800000",
        "olive" => "808000",
        "lime" => "00ff00",
        "teal" => "008080",
        "navy" => "000080",
        "purple" => "800080",
        "orange" => "ffa500",
        "pink" => "ffc0cb",
        "brown" => "a52a2a",
        "gold" => "ffd700",
        "dkBlue" => "00008b",
        "dkRed" => "8b0000",
        "dkGreen" => "006400",
        "ltGray" => "d3d3d3",
        "dkGray" => "a9a9a9",
        "ltBlue" => "add8e6",
        "transparent" => return Some([0; 4]),
        _ => return None,
    };
    hex(value)
}
fn rgb_to_hsl(c: [u8; 4]) -> (f64, f64, f64) {
    let [r, g, b] = [c[0] as f64 / 255., c[1] as f64 / 255., c[2] as f64 / 255.];
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) / 2.;
    if d < 1e-12 {
        return (0., 0., l);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    (h * 60., d / (1. - (2. * l - 1.).abs()).max(1e-12), l)
}
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 4] {
    let s = s.clamp(0., 1.);
    let l = l.clamp(0., 1.);
    let c = (1. - (2. * l - 1.).abs()) * s;
    let h = h.rem_euclid(360.) / 60.;
    let x = c * (1. - (h % 2. - 1.).abs());
    let m = l - c / 2.;
    let rgb = match h as u8 {
        0 => [c, x, 0.],
        1 => [x, c, 0.],
        2 => [0., c, x],
        3 => [0., x, c],
        4 => [x, 0., c],
        _ => [c, 0., x],
    };
    [
        byte((rgb[0] + m) * 255.),
        byte((rgb[1] + m) * 255.),
        byte((rgb[2] + m) * 255.),
        255,
    ]
}

/// fillToRect stores four offsets, not a point. The focus is its midpoint.
pub(super) fn gradient_center(rect: Option<Node<'_, '_>>) -> [f64; 2] {
    rect.map_or([0.5, 0.5], |r| {
        [
            (1. + percent(r, "l", 0.) - percent(r, "r", 0.)) / 2.,
            (1. + percent(r, "t", 0.) - percent(r, "b", 0.)) / 2.,
        ]
    })
}
