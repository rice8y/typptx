//! Write native charts and their dependency graph without flattening their data.
pub(crate) mod data;

use super::*;
use anyhow::Context;
use ooxmlsdk::parts::extended_part::ExtendedPart;
use std::collections::BTreeMap;

pub(crate) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Rebuild the vector display from the same native data used for PPTX export.
pub(crate) fn refreshed(chart: &Chart) -> Result<Chart> {
    let source = data::materialize(chart)?;
    let preview = super::read::chart_preview(&source, chart.bounds)?;
    let root = source
        .parts
        .iter()
        .find(|p| p.path == source.root)
        .context("chart root is missing")?;
    let data = data::read(std::str::from_utf8(&root.data)?)?;
    Ok(Chart {
        bounds: chart.bounds,
        source,
        data,
        preview,
    })
}

fn dependencies(
    source: &ChartSource,
    path: &str,
    part: &ExtendedPart,
    doc: &mut PresentationDocument,
    imported: &mut BTreeMap<String, ExtendedPart>,
    media: &mut Media,
) -> Result<()> {
    let input = source
        .parts
        .iter()
        .find(|p| p.path == path)
        .with_context(|| format!("missing chart dependency: {path}"))?;
    part.set_data(doc, input.data.clone())?;
    media.charts.push((part.clone(), input.data.clone()));
    for r in &input.relationships {
        if r.external {
            part.add_external_relationship(doc, &r.id, &r.kind, &r.target)?;
        } else if let Some(existing) = imported.get(&r.target) {
            part.create_relationship_to_part_with_id(doc, existing.clone(), &r.id)?;
        } else {
            let child = source
                .parts
                .iter()
                .find(|p| p.path == r.target)
                .with_context(|| format!("missing chart dependency: {}", r.target))?;
            let extension = format!(".{}", child.path.rsplit('.').next().unwrap_or("xml"));
            let child_part = part.add_extended_part_with_id(
                doc,
                &r.kind,
                child.content_type.clone(),
                extension,
                &r.id,
            )?;
            imported.insert(r.target.clone(), child_part.clone());
            dependencies(source, &r.target, &child_part, doc, imported, media)?;
        }
    }
    Ok(())
}

pub(super) fn write<P: SdkPart>(
    chart: &Chart,
    id: usize,
    doc: &mut PresentationDocument,
    slide: &P,
    media: &mut Media,
) -> Result<p::ShapeTreeChoice> {
    let source = data::materialize(chart)?;
    let root = source
        .parts
        .iter()
        .find(|p| p.path == source.root)
        .context("chart has no root part")?;
    let part = slide.add_extended_part(
        doc,
        &source.relationship_type,
        root.content_type.clone(),
        ".xml",
    )?;
    let mut imported = BTreeMap::from([(source.root.clone(), part.clone())]);
    dependencies(&source, &source.root, &part, doc, &mut imported, media)?;
    let relationship_id = slide.get_id_of_part(doc, &part)?.to_owned();
    use ooxmlsdk::{common::XmlNamespace as N, namespaces::XmlKnownNamespace as K};
    let reference =
        if source.namespace == "http://schemas.microsoft.com/office/drawing/2014/chartex" {
            a::GraphicDataChoice::ExtendedChartReference(ooxmlsdk::schemas::cx::RelId {
                xmlns: vec![N::known(K::Cx)],
                r_id: relationship_id,
            })
        } else {
            a::GraphicDataChoice::ChartReference(ooxmlsdk::schemas::c::ChartReference {
                xmlns: vec![N::known(K::C)],
                id: relationship_id,
            })
        };
    let t = drawing::transform(chart.bounds);
    Ok(p::ShapeTreeChoice::GraphicFrame(Box::new(
        p::GraphicFrame {
            non_visual_graphic_frame_properties: Box::new(p::NonVisualGraphicFrameProperties {
                non_visual_drawing_properties: Box::new(drawing::properties(
                    id,
                    format!("Chart {id}"),
                    None,
                )),
                ..Default::default()
            }),
            transform: Box::new(p::Transform {
                offset: t.offset,
                extents: t.extents,
                ..Default::default()
            }),
            graphic: Box::new(a::Graphic {
                graphic_data: a::GraphicData {
                    uri: source.namespace.clone(),
                    graphic_data_choice: vec![reference],
                },
                ..Default::default()
            }),
            ..Default::default()
        },
    )))
}
