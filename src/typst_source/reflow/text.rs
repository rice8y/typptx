use super::super::font::Face;
use super::{Writer, base_style, flow_style, number, quote};
use crate::{
    ir::{Bullet, Paragraph, Run, TextStyle},
    typst_source::{color, stroke, text},
};
use anyhow::Result;

impl Writer {
    pub(super) fn flow_slot(
        &mut self,
        paragraphs: &[Paragraph],
        role: &str,
        slot_name: &str,
        slots: &mut super::Slots,
    ) -> Result<String> {
        let Some(base) = base_style(paragraphs).cloned() else {
            return Ok(String::new());
        };
        let first = &paragraphs[0];
        let style = paragraph_style(first, "#item".into());
        let common_style = style != "#item"
            && paragraphs.iter().all(|p| {
                p.bullet.is_none() && p.alignment == first.alignment && p.rtl == first.rtl
            });
        let body = if common_style {
            paragraphs
                .iter()
                .map(|p| self.flow_runs(p, &base))
                .collect::<Vec<_>>()
                .join("\n\n")
        } else {
            self.in_main(|w| w.flow_sequence(paragraphs, &base))?
        };
        let body = body.trim_end();
        let value = if body.contains('\n') {
            format!("[\n{body}\n]")
        } else {
            format!("[{body}]")
        };
        let arg = slots.bind(slot_name, value);
        let template = if common_style {
            format!("#pptx-paragraphs({arg}).map(item => [{style}]).join(parbreak())")
        } else {
            format!("#{arg}")
        };
        Ok(self.prose_style(role, &base, &template))
    }

    pub(in crate::typst_source) fn prose_style(
        &self,
        role: &str,
        base: &TextStyle,
        body: &str,
    ) -> String {
        let paint = self.reflow.as_ref().unwrap().paint(base);
        let face = Face::new(&base.font, base.bold);
        let stretch = face
            .stretch
            .map_or(String::new(), |value| format!(", stretch: {value}"));
        format!(
            "#pptx-prose(role: {}, fill: {paint}, weight: {}{stretch}, lang: {})[\n{body}\n]",
            quote(role),
            quote(face.weight),
            quote(language(&base.language)),
        )
    }

    pub(in crate::typst_source) fn flow_sequence(
        &mut self,
        paragraphs: &[Paragraph],
        base: &TextStyle,
    ) -> Result<String> {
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
            let restart = if let Some(Bullet::Number { start, .. }) = &p.bullet {
                let changed = previous_start.is_some() && previous_start != *start;
                previous_start = *start;
                changed.then_some(start.unwrap_or(1))
            } else {
                None
            };
            items.push((restart, body));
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
        let marker = match bullet {
            Bullet::Number { scheme, start }
                if scheme == "arabicPeriod" && start.unwrap_or(1) == 1 =>
            {
                Some("+")
            }
            Bullet::Character { character, .. } if character == "•" => Some("-"),
            _ => None,
        };
        if let Some(marker) = marker
            && items
                .iter()
                .all(|(restart, body)| restart.is_none() && !body.is_empty())
        {
            let lines = items
                .iter()
                .map(|(_, body)| format!("{marker} {}", body.replace('\n', "\n  ")))
                .collect::<Vec<_>>()
                .join("\n\n");
            // Keep the original bullet glyph/font at every nesting level.
            let markup = if marker == "-" {
                format!("#[\n#set list({args})\n{lines}\n]")
            } else {
                lines
            };
            return Ok((i, markup));
        }
        let items = items
            .into_iter()
            .map(|(restart, body)| match restart {
                Some(start) => format!("enum.item({start}, [{body}])"),
                None => format!("[{body}]"),
            })
            .collect::<Vec<_>>();
        Ok((
            i,
            format!("#{name}(tight: false, {args}\n  {}\n)", items.join(",\n  ")),
        ))
    }

    fn flow_paragraph(&self, p: &Paragraph, base: &TextStyle) -> String {
        paragraph_style(p, self.flow_runs(p, base))
    }

    fn flow_runs(&self, p: &Paragraph, base: &TextStyle) -> String {
        // Office and previous converters may split a single word into glyph
        // runs for kerning. Rejoin equal semantic styles before emitting source.
        let mut runs: Vec<Run> = Vec::new();
        for run in &p.runs {
            if let Some(previous) = runs.last_mut()
                && previous.first_slide_number.is_none()
                && run.first_slide_number.is_none()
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
        runs.iter()
            .enumerate()
            .map(|(i, run)| {
                // Delimiters in the middle of a word are literal in Typst.
                let touches_word = i
                    .checked_sub(1)
                    .and_then(|j| runs[j].text.chars().last())
                    .is_some_and(char::is_alphanumeric)
                    || runs
                        .get(i + 1)
                        .and_then(|r| r.text.chars().next())
                        .is_some_and(char::is_alphanumeric);
                self.flow_run(run, base, touches_word)
            })
            .collect::<String>()
    }

    fn flow_run(&self, run: &Run, base: &TextStyle, touches_word: bool) -> String {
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
        let mut body = text::run_content(run, true);
        if args == ["weight: \"bold\""]
            && base_face.weight == "regular"
            && run.math.is_none()
            && !body.is_empty()
            && body.chars().next().is_some_and(char::is_alphanumeric)
            && body.chars().last().is_some_and(char::is_alphanumeric)
        {
            args.clear();
            body = if touches_word {
                format!("#[*{body}*]")
            } else {
                format!("*{body}*")
            };
        }
        text::decorate(run, args, body)
    }
}

fn paragraph_style(p: &Paragraph, body: String) -> String {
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
