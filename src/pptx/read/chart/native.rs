use super::*;
use std::collections::BTreeSet;
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub(super) fn capture(
    ctx: &Context<'_>,
    root: &str,
    relationship_type: &str,
    xml: &str,
    bounds: Rect,
    preview: Vec<Element>,
) -> Result<Element> {
    let xml = preserve_color_map(ctx, xml)?;
    let xml = xml.as_str();
    let (theme, theme_rels) = ctx.theme.chart_override(ctx.package)?;
    let mut parts = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![(root.to_string(), relationship_type.to_string())];
    pending.extend(
        theme_rels
            .values()
            .filter(|r| !r.external)
            .map(|r| (r.target.clone(), r.kind.clone())),
    );
    while let Some((path, kind)) = pending.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        ensure!(seen.len() <= 512, "chart has too many dependencies");
        let relationships = ctx.package.relationships(&path)?;
        for rel in relationships.values().filter(|r| !r.external) {
            pending.push((rel.target.clone(), rel.kind.clone()));
        }
        let content_type = ctx
            .package
            .content_type(&path)
            .map(str::to_owned)
            .unwrap_or_else(|| content_type(&path, &kind));
        parts.push(ChartPart {
            data: if path == root {
                xml.as_bytes().to_vec()
            } else {
                ctx.package.data(&path)?.to_vec()
            },
            path,
            content_type,
            relationships: relationships
                .into_iter()
                .map(|(id, r)| ChartRelationship {
                    id,
                    kind: r.kind,
                    target: r.target,
                    external: r.external,
                })
                .collect(),
        });
    }
    // Resolve inheritance into a complete chart-local theme, including script
    // fonts and the format scheme's image dependencies.
    let root_part = parts.iter_mut().find(|p| p.path == root).unwrap();
    let theme_path = if let Some(rel) = root_part
        .relationships
        .iter()
        .find(|r| r.kind.ends_with("/themeOverride"))
    {
        rel.target.clone()
    } else {
        let path = format!("{root}.theme.xml");
        let mut id = "typptxTheme".to_string();
        while root_part.relationships.iter().any(|r| r.id == id) {
            id.push('_');
        }
        root_part.relationships.push(ChartRelationship {
            id,
            kind: format!("{R}/themeOverride"),
            target: path.clone(),
            external: false,
        });
        path
    };
    parts.retain(|p| p.path != theme_path);
    parts.push(ChartPart {
        path: theme_path,
        content_type: "application/vnd.openxmlformats-officedocument.themeOverride+xml".into(),
        data: theme.into_bytes(),
        relationships: theme_rels
            .into_iter()
            .map(|(id, r)| ChartRelationship {
                id,
                kind: r.kind,
                target: r.target,
                external: r.external,
            })
            .collect(),
    });
    let doc = parse(xml)?;
    let data = crate::pptx::chart::data::read(xml)?;
    Ok(Element::Chart(Box::new(Chart {
        bounds,
        preview,
        data,
        source: ChartSource {
            root: root.into(),
            relationship_type: relationship_type.into(),
            namespace: doc
                .root_element()
                .tag_name()
                .namespace()
                .unwrap_or("")
                .into(),
            parts,
        },
    })))
}

fn content_type(path: &str, kind: &str) -> String {
    if kind.ends_with("/chartEx") {
        return "application/vnd.ms-office.chartex+xml".into();
    }
    if kind.ends_with("/chart") {
        return "application/vnd.openxmlformats-officedocument.drawingml.chart+xml".into();
    }
    if path.ends_with(".xlsx") {
        return "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into();
    }
    match path.rsplit('.').next().unwrap_or("") {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        _ => "application/xml",
    }
    .into()
}

fn preserve_color_map(ctx: &Context<'_>, xml: &str) -> Result<String> {
    let doc = parse(xml)?;
    let root = doc.root_element();
    if child(root, "clrMapOvr").is_some() {
        return Ok(xml.into());
    }
    let mut attrs = String::new();
    let mut different = false;
    for (key, default) in [
        ("bg1", "lt1"),
        ("tx1", "dk1"),
        ("bg2", "lt2"),
        ("tx2", "dk2"),
        ("accent1", "accent1"),
        ("accent2", "accent2"),
        ("accent3", "accent3"),
        ("accent4", "accent4"),
        ("accent5", "accent5"),
        ("accent6", "accent6"),
        ("hlink", "hlink"),
        ("folHlink", "folHlink"),
    ] {
        let value = ctx.theme.map.get(key).map_or(default, String::as_str);
        different |= value != default;
        attrs.push_str(&format!(
            " {key}=\"{}\"",
            crate::pptx::xml::escape_attribute(value)
        ));
    }
    if !different {
        return Ok(xml.into());
    }
    let ns = root.tag_name().namespace().unwrap_or("");
    let offset = if ns == extended::NS {
        child(root, "extLst").map_or_else(
            || xml[..root.range().end].rfind("</").unwrap(),
            |n| n.range().start,
        )
    } else {
        root.children()
            .find(|n| {
                n.is_element()
                    && matches!(n.tag_name().name(), "pivotSource" | "protection" | "chart")
            })
            .context("chart has no body")?
            .range()
            .start
    };
    let element = format!("<clrMapOvr xmlns=\"{ns}\"{attrs}/>");
    crate::pptx::xml::apply_edits(xml, vec![(offset..offset, element)])
}
