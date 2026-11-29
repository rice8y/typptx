use super::{Context, package::*};
use anyhow::{Result, ensure};
use image::{ImageEncoder, Pixel};
use roxmltree::Node;
use std::io::Cursor;

enum Effect {
    Grayscale,
    Duotone([u8; 4], [u8; 4]),
    Alpha(f64),
}

/// Apply bitmap effects to an editable image asset; leave unmodified media
/// byte-for-byte intact. Vector images retain their original representation.
pub(super) fn apply(
    ctx: &mut Context<'_>,
    blip: Node<'_, '_>,
    extension: &mut String,
    bytes: &mut Vec<u8>,
    svg: Option<&str>,
) -> Result<()> {
    let mut effects = Vec::new();
    let mut unsupported = Vec::new();
    for node in blip.children().filter(|n| n.is_element()) {
        let name = node.tag_name().name();
        match name {
            "extLst" => {}
            "grayscl" => effects.push(Effect::Grayscale),
            "alphaModFix" => {
                let amount = percent(node, "amt", 1.);
                ensure!(
                    amount.is_finite() && amount >= 0.,
                    "invalid picture opacity"
                );
                if amount != 1. {
                    effects.push(Effect::Alpha(amount));
                }
            }
            "duotone" => {
                let colors = node
                    .children()
                    .filter(|n| n.is_element())
                    .map(|n| ctx.theme.color(n, None))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| anyhow::anyhow!("unsupported duotone color"))?;
                ensure!(colors.len() == 2, "duotone requires two colors");
                effects.push(Effect::Duotone(colors[0], colors[1]));
            }
            other => unsupported.push(other),
        }
    }
    if !unsupported.is_empty() {
        ctx.issue(
            "pptx_picture_effects",
            format!(
                "Picture effects are not imported: {}.",
                unsupported.join(", ")
            ),
        );
    }
    if effects.is_empty() {
        return Ok(());
    }
    if svg.is_some() || extension == "svg" {
        ctx.issue(
            "pptx_picture_effects",
            "Color/opacity effects on vector pictures are not imported.",
        );
        return Ok(());
    }
    let mut bitmap = image::ImageReader::new(Cursor::new(bytes.as_slice()))
        .with_guessed_format()?
        .decode()?
        .into_rgba8();
    let byte = |v: f64| v.round().clamp(0., 255.) as u8;
    for effect in effects {
        for pixel in bitmap.pixels_mut() {
            match effect {
                Effect::Grayscale => {
                    let gray = pixel.to_luma()[0];
                    pixel.0[..3].fill(gray);
                }
                Effect::Duotone(dark, light) => {
                    let tone = f64::from(pixel.to_luma()[0]) / 255.;
                    for i in 0..3 {
                        pixel[i] =
                            byte(f64::from(dark[i]) * (1. - tone) + f64::from(light[i]) * tone);
                    }
                    let alpha = f64::from(dark[3]) * (1. - tone) + f64::from(light[3]) * tone;
                    pixel[3] = byte(f64::from(pixel[3]) * alpha / 255.);
                }
                Effect::Alpha(amount) => pixel[3] = byte(f64::from(pixel[3]) * amount),
            }
        }
    }
    let mut encoded = Vec::new();
    image::codecs::png::PngEncoder::new(&mut encoded).write_image(
        bitmap.as_raw(),
        bitmap.width(),
        bitmap.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    *extension = "png".into();
    *bytes = encoded;
    Ok(())
}
