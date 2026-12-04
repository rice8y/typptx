//! OOXML string encoding and edits that preserve untouched source XML.
use anyhow::{Result, ensure};
use std::ops::Range;

pub(crate) fn escape_attribute(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(crate) fn escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Encode literal escape-like text and XML-forbidden controls as ST_Xstring.
pub(crate) fn encode_xstring(value: &str) -> String {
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
pub(crate) fn decode_xstring(value: &str) -> String {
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

pub(crate) fn apply_edits(xml: &str, mut edits: Vec<(Range<usize>, String)>) -> Result<String> {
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
