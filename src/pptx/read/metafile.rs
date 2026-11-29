//! Windows metafiles retain vector drawing commands in a self-contained SVG.
use anyhow::Result;

pub(super) fn convert(data: &[u8]) -> Result<(String, Vec<String>)> {
    let result = ::metafile::to_svg(data, ::metafile::RenderOptions::default())?;
    let mut warnings = Vec::new();
    for warning in result.diagnostics {
        let offset = warning.offset.unwrap_or(usize::MAX);
        let record = data.get(offset..).unwrap_or_default();
        let word = |i| {
            record
                .get(i..i + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        };
        // EMR_SETBRUSHORGEX(0,0) leaves the initial brush origin unchanged.
        // EMR_EXTSELECTCLIPRGN(NULL, RGN_COPY) is a reset, and is a no-op when
        // no preceding record changed the clipping region.
        let harmless = match warning.record_type {
            Some(13) => word(8) == Some(0) && word(12) == Some(0),
            Some(75) => {
                word(8) == Some(0)
                    && word(12) == Some(5)
                    && !has_clip(&data[..offset.min(data.len())])
            }
            // Public MULTIFORMATS comments carry an alternative PDF/EPS;
            // ordinary EMF records following the comment are its fallback.
            Some(70) => word(12) == Some(0x43494447) && word(16) == Some(0x40000004),
            _ => false,
        };
        if !harmless {
            warnings.push(format!(
                "{} (record {:?}): {}",
                warning.code, warning.record_type, warning.message
            ));
        }
    }
    Ok((result.svg, warnings))
}
fn has_clip(mut records: &[u8]) -> bool {
    while records.len() >= 8 {
        let kind = u32::from_le_bytes(records[..4].try_into().unwrap());
        let size = u32::from_le_bytes(records[4..8].try_into().unwrap()) as usize;
        if matches!(kind, 26 | 28 | 29 | 30 | 67 | 75) {
            return true;
        }
        if size < 8 || size > records.len() {
            break;
        }
        records = &records[size..];
    }
    false
}
