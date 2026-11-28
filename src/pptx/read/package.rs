use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};

const MAX_PART: u64 = 64 * 1024 * 1024;
const MAX_PACKAGE: u64 = 256 * 1024 * 1024;

pub(super) struct Package {
    parts: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, Clone)]
pub(super) struct Relationship {
    pub kind: String,
    pub target: String,
    pub external: bool,
}

pub(super) type Relationships = BTreeMap<String, Relationship>;

impl Package {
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
            ensure!(
                !name.starts_with('/') && normalize("", &name)? == name,
                "invalid PPTX part name: {name}"
            );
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
                parts.insert(name.clone(), data).is_none(),
                "duplicate PPTX part: {name}"
            );
        }
        Ok(Self { parts })
    }

    pub fn data(&self, path: &str) -> Result<&[u8]> {
        self.parts
            .get(path)
            .map(Vec::as_slice)
            .with_context(|| format!("missing PPTX part: {path}"))
    }

    pub fn xml(&self, path: &str) -> Result<String> {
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
        if !self.parts.contains_key(&path) {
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
                normalize(dir, &decode_uri(target)?)?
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
        .find(|r| !r.external && r.kind.rsplit('/').next() == Some(kind))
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
        .filter(move |n| n.is_element() && n.tag_name().name() == name)
}

pub(super) fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

pub(super) fn descendant<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}

pub(super) fn rel_id<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| {
            a.name() == name
                && a.namespace()
                    .is_some_and(|ns| ns.ends_with("/relationships"))
        })
        .map(|a| a.value())
}

pub(super) fn number(node: Node<'_, '_>, name: &str, default: f64) -> f64 {
    node.attribute(name)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|x| x.is_finite())
        .unwrap_or(default)
}

pub(super) fn boolean(node: Node<'_, '_>, name: &str, default: bool) -> bool {
    node.attribute(name)
        .map_or(default, |v| matches!(v, "1" | "true" | "on"))
}

pub(super) fn percent(node: Node<'_, '_>, name: &str, default: f64) -> f64 {
    node.attribute(name)
        .and_then(|s| {
            if let Some(s) = s.strip_suffix('%') {
                s.parse::<f64>().ok().map(|v| v / 100.)
            } else {
                s.parse::<f64>().ok().map(|v| v / 100_000.)
            }
        })
        .filter(|x| x.is_finite())
        .unwrap_or(default)
}

fn decode_uri(value: &str) -> Result<String> {
    let mut out = Vec::new();
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hi = bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .context("invalid relationship URI escape")?;
            let lo = bytes
                .next()
                .and_then(|b| (b as char).to_digit(16))
                .context("invalid relationship URI escape")?;
            out.push((16 * hi + lo) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).context("relationship URI is not UTF-8")
}

fn normalize(base: &str, target: &str) -> Result<String> {
    ensure!(
        !target.contains(['\\', '\0', '?', '#']),
        "invalid internal relationship target: {target}"
    );
    let mut parts: Vec<_> = if target.starts_with('/') {
        Vec::new()
    } else {
        base.split('/').filter(|p| !p.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    bail!("relationship escapes the PPTX package: {target}");
                }
            }
            _ => {
                ensure!(!part.contains(':'), "invalid package path: {target}");
                parts.push(part);
            }
        }
    }
    ensure!(!parts.is_empty(), "empty relationship target");
    Ok(parts.join("/"))
}
