use super::{Context, Node, TextStyle, child, number};
use unicode_script::{Script, UnicodeScript};

fn slot(character: char, script: Script) -> &'static str {
    if ('\u{f000}'..='\u{f0ff}').contains(&character) {
        return "sym";
    }
    match script {
        Script::Han
        | Script::Hiragana
        | Script::Katakana
        | Script::Hangul
        | Script::Bopomofo
        | Script::Yi => "ea",
        Script::Arabic
        | Script::Hebrew
        | Script::Syriac
        | Script::Thaana
        | Script::Nko
        | Script::Devanagari
        | Script::Bengali
        | Script::Gurmukhi
        | Script::Gujarati
        | Script::Oriya
        | Script::Tamil
        | Script::Telugu
        | Script::Kannada
        | Script::Malayalam
        | Script::Sinhala
        | Script::Thai
        | Script::Lao
        | Script::Tibetan
        | Script::Myanmar
        | Script::Khmer => "cs",
        _ => "latin",
    }
}

pub(super) fn segments(
    ctx: &Context<'_>,
    value: &str,
    properties: &[Node<'_, '_>],
    style: &TextStyle,
) -> Vec<(String, String, u8)> {
    let characters: Vec<_> = value.chars().collect();
    let strong = |c: char| {
        let script = c.script();
        (!matches!(script, Script::Common | Script::Inherited | Script::Unknown)).then_some(script)
    };
    let mut script = characters
        .iter()
        .find_map(|&c| strong(c))
        .unwrap_or(Script::Latin);
    let mut out: Vec<(String, String, u8)> = Vec::new();
    for character in characters {
        script = strong(character).unwrap_or(script);
        let slot = slot(character, script);
        let select = |slot| {
            properties.iter().rev().find_map(|p| {
                child(*p, slot).filter(|n| n.attribute("typeface").is_some_and(|s| !s.is_empty()))
            })
        };
        let font = select(slot).or_else(|| select("latin"));
        let name = font
            .and_then(|n| n.attribute("typeface"))
            .unwrap_or(&style.font);
        let name = ctx
            .theme
            .script_font(name, script.short_name(), &style.language);
        let pitch = font.map_or(style.pitch_family, |n| number(n, "pitchFamily", 0.) as u8);
        if let Some((text, previous, previous_pitch)) = out.last_mut()
            && *previous == name
            && *previous_pitch == pitch
        {
            text.push(character);
        } else {
            out.push((character.to_string(), name, pitch));
        }
    }
    if out.is_empty() {
        out.push((
            String::new(),
            ctx.theme.font(&style.font),
            style.pitch_family,
        ));
    }
    out
}
