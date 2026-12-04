use crate::ir::*;
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node};
use std::ops::Range;

/// Encode literal escape-like text and XML-forbidden controls as ST_Xstring.
pub(crate) fn encode(value: &str) -> String {
    let mut result = String::new();
    for (i, c) in value.char_indices() {
        let bytes = &value.as_bytes()[i..];
        if c == '_'
            && bytes.len() >= 7
            && bytes.starts_with(b"_x")
            && bytes[6] == b'_'
            && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
        {
            result.push_str("_x005F_");
        } else if c == '\r' || c < ' ' && c != '\t' && c != '\n' {
            result.push_str(&format!("_x{:04X}_", c as u32));
        } else {
            result.push(c);
        }
    }
    result
}

// Decode once: _x005F_x0041_ represents the literal text _x0041_. Use UTF-16
// units so adjacent escapes for a surrogate pair also produce one character.
pub(crate) fn decode(value: &str) -> String {
    let mut units = Vec::new();
    let mut remaining = value;
    while !remaining.is_empty() {
        let bytes = remaining.as_bytes();
        if bytes.len() >= 7
            && bytes.starts_with(b"_x")
            && bytes[6] == b'_'
            && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
        {
            units.push(u16::from_str_radix(&remaining[2..6], 16).unwrap());
            remaining = &remaining[7..];
        } else {
            let c = remaining.chars().next().unwrap();
            units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
            remaining = &remaining[c.len_utf8()..];
        }
    }
    String::from_utf16_lossy(&units)
}

fn child<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children()
        .find(|n| n.is_element() && n.tag_name().name() == name)
}
fn path(n: Node<'_, '_>) -> Vec<usize> {
    let mut path = Vec::new();
    let mut current = n;
    while let Some(parent) = current.parent_element() {
        path.push(
            parent
                .children()
                .filter(Node::is_element)
                .position(|n| n == current)
                .unwrap(),
        );
        current = parent;
    }
    path.reverse();
    path
}
fn at<'a>(root: Node<'a, 'a>, path: &[usize]) -> Option<Node<'a, 'a>> {
    path.iter().try_fold(root, |node, &i| {
        node.children().filter(Node::is_element).nth(i)
    })
}
fn points(n: Node<'_, '_>) -> Result<Vec<Option<String>>> {
    let count = n
        .attribute("ptCount")
        .or_else(|| child(n, "ptCount").and_then(|c| c.attribute("val")))
        .or_else(|| {
            n.parent_element()
                .filter(|p| p.tag_name().name() == "multiLvlStrCache")
                .and_then(|p| child(p, "ptCount"))
                .and_then(|c| c.attribute("val"))
        })
        .map(str::parse::<usize>)
        .transpose()?
        .unwrap_or(0);
    ensure!(count <= 100_000, "chart data has too many points");
    let mut values = vec![None; count];
    for p in n
        .children()
        .filter(|n| n.has_tag_name((n.tag_name().namespace().unwrap_or(""), "pt")))
    {
        let i: usize = p
            .attribute("idx")
            .context("chart point has no index")?
            .parse()?;
        ensure!(i < 100_000, "chart point index exceeds the limit");
        values.resize(values.len().max(i + 1), None);
        values[i] = child(p, "v").unwrap_or(p).text().map(decode);
    }
    Ok(values)
}

pub(crate) fn read(xml: &str) -> Result<Vec<ChartData>> {
    let doc = Document::parse(xml)?;
    doc.descendants()
        .filter(|n| n.is_element())
        .filter(|n| {
            matches!(
                n.tag_name().name(),
                "numCache" | "strCache" | "numLit" | "strLit" | "multiLvlStrCache"
            ) || n.tag_name().name() == "lvl"
                && n.parent_element()
                    .is_some_and(|p| matches!(p.tag_name().name(), "numDim" | "strDim"))
        })
        .map(|n| {
            let parent = n.parent_element().unwrap();
            let numeric =
                n.tag_name().name().starts_with("num") || parent.tag_name().name() == "numDim";
            let values = if n.tag_name().name() == "multiLvlStrCache" {
                ChartValues::Categories(
                    n.children()
                        .filter(|n| n.is_element() && n.tag_name().name() == "lvl")
                        .map(points)
                        .collect::<Result<_>>()?,
                )
            } else if numeric {
                ChartValues::Numbers(
                    points(n)?
                        .into_iter()
                        .map(|v| {
                            v.and_then(|s| s.parse::<f64>().ok())
                                .filter(|v| v.is_finite())
                        })
                        .collect(),
                )
            } else {
                ChartValues::Strings(points(n)?)
            };
            let role = if n.tag_name().name() == "lvl" {
                parent.attribute("type").unwrap_or("val").to_string()
            } else {
                n.ancestors()
                    .skip(1)
                    .find(|a| {
                        a.is_element()
                            && !matches!(
                                a.tag_name().name(),
                                "numRef" | "strRef" | "multiLvlStrRef"
                            )
                    })
                    .map_or("data", |a| a.tag_name().name())
                    .to_string()
            };
            Ok(ChartData {
                path: path(n),
                role,
                level: (n.tag_name().name() == "lvl").then(|| {
                    parent
                        .children()
                        .filter(|c| c.is_element() && c.tag_name().name() == "lvl")
                        .position(|c| c == n)
                        .unwrap()
                }),
                by_row: child(parent, "f").and_then(|f| f.attribute("dir")) == Some("row"),
                formula: child(parent, "f").and_then(|f| f.text()).map(str::to_owned),
                format_code: child(n, "formatCode")
                    .and_then(|f| f.text())
                    .or_else(|| n.attribute("formatCode"))
                    .map(str::to_owned),
                values,
            })
        })
        .collect()
}

fn render(n: Node<'_, '_>, data: &ChartData) -> Result<String> {
    let ns = n.tag_name().namespace().unwrap_or("");
    let extended = ns == "http://schemas.microsoft.com/office/drawing/2014/chartex";
    let prefix = n.lookup_prefix(ns).unwrap_or("");
    let prefix = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}:")
    };
    let tag = format!("{prefix}{}", n.tag_name().name());
    let levels = match &data.values {
        ChartValues::Numbers(v) => {
            ensure!(
                v.iter().flatten().all(|v| v.is_finite()),
                "chart values must be finite"
            );
            vec![
                v.iter()
                    .map(|v| v.map(|v| v.to_string()))
                    .collect::<Vec<_>>(),
            ]
        }
        ChartValues::Strings(v) => vec![v.clone()],
        ChartValues::Categories(v) => v.clone(),
    };
    let count = levels.iter().map(Vec::len).max().unwrap_or(0);
    ensure!(count <= 100_000, "chart data has too many points");
    let namespaces = n
        .namespaces()
        .map(|ns| {
            format!(
                " xmlns{}=\"{}\"",
                ns.name().map_or(String::new(), |p| format!(":{p}")),
                super::escape(ns.uri())
            )
        })
        .collect::<String>();
    let attrs = attributes(n, &["ptCount", "formatCode"]);
    let mut xml = if extended {
        format!(
            "<{tag}{namespaces}{attrs} ptCount=\"{count}\"{}>",
            data.format_code.as_ref().map_or(String::new(), |s| format!(
                " formatCode=\"{}\"",
                super::escape(s)
            ))
        )
    } else {
        format!("<{tag}{namespaces}{attrs}>")
    };
    if !extended {
        if let Some(format) = &data.format_code {
            xml.push_str(&format!(
                "<{prefix}formatCode>{}</{prefix}formatCode>",
                super::escape(format)
            ));
        }
        xml.push_str(&format!("<{prefix}ptCount val=\"{count}\"/>"));
    }
    let multi = matches!(data.values, ChartValues::Categories(_));
    let original_levels = if multi {
        n.children()
            .filter(|c| c.is_element() && c.tag_name().name() == "lvl")
            .collect::<Vec<_>>()
    } else {
        vec![n]
    };
    let original_attributes: std::collections::BTreeMap<_, _> = original_levels
        .into_iter()
        .enumerate()
        .flat_map(|(level, n)| {
            n.children()
                .filter(|p| p.is_element() && p.tag_name().name() == "pt")
                .filter_map(move |p| {
                    Some((
                        (level, p.attribute("idx")?.parse::<usize>().ok()?),
                        attributes(p, &["idx"]),
                    ))
                })
        })
        .collect();
    for (level_index, level) in levels.into_iter().enumerate() {
        if multi {
            xml.push_str(&format!("<{prefix}lvl>"));
        }
        for (i, value) in level.into_iter().enumerate() {
            if let Some(value) = value {
                let value = super::escape(&if matches!(data.values, ChartValues::Numbers(_)) {
                    value
                } else {
                    encode(&value)
                });
                let body = if extended {
                    value
                } else {
                    format!("<{prefix}v>{value}</{prefix}v>")
                };
                let attrs = original_attributes
                    .get(&(level_index, i))
                    .map_or("", String::as_str);
                xml.push_str(&format!(
                    "<{prefix}pt idx=\"{i}\"{attrs}>{body}</{prefix}pt>"
                ));
            }
        }
        if multi {
            xml.push_str(&format!("</{prefix}lvl>"));
        }
    }
    for extension in n.children().filter(|c| {
        c.is_element() && !matches!(c.tag_name().name(), "pt" | "ptCount" | "formatCode" | "lvl")
    }) {
        xml.push_str(&n.document().input_text()[extension.range()]);
    }
    xml.push_str(&format!("</{tag}>"));
    Ok(xml)
}

fn attributes(n: Node<'_, '_>, exclude: &[&str]) -> String {
    n.attributes()
        .filter(|a| !exclude.contains(&a.name()))
        .map(|a| {
            let prefix = a
                .namespace()
                .and_then(|ns| n.lookup_prefix(ns))
                .map_or(String::new(), |p| format!("{p}:"));
            let name = format!("{prefix}{}", a.name());
            format!(" {name}=\"{}\"", super::escape(a.value()))
        })
        .collect()
}

pub(crate) fn apply(xml: &str, mut edits: Vec<(Range<usize>, String)>) -> Result<String> {
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    ensure!(
        edits.windows(2).all(|w| w[0].0.end <= w[1].0.start),
        "overlapping chart edits"
    );
    let mut result = xml.to_string();
    for (range, value) in edits.into_iter().rev() {
        result.replace_range(range, &value);
    }
    Ok(result)
}

pub(crate) fn materialize(chart: &Chart) -> Result<ChartSource> {
    let mut source = chart.source.clone();
    let root_index = source
        .parts
        .iter()
        .position(|p| p.path == source.root)
        .context("chart root is missing")?;
    let xml = String::from_utf8(source.parts[root_index].data.clone())?;
    let xml = xml.as_str();
    let previous = read(xml)?;
    ensure!(
        previous.len() == chart.data.len(),
        "chart data cache structure changed"
    );
    let mut desired = chart.data.clone();
    for (old, new) in previous.iter().zip(&desired) {
        ensure!(
            old.path == new.path
                && old.role == new.role
                && old.level == new.level
                && old.by_row == new.by_row,
            "chart data identity changed"
        );
        ensure!(
            std::mem::discriminant(&old.values) == std::mem::discriminant(&new.values),
            "chart data type changed"
        );
        if let ChartValues::Numbers(values) = &new.values {
            ensure!(
                values.iter().flatten().all(|v| v.is_finite()),
                "chart values must be finite"
            );
        }
    }
    if previous
        .iter()
        .zip(&desired)
        .any(|(old, new)| old.formula.is_some() && old.values != new.values)
    {
        let doc = Document::parse(xml)?;
        let external = doc
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "externalData");
        let id =
            external.and_then(|n| n.attributes().find(|a| a.name() == "id").map(|a| a.value()));
        if let Some(id) = id {
            let r = source.parts[root_index]
                .relationships
                .iter()
                .find(|r| r.id == id)
                .context("chart workbook relationship is missing")?;
            ensure!(
                !r.external,
                "cannot update a linked chart workbook; embed it before editing its data"
            );
            let index = source
                .parts
                .iter()
                .position(|p| p.path == r.target)
                .context("chart workbook part is missing")?;
            let date1904 = child(doc.root_element(), "date1904")
                .and_then(|n| n.attribute("val"))
                .is_some_and(|v| matches!(v, "1" | "true"));
            source.parts[index].data = super::super::read::update_chart_workbook(
                &source.parts[index].data,
                &previous,
                &mut desired,
                date1904,
            )?;
        }
    }
    let doc = Document::parse(xml)?;
    let mut edits = Vec::new();
    for (old, new) in previous.iter().zip(&desired) {
        ensure!(
            old.path == new.path && old.role == new.role,
            "chart data identity changed"
        );
        if old == new {
            continue;
        }
        let n = at(doc.root_element(), &new.path).context("chart data path is missing")?;
        edits.push((n.range(), render(n, new)?));
        ensure!(
            old.formula == new.formula,
            "changing chart workbook formulas is not supported"
        );
    }
    source.parts[root_index].data = apply(xml, edits)?.into_bytes();
    Ok(source)
}
