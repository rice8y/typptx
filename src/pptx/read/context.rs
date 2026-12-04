//! Relationship, theme, image, and diagnostic services during import.
use super::*;

impl Context<'_> {
    pub(super) fn issue(&mut self, code: &str, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            page: self.page,
            source_id: self.source.clone(),
            code: code.into(),
            message: message.into(),
            element: Some(self.part.clone()),
            source: None,
            span: None,
        });
    }
    pub(super) fn check_gradient(&mut self, node: Node<'_, '_>) {
        if let Some(path) = child(node, "gradFill")
            .or_else(|| (node.tag_name().name() == "gradFill").then_some(node))
            .and_then(|n| child(n, "path"))
        {
            if path.attribute("path").is_some_and(|p| p != "circle") {
                self.issue(
                    "unsupported_pptx_gradient",
                    "Non-circular path gradients cannot be represented by a native Typst radial fill and are omitted.",
                );
            }
            if theme::gradient_center(child(path, "fillToRect"))
                .iter()
                .any(|v| !(0.0..=1.0).contains(v))
            {
                self.issue("unsupported_pptx_gradient", "A path-gradient focus outside the frame is unsupported by native Typst gradients; the fill is omitted without moving its focus.");
            }
        }
    }
    pub(super) fn style_brush(&mut self, reference: Node<'_, '_>) -> Option<Brush> {
        let (xml, color) = self.theme.style_fill(reference)?;
        let doc = parse(&xml).ok()?;
        let entry = doc.root_element().children().find(|n| n.is_element())?;
        self.check_gradient(entry);
        self.theme.brush(entry, color)
    }
    pub(super) fn check_effects(&mut self, layers: &[Node<'_, '_>]) {
        let properties: Vec<_> = layers
            .iter()
            .filter_map(|n| child(*n, "spPr").or_else(|| child(*n, "grpSpPr")))
            .collect();
        // An explicit empty effect list clears inherited/theme effects.
        let effects = properties
            .iter()
            .rev()
            .find_map(|p| child(*p, "effectLst").or_else(|| child(*p, "effectDag")));
        let has_effects = effects.map_or_else(
            || {
                layers
                    .iter()
                    .rev()
                    .find_map(|n| child(*n, "style").and_then(|s| child(s, "effectRef")))
                    .is_some_and(|reference| self.theme.style_has_effects(reference))
            },
            |effects| effects.children().any(|n| n.is_element()),
        );
        if has_effects
            || properties
                .iter()
                .any(|p| child(*p, "scene3d").is_some() || child(*p, "sp3d").is_some())
        {
            self.effect_issue();
        }
    }
    pub(super) fn check_property_effects(&mut self, properties: &[Node<'_, '_>]) {
        let effects = properties
            .iter()
            .rev()
            .find_map(|p| child(*p, "effectLst").or_else(|| child(*p, "effectDag")));
        let extrusion = properties
            .iter()
            .rev()
            .find_map(|p| child(*p, "sp3d").or_else(|| child(*p, "flatTx")));
        if effects.is_some_and(|n| n.children().any(|n| n.is_element()))
            || extrusion.is_some_and(|n| n.tag_name().name() == "sp3d")
            || properties
                .iter()
                .any(|p| child(*p, "scene3d").is_some() || child(*p, "cell3D").is_some())
        {
            self.effect_issue();
        }
    }
    pub(super) fn effect_issue(&mut self) {
        if !self
            .diagnostics
            .iter()
            .any(|d| d.code == "pptx_effects" && d.source_id == self.source)
        {
            self.issue("pptx_effects", "Shadows, glow, and 3D effects are not imported into Typst; underlying content is retained without those effects.");
        }
    }
    pub(super) fn hyperlink(&mut self, node: Node<'_, '_>) -> Option<LinkTarget> {
        if let Some(id) = rel_id(node, "id").filter(|id| !id.is_empty()) {
            if let Some(rel) = self.rels.get(id) {
                if rel.external {
                    return Some(LinkTarget::Url(rel.target.clone()));
                }
                if let Some(index) = self.indices.get(&rel.target) {
                    return Some(LinkTarget::Slide(*index));
                }
            }
            self.issue(
                "unsupported_pptx_link",
                format!("Unresolved hyperlink relationship {id}"),
            );
            return None;
        }
        let action = node.attribute("action").unwrap_or("");
        let slide = match action {
            "ppaction://hlinkshowjump?jump=firstslide" => Some(1),
            "ppaction://hlinkshowjump?jump=lastslide" => Some(self.indices.len()),
            "ppaction://hlinkshowjump?jump=nextslide" => {
                Some((self.page + 1).min(self.indices.len()))
            }
            "ppaction://hlinkshowjump?jump=previousslide" => {
                Some(self.page.saturating_sub(1).max(1))
            }
            "" => return None,
            _ => None,
        };
        if slide.is_none() {
            self.issue(
                "unsupported_pptx_link",
                format!("Unsupported slide action: {action}"),
            );
        }
        slide.map(LinkTarget::Slide)
    }
    pub(super) fn image(
        &mut self,
        blip: Node<'_, '_>,
    ) -> Result<(String, Vec<u8>, Option<String>)> {
        self.image_from(blip, None)
    }
    pub(super) fn image_from(
        &mut self,
        blip: Node<'_, '_>,
        source_part: Option<&str>,
    ) -> Result<(String, Vec<u8>, Option<String>)> {
        let part = source_part.unwrap_or_else(|| {
            self.parts
                .iter()
                .find(|(xml, _)| std::ptr::eq(*xml, blip.document().input_text()))
                .map_or(self.part.as_str(), |(_, path)| *path)
        });
        let inherited;
        let rels = if part == self.part {
            &self.rels
        } else {
            inherited = self.package.relationships(part)?;
            &inherited
        };
        let load = |node: Node<'_, '_>| -> Result<(String, Vec<u8>)> {
            let id = rel_id(node, "embed")
                .or_else(|| rel_id(node, "link"))
                .context("picture has no image relationship")?;
            let rel = rels.get(id).context("image relationship is missing")?;
            ensure!(!rel.external, "linked external pictures are not downloaded");
            let data = self.package.data(&rel.target)?.to_vec();
            let mut ext = rel
                .target
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if let Some(kind) = self.package.content_type(&rel.target) {
                ext = match kind.to_ascii_lowercase().as_str() {
                    "image/svg+xml" => "svg",
                    "image/png" => "png",
                    "image/jpeg" => "jpg",
                    "image/gif" => "gif",
                    "image/webp" => "webp",
                    "image/tiff" => "tiff",
                    "image/emf" | "image/x-emf" => "emf",
                    "image/wmf" | "image/x-wmf" => "wmf",
                    _ => &ext,
                }
                .into();
            }
            // Office accepts mislabeled media parts (e.g. JPEG bytes in .png).
            // Typst selects its decoder by suffix, so preserve the bytes but
            // name the extracted asset after its actual encoding.
            if let Ok(format) = image::guess_format(&data) {
                ext = format.extensions_str()[0].into();
            }
            Ok((ext, data))
        };
        let svg = descendant(blip, "svgBlip")
            .map(load)
            .transpose()?
            .map(|(_, bytes)| String::from_utf8(bytes))
            .transpose()?;
        let (mut ext, mut data) = load(blip)?;
        let svg = if let Some(svg) = svg {
            Some(svg)
        } else if matches!(ext.as_str(), "emf" | "wmf") {
            let (svg, warnings) = metafile::convert(&data)?;
            for warning in warnings {
                self.issue("unsupported_pptx_metafile", warning);
            }
            Some(svg)
        } else if matches!(ext.as_str(), "tif" | "tiff") {
            let decoded = image::load_from_memory_with_format(&data, image::ImageFormat::Tiff)?;
            let mut output = std::io::Cursor::new(Vec::new());
            decoded.write_to(&mut output, image::ImageFormat::Png)?;
            ext = "png".into();
            data = output.into_inner();
            None
        } else if ext == "svg" {
            Some(String::from_utf8(data.clone())?)
        } else {
            svg
        };
        ensure!(
            svg.is_some() || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp"),
            "unsupported picture format: {ext}"
        );
        Ok((ext, data, svg))
    }
}
