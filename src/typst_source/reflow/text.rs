use super::super::font::Face;
use super::{Writer, base_style, flow_style, number, quote};
use crate::{
    ir::{Bullet, Paragraph, Run, TextStyle},
    typst_source::{color, stroke, text},
};
use anyhow::Result;

impl Writer {
    pub(crate) fn flow_paragraphs(
        &mut self,
        paragraphs: &[Paragraph],
        role: &str,
    ) -> Result<String> {
        let Some(base) = base_style(paragraphs).cloned() else {
            return Ok(String::new());
        };
        self.flow_paragraphs_with_base(paragraphs, role, &base)
    }

    pub(crate) fn flow_paragraphs_with_base(
        &mut self,
        paragraphs: &[Paragraph],
        role: &str,
        base: &TextStyle,
    ) -> Result<String> {
        let paint = self.reflow.as_ref().unwrap().paint(base);
        let body = self.flow_sequence(paragraphs, base)?;
        let face = Face::new(&base.font, base.bold);
        let stretch = face
            .stretch
            .map_or(String::new(), |value| format!(", stretch: {value}"));
        Ok(format!(
            "#pptx-prose(role: {}, fill: {paint}, weight: {}{stretch}, lang: {})[\n{body}\n]",
            quote(role),
            quote(face.weight),
            quote(language(&base.language)),
        ))
    }

    fn flow_sequence(&mut self, paragraphs: &[Paragraph], base: &TextStyle) -> Result<String> {
        let mut out = String::new();
        let mut i = 0;
        while i < paragraphs.len() {
            if paragraphs[i].bullet.is_some() {
                let (next, list) = self.flow_list(paragraphs, i, base)?;
                out.push_str(&list);
                out.push_str("\n\n");
                i = next;
            } else {
                out.push_str(&self.flow_paragraph(&paragraphs[i], base));
                out.push_str("\n\n");
                i += 1;
            }
        }
        Ok(out)
    }

    fn flow_list(
        &mut self,
        paragraphs: &[Paragraph],
        start: usize,
        base: &TextStyle,
    ) -> Result<(usize, String)> {
        let first = &paragraphs[start];
        let bullet = first.bullet.as_ref().unwrap();
        let mut i = start;
        let mut items = Vec::new();
        let mut previous_start = None;
        while i < paragraphs.len() {
            let p = &paragraphs[i];
            if p.level != first.level || !same_bullet(p.bullet.as_ref(), bullet) {
                break;
            }
            let mut body = self.flow_paragraph(p, base);
            i += 1;
            while i < paragraphs.len()
                && paragraphs[i].bullet.is_some()
                && paragraphs[i].level > first.level
            {
                let (next, nested) = self.flow_list(paragraphs, i, base)?;
                body.push_str("\n\n");
                body.push_str(&nested);
                i = next;
            }
            if let Some(Bullet::Number { start, .. }) = &p.bullet {
                if previous_start.is_some() && previous_start != *start {
                    items.push(format!("enum.item({}, [{body}])", start.unwrap_or(1)));
                } else {
                    items.push(format!("[{body}]"));
                }
                previous_start = *start;
            } else {
                items.push(format!("[{body}]"));
            }
        }
        let (name, args) = match bullet {
            Bullet::Number { scheme, start } => (
                "enum",
                format!(
                    "numbering: {}, start: {},",
                    quote(text::numbering(scheme)?),
                    start.unwrap_or(1)
                ),
            ),
            Bullet::Character {
                character,
                font,
                color: c,
                ..
            } => {
                let font = if font == &base.font {
                    "pptx-font".into()
                } else {
                    quote(font)
                };
                let fill = if c == &base.color {
                    String::new()
                } else {
                    format!("fill: {}, ", color(*c))
                };
                // A custom marker remains editable, but its size follows the list.
                (
                    "list",
                    format!("marker: text(font: {font}, {fill}{}),", quote(character)),
                )
            }
            Bullet::Picture {
                extension,
                bytes,
                svg,
                ..
            } => {
                let path = if let Some(svg) = svg {
                    self.asset("svg", svg.as_bytes())?
                } else {
                    self.asset(extension, bytes)?
                };
                (
                    "list",
                    format!("marker: image({}, height: 0.8em),", quote(&path)),
                )
            }
        };
        Ok((
            i,
            format!("#{name}(tight: false, {args}\n  {}\n)", items.join(",\n  ")),
        ))
    }

    fn flow_paragraph(&self, p: &Paragraph, base: &TextStyle) -> String {
        // Office and previous converters may split a single word into glyph
        // runs for kerning. Rejoin equal semantic styles before emitting source.
        let mut runs: Vec<Run> = Vec::new();
        for run in &p.runs {
            if let Some(previous) = runs.last_mut()
                && previous.math.is_none()
                && run.math.is_none()
                && previous.hyperlink == run.hyperlink
                && flow_style(&previous.style) == flow_style(&run.style)
            {
                previous.text.push_str(&run.text);
            } else {
                runs.push(run.clone());
            }
        }
        let body = runs
            .iter()
            .map(|r| self.flow_run(r, base))
            .collect::<String>();
        if body.is_empty() {
            return body;
        }
        let rtl = if p.rtl { "#set text(dir: rtl)\n" } else { "" };
        let align = match p.alignment.as_str() {
            "ctr" => Some("center"),
            "r" => Some("right"),
            _ => None,
        };
        let justify = if matches!(p.alignment.as_str(), "just" | "justLow" | "dist") {
            "justify: true, "
        } else {
            ""
        };
        let mut out = if !rtl.is_empty() || !justify.is_empty() {
            format!("#par({justify})[{rtl}{body}]")
        } else {
            body
        };
        if let Some(align) = align {
            out = format!("#align({align})[{out}]");
        }
        out
    }

    fn flow_run(&self, run: &Run, base: &TextStyle) -> String {
        let s = &run.style;
        let mut args = Vec::new();
        let face = Face::new(&s.font, s.bold);
        let base_face = Face::new(&base.font, base.bold);
        if face.family != base_face.family {
            args.push(format!("font: {}", quote(face.family)));
        }
        if face.stretch != base_face.stretch {
            args.push(format!("stretch: {}", face.stretch.unwrap_or("100%")));
        }
        if (s.size - base.size).abs() > 0.01 && base.size > 0. {
            args.push(format!("size: {}em", number(s.size / base.size)));
        }
        if s.color != base.color || s.fill != base.fill {
            args.push(format!("fill: {}", self.reflow.as_ref().unwrap().paint(s)));
        }
        if face.weight != base_face.weight {
            args.push(format!("weight: {}", quote(face.weight)));
        }
        if s.italic {
            args.push("style: \"italic\"".into());
        }
        if s.baseline != 0. && s.size > 0. {
            args.push(format!("baseline: {}em", number(-s.baseline / s.size)));
        }
        let lang = language(&s.language);
        if lang != language(&base.language) {
            args.push(format!("lang: {}", quote(lang)));
        }
        if s.rtl {
            args.push("dir: rtl".into());
        }
        if let Some(outline) = &s.outline {
            args.push(format!("stroke: {}", stroke(outline)));
        }
        // Tracking, saved glyph advances, AutoFit and source line heights are
        // intentionally absent. Typst shapes and wraps the complete paragraph.
        text::decorated_run(run, args)
    }
}

fn language(value: &str) -> &str {
    let lang = value.split(['-', '_']).next().unwrap_or("en");
    if (2..=3).contains(&lang.len()) && lang.chars().all(|c| c.is_ascii_alphabetic()) {
        lang
    } else {
        "en"
    }
}

fn same_bullet(a: Option<&Bullet>, b: &Bullet) -> bool {
    match (a, b) {
        (Some(Bullet::Number { scheme: a, .. }), Bullet::Number { scheme: b, .. }) => a == b,
        (Some(a), b) => a == b,
        _ => false,
    }
}
