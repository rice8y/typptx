use super::{
    Context,
    package::{boolean, child, percent, supported_element},
};
use anyhow::{Result, ensure};
use image::{ImageEncoder, Pixel};
use roxmltree::Node;
use std::io::Cursor;

enum Effect {
    Grayscale,
    Duotone([u8; 4], [u8; 4]),
    Alpha(f64),
    Luminance(Box<[u8; 256]>),
    ColorChange {
        from: [u8; 4],
        to: [u8; 4],
        use_alpha: bool,
    },
    ColorReplace([u8; 4]),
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
            "lum" if supported_element(node) => {
                let value = |name| -> Result<f64> {
                    let default = if node.attribute(name).is_some() {
                        f64::NAN
                    } else {
                        0.
                    };
                    let value = percent(node, name, default);
                    ensure!(
                        value.is_finite() && (-1. ..=1.).contains(&value),
                        "invalid picture luminance {name}"
                    );
                    Ok(value)
                };
                let bright = value("bright")?;
                let contrast = value("contrast")?;
                if bright != 0. || contrast != 0. {
                    effects.push(Effect::Luminance(luminance_map(bright, contrast)));
                }
            }
            "alphaModFix" => {
                let amount = percent(node, "amt", 1.);
                ensure!(
                    amount.is_finite() && amount >= 0.,
                    "invalid picture opacity"
                );
                // PowerPoint caps the multiplier at 100%, including pictures
                // whose original pixels are already partially transparent.
                let amount = amount.min(1.);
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
            "clrChange" => {
                let from = child(node, "clrFrom")
                    .and_then(|n| ctx.theme.color(n, None))
                    .ok_or_else(|| anyhow::anyhow!("invalid picture replacement source color"))?;
                let to = child(node, "clrTo")
                    .and_then(|n| ctx.theme.color(n, None))
                    .ok_or_else(|| anyhow::anyhow!("invalid picture replacement target color"))?;
                effects.push(Effect::ColorChange {
                    from,
                    to,
                    use_alpha: boolean(node, "useA", true),
                });
            }
            "clrRepl" => {
                let color = ctx
                    .theme
                    .color(node, None)
                    .ok_or_else(|| anyhow::anyhow!("invalid picture replacement color"))?;
                effects.push(Effect::ColorReplace(color));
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
                Effect::ColorChange {
                    from,
                    to,
                    use_alpha,
                } => {
                    if pixel.0[..3] == from[..3] && (!use_alpha || pixel[3] == from[3]) {
                        pixel.0[..3].copy_from_slice(&to[..3]);
                        if use_alpha {
                            pixel[3] = to[3];
                        }
                    }
                }
                Effect::ColorReplace(color) => pixel.0[..3].copy_from_slice(&color[..3]),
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
                Effect::Luminance(ref map) => {
                    for channel in &mut pixel.0[..3] {
                        *channel = map[usize::from(*channel)];
                    }
                }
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

fn luminance_map(bright: f64, contrast: f64) -> Box<[u8; 256]> {
    // PowerPoint applies half the brightness offset on either side of contrast,
    // centered on 50% gray. Positive contrast expands the range; negative
    // contrast compresses it. Checked against native PowerPoint gray ramps,
    // including the +/-100% endpoints (which must not use a finite gain cap).
    Box::new(std::array::from_fn(|value| {
        let centered = value as f64 / 255. + bright / 2. - 0.5;
        let scaled = if contrast == 1. {
            // Limit as contrast approaches 100%; retain the center value when
            // it lies exactly on the threshold, avoiding 0 * infinity = NaN.
            if centered == 0. {
                0.
            } else {
                centered.signum() * f64::INFINITY
            }
        } else if contrast > 0. {
            centered / (1. - contrast)
        } else {
            centered * (1. + contrast)
        };
        ((scaled + 0.5 + bright / 2.) * 255.)
            .round()
            .clamp(0., 255.) as u8
    }))
}
