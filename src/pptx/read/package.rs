use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

const MAX_PART: u64 = 64 * 1024 * 1024;
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const RELATIONSHIP_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    "http://purl.oclc.org/ooxml/officeDocument/relationships",
];

pub(super) struct Package {
    parts: BTreeMap<String, Vec<u8>>,
    content_types: BTreeMap<String, String>,
    default_content_types: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub(super) struct Relationship {
    pub kind: String,
    pub target: String,
    pub external: bool,
}

impl Relationship {
    pub fn is_type(&self, kind: &str) -> bool {
        RELATIONSHIP_NAMESPACES
            .iter()
            .any(|ns| self.kind.strip_prefix(ns).and_then(|s| s.strip_prefix('/')) == Some(kind))
    }
}

pub(super) type Relationships = BTreeMap<String, Relationship>;

impl Package {
    pub(super) fn from_chart(source: &crate::ir::ChartSource) -> Result<Self> {
        let mut package = Self {
            parts: BTreeMap::new(),
            content_types: BTreeMap::new(),
            default_content_types: BTreeMap::new(),
        };
        ensure!(source.parts.len() <= 512, "chart has too many dependencies");
        let mut total = 0u64;
        for part in &source.parts {
            let key = part_key(&part.path)?;
            total += part.data.len() as u64;
            ensure!(
                part.data.len() as u64 <= MAX_PART && total <= MAX_PACKAGE,
                "chart dependencies exceed the package limits"
            );
            ensure!(
                package
                    .parts
                    .insert(key.clone(), part.data.clone())
                    .is_none(),
                "duplicate chart dependency"
            );
            package
                .content_types
                .insert(key.clone(), part.content_type.clone());
            let (dir, name) = key.rsplit_once('/').unwrap_or(("", &key));
            let rel_path = if dir.is_empty() {
                format!("_rels/{name}.rels")
            } else {
                format!("{dir}/_rels/{name}.rels")
            };
            let mut xml = String::from(
                "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
            );
            for r in &part.relationships {
                let target = if r.external {
                    r.target.clone()
                } else {
                    format!("/{}", r.target)
                };
                let escape = crate::pptx::xml::escape_attribute;
                xml.push_str(&format!(
                    "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{}/>",
                    escape(&r.id),
                    escape(&r.kind),
                    escape(&target),
                    if r.external {
                        " TargetMode=\"External\""
                    } else {
                        ""
                    }
                ));
            }
            xml.push_str("</Relationships>");
            package.parts.insert(rel_path, xml.into_bytes());
        }
        Ok(package)
    }

    pub fn new(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() as u64 <= MAX_PACKAGE,
            "PPTX exceeds the 256 MiB input limit"
        );
        let mut zip =
            zip::ZipArchive::new(Cursor::new(bytes)).context("input is not a PPTX ZIP package")?;
        ensure!(zip.len() <= 20_000, "PPTX contains too many parts");
        let mut parts = BTreeMap::new();
        let mut total = 0;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_owned();
            if name
                .strip_prefix("[trash]/")
                .and_then(|s| s.strip_suffix(".dat"))
                .is_some_and(|s| s.len() == 4 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                continue;
            }
            let key = if name == "[Content_Types].xml" {
                name.to_ascii_lowercase()
            } else {
                part_key(&name)?
            };
            ensure!(entry.size() <= MAX_PART, "PPTX part exceeds 64 MiB: {name}");
            let mut data = Vec::new();
            entry.by_ref().take(MAX_PART + 1).read_to_end(&mut data)?;
            ensure!(
                data.len() as u64 <= MAX_PART,
                "PPTX part exceeds 64 MiB: {name}"
            );
            total += data.len() as u64;
            ensure!(total <= MAX_PACKAGE, "expanded PPTX exceeds 256 MiB");
            ensure!(
                parts.insert(key, data).is_none(),
                "duplicate PPTX part: {name}"
            );
        }
        let mut package = Self {
            parts,
            content_types: BTreeMap::new(),
            default_content_types: BTreeMap::new(),
        };
        if package.parts.contains_key("[content_types].xml") {
            let xml = package.xml("[content_types].xml")?;
            let doc = parse(&xml)?;
            for entry in children(doc.root_element(), "Override") {
                if let (Some(name), Some(kind)) =
                    (entry.attribute("PartName"), entry.attribute("ContentType"))
                {
                    let name = name
                        .strip_prefix('/')
                        .context("invalid content type part name")?;
                    package.content_types.insert(part_key(name)?, kind.into());
                }
            }
            for entry in children(doc.root_element(), "Default") {
                if let (Some(extension), Some(kind)) =
                    (entry.attribute("Extension"), entry.attribute("ContentType"))
                {
                    package
                        .default_content_types
                        .insert(extension.to_ascii_lowercase(), kind.into());
                }
            }
        }
        Ok(package)
    }

    pub fn content_type(&self, path: &str) -> Option<&str> {
        self.content_types
            .get(&path.to_ascii_lowercase())
            .or_else(|| {
                let name = path.rsplit('/').next()?;
                self.default_content_types
                    .get(&name.rsplit_once('.')?.1.to_ascii_lowercase())
            })
            .map(String::as_str)
    }

    pub fn data(&self, path: &str) -> Result<&[u8]> {
        self.parts
            .get(&path.to_ascii_lowercase())
            .map(Vec::as_slice)
            .with_context(|| format!("missing PPTX part: {path}"))
    }

    pub fn xml(&self, path: &str) -> Result<String> {
        super::mce::preprocess(self.xml_text(path)?)
            .with_context(|| format!("invalid XML part: {path}"))
    }

    pub fn xml_text(&self, path: &str) -> Result<String> {
        let data = self.data(path)?;
        ensure!(
            data.len() <= 16 * 1024 * 1024,
            "XML part exceeds 16 MiB: {path}"
        );
        if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
            ensure!(data.len() % 2 == 0, "invalid UTF-16 XML: {path}");
            let le = data[0] == 0xff;
            let units: Vec<_> = data[2..]
                .chunks_exact(2)
                .map(|c| {
                    if le {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                })
                .collect();
            return String::from_utf16(&units)
                .with_context(|| format!("invalid XML encoding: {path}"));
        }
        Ok(std::str::from_utf8(data)
            .with_context(|| format!("invalid XML encoding: {path}"))?
            .to_owned())
    }

    pub fn relationships(&self, part: &str) -> Result<Relationships> {
        let (dir, name) = part.rsplit_once('/').map_or(("", part), |(d, n)| (d, n));
        let path = if dir.is_empty() {
            format!("_rels/{name}.rels")
        } else {
            format!("{dir}/_rels/{name}.rels")
        };
        if !self.parts.contains_key(&path.to_ascii_lowercase()) {
            return Ok(BTreeMap::new());
        }
        let xml = self.xml(&path)?;
        let document = parse(&xml)?;
        let mut out = BTreeMap::new();
        for node in children(document.root_element(), "Relationship") {
            let id = node.attribute("Id").context("relationship has no Id")?;
            let kind = node
                .attribute("Type")
                .context("relationship has no Type")?
                .to_owned();
            let target = node
                .attribute("Target")
                .context("relationship has no Target")?;
            let external = node.attribute("TargetMode") == Some("External");
            let target = if external {
                target.into()
            } else {
                resolve_target(part, target)?
            };
            ensure!(
                out.insert(
                    id.into(),
                    Relationship {
                        kind,
                        target,
                        external
                    }
                )
                .is_none(),
                "duplicate relationship {id} in {path}"
            );
        }
        Ok(out)
    }
}

pub(super) fn related(rels: &Relationships, kind: &str) -> Option<String> {
    rels.values()
        .find(|r| !r.external && r.is_type(kind))
        .map(|r| r.target.clone())
}

pub(super) fn parse(xml: &str) -> Result<Document<'_>> {
    Ok(Document::parse_with_options(
        xml,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 1_000_000,
            ..Default::default()
        },
    )?)
}

pub(super) fn children<'a, 'b>(
    node: Node<'a, 'b>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children()
        .filter(move |n| supported_element(*n) && n.tag_name().name() == name)
}

pub(super) fn supported_element(node: Node<'_, '_>) -> bool {
    // Reading a saved diagram drawing does not implement the DiagramML layout
    // engine. Keep these namespaces out of mce::understood so a cached import
    // cannot cause an unsupported AlternateContent choice to replace a fallback.
    node.is_element()
        && node
            .tag_name()
            .namespace()
            .is_none_or(|ns| super::mce::understood(ns) || ns == super::diagram::DRAWING)
}

pub(super) fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children()
        .find(|n| supported_element(*n) && n.tag_name().name() == name)
}

pub(super) fn descendant<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.descendants()
        .find(|n| supported_element(*n) && n.tag_name().name() == name)
}

pub(super) fn rel_id<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| {
            a.name() == name
                && a.namespace()
                    .is_some_and(|ns| RELATIONSHIP_NAMESPACES.contains(&ns))
        })
        .map(|a| a.value())
}

pub(super) fn number(node: Node<'_, '_>, name: &str, default: f64) -> f64 {
    node.attribute(name).and_then(scalar).unwrap_or(default)
}

pub(super) fn scalar(value: &str) -> Option<f64> {
    value
        .trim_matches([' ', '\t', '\r', '\n'])
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

// Coordinates use EMU; text spacing uses hundredths of a point. Only
// schema types that include ST_UniversalMeasure accept explicit units.
pub(super) fn measure(value: &str, units_per_point: f64) -> Option<f64> {
    let value = value.trim_matches([' ', '\t', '\r', '\n']);
    for (suffix, factor) in [
        ("pt", 1.),
        ("in", 72.),
        ("cm", 72. / 2.54),
        ("mm", 72. / 25.4),
        ("pc", 12.),
        ("pi", 12.),
    ] {
        if let Some(value) = value.strip_suffix(suffix) {
            return scalar(value).map(|n| n * factor).filter(|v| v.is_finite());
        }
    }
    scalar(value).map(|n| n / units_per_point)
}

pub(super) fn coordinate(node: Node<'_, '_>, name: &str, default: f64) -> f64 {
    node.attribute(name)
        .and_then(|s| measure(s, 12700.))
        .unwrap_or(default)
}

pub(super) fn boolean(node: Node<'_, '_>, name: &str, default: bool) -> bool {
    node.attribute(name).map_or(default, |v| {
        matches!(v.trim_matches([' ', '\t', '\r', '\n']), "1" | "true" | "on")
    })
}

pub(super) fn percent(node: Node<'_, '_>, name: &str, default: f64) -> f64 {
    node.attribute(name)
        .and_then(|s| {
            let s = s.trim_matches([' ', '\t', '\r', '\n']);
            if let Some(s) = s.strip_suffix('%') {
                scalar(s).map(|v| v / 100.)
            } else {
                scalar(s).map(|v| v / 100_000.)
            }
        })
        .filter(|x| x.is_finite())
        .unwrap_or(default)
}

// OPC retains ASCII escapes in ZIP names and decodes only non-ASCII characters.
fn decode_path(value: &str) -> Result<String> {
    let mut out = Vec::new();
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hi = bytes.next().context("invalid package URI escape")?;
            let lo = bytes.next().context("invalid package URI escape")?;
            let decoded = (hi as char)
                .to_digit(16)
                .zip((lo as char).to_digit(16))
                .map(|(h, l)| (16 * h + l) as u8)
                .context("invalid package URI escape")?;
            if decoded.is_ascii() {
                out.extend_from_slice(&[b'%', hi, lo]);
            } else {
                out.push(decoded);
            }
        } else {
            out.push(byte);
        }
    }
    let path = String::from_utf8(out).context("package URI is not UTF-8")?;
    ensure!(
        path.chars().all(|c| c.is_ascii_alphanumeric()
            || "-._~!$&'()*+,;=:@/%".contains(c)
            || matches!(c as u32, 0xA0..=0xD7FF | 0xF900..=0xFDCF | 0xFDF0..=0xFFEF | 0xE1000..=0xEFFFD)
            || ((0x10000..=0xDFFFD).contains(&(c as u32)) && c as u32 & 0xFFFF <= 0xFFFD)),
        "invalid package URI path: {value}"
    );
    Ok(path)
}

fn part_key(name: &str) -> Result<String> {
    let path = decode_path(name)?;
    ensure!(
        path.split('/').all(|s| !s.is_empty() && !s.ends_with('.')),
        "invalid PPTX part name: {name}"
    );
    for (i, _) in path.match_indices('%') {
        let byte = u8::from_str_radix(&path[i + 1..i + 3], 16)?;
        ensure!(
            !byte.is_ascii_alphanumeric() && !b"-._~/\\".contains(&byte),
            "invalid escape in PPTX part name: {name}"
        );
    }
    Ok(path.to_ascii_lowercase())
}

fn resolve_target(base: &str, target: &str) -> Result<String> {
    ensure!(
        !target.starts_with("//") && !target.split('/').next().unwrap_or("").contains(':'),
        "invalid internal relationship target: {target}"
    );
    let target = decode_path(target)?;
    let path = if target.is_empty() {
        base.to_owned()
    } else if let Some(path) = target.strip_prefix('/') {
        path.to_owned()
    } else if let Some((dir, _)) = base.rsplit_once('/') {
        format!("{dir}/{target}")
    } else {
        target
    };
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => {
                // RFC 3986 removes parent segments even at the package root.
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    if path.ends_with("/.") || path.ends_with("/..") {
        parts.push("");
    }
    part_key(&parts.join("/"))
}
