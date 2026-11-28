use super::{Writer, brush, color, link, math, number, quote, stroke};
use crate::ir::*;
use anyhow::{Result, bail};

impl Writer {
    pub(super) fn text_block(&mut self, block: &TextBlock) -> Result<String> {
        let scale = block.font_scale.unwrap_or(1.);
        let content = self.paragraphs(&block.paragraphs, scale, block.wrap)?;
        let anchor = match block.vertical_alignment.as_deref() {
            Some("ctr") => "horizon",
            Some("b") => "bottom",
            _ => "top",
        };
        let mut body = format!(
            "#block(width: {}pt, height: {}pt, breakable: false, inset: (top: {}pt, right: {}pt, bottom: {}pt, left: {}pt))[#align({anchor})[\n{content}]]",
            number(block.bounds.width),
            number(block.bounds.height),
            number(block.inset[0]),
            number(block.inset[1]),
            number(block.inset[2]),
            number(block.inset[3])
        );
        if block.mirror_x {
            body = format!("#scale(x: -100%, origin: center + horizon, reflow: false)[{body}]");
        }
        if let Some(vertical) = &block.vertical {
            match vertical.as_str() {
                "vert" | "wordArtVert" => {
                    body =
                        format!("#rotate(90deg, origin: center + horizon, reflow: false)[{body}]")
                }
                "vert270" => {
                    body =
                        format!("#rotate(-90deg, origin: center + horizon, reflow: false)[{body}]")
                }
                "horz" => {}
                _ => bail!("unsupported vertical text orientation: {vertical}"),
            }
        }
        Ok(body)
    }

    pub(super) fn paragraphs(
        &mut self,
        paragraphs: &[Paragraph],
        scale: f64,
        wrap: bool,
    ) -> Result<String> {
        let mut out = String::new();
        let mut index = 0;
        while index < paragraphs.len() {
            if paragraphs[index].bullet.is_some() {
                let (next, list) = self.list(paragraphs, index, 0., scale, wrap)?;
                out.push_str(&list);
                out.push('\n');
                index = next;
            } else {
                out.push_str(&paragraph(&paragraphs[index], scale, false, wrap));
                out.push('\n');
                index += 1;
            }
        }
        Ok(out)
    }

    fn marker(&mut self, bullet: &Bullet) -> Result<String> {
        Ok(match bullet {
            Bullet::Character {
                character,
                font,
                color: c,
                size,
            } => format!(
                "text(font: {}, size: {}pt, fill: {}, {})",
                quote(font),
                number(*size),
                color(*c),
                quote(character)
            ),
            Bullet::Picture {
                size,
                extension,
                bytes,
                svg,
            } => {
                let path = if let Some(svg) = svg {
                    self.asset("svg", svg.as_bytes())?
                } else {
                    self.asset(extension, bytes)?
                };
                format!("image({}, height: {}pt)", quote(&path), number(*size))
            }
            Bullet::Number { .. } => unreachable!(),
        })
    }

    fn list(
        &mut self,
        paragraphs: &[Paragraph],
        start: usize,
        parent_indent: f64,
        scale: f64,
        wrap: bool,
    ) -> Result<(usize, String)> {
        let first = &paragraphs[start];
        let bullet = first.bullet.as_ref().unwrap();
        let mut index = start;
        let mut items = Vec::new();
        let mut previous_start = None;
        while index < paragraphs.len() {
            let p = &paragraphs[index];
            if p.level != first.level || !same_bullet(p.bullet.as_ref(), Some(bullet)) {
                break;
            }
            let mut body = paragraph(p, scale, true, wrap);
            index += 1;
            while index < paragraphs.len()
                && paragraphs[index].bullet.is_some()
                && paragraphs[index].level > first.level
            {
                let (next, nested) = self.list(paragraphs, index, p.margin_left, scale, wrap)?;
                body.push_str(&nested);
                index = next;
            }
            let item = if let Some(Bullet::Number { start, .. }) = &p.bullet {
                let explicit = previous_start.is_some() && previous_start != *start;
                previous_start = *start;
                if explicit {
                    format!("enum.item({}, [{body}])", start.unwrap_or(1))
                } else {
                    format!("[{body}]")
                }
            } else {
                format!("[{body}]")
            };
            items.push(item);
        }
        let indent = (first.margin_left + first.indent - parent_indent) * scale;
        let body_offset = -first.indent * scale;
        let (function, marker_args, marker) = if let Bullet::Number { scheme, start } = bullet {
            let pattern = numbering(scheme)?;
            let start = start.unwrap_or(1);
            (
                "enum",
                format!("numbering: {}, start: {start},", quote(pattern)),
                format!(
                    "numbering({}, {})",
                    quote(pattern),
                    start + items.len().saturating_sub(1) as u32
                ),
            )
        } else {
            let marker = self.marker(bullet)?;
            ("list", format!("marker: {marker},"), marker)
        };
        let size = first.runs.first().map_or(18., |r| r.style.size) * scale;
        let font = first
            .runs
            .first()
            .map_or("Arial", |r| r.style.font.as_str());
        let output = format!(
            "#context {{\n  set text(font: {}, size: {}pt)\n  set par(leading: {}pt - measure(text(\"Mg\")).height)\n  {function}(tight: true, spacing: 0pt, indent: {}pt, body-indent: {}pt - measure({marker}).width, {marker_args}\n    {}\n  )\n}}\n",
            quote(font),
            number(size),
            number(first.line_spacing * scale),
            number(indent),
            number(body_offset),
            items.join(",\n    ")
        );
        Ok((index, output))
    }
}

fn same_bullet(a: Option<&Bullet>, b: Option<&Bullet>) -> bool {
    match (a, b) {
        (Some(Bullet::Number { scheme: a, .. }), Some(Bullet::Number { scheme: b, .. })) => a == b,
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn paragraph(p: &Paragraph, scale: f64, in_list: bool, wrap: bool) -> String {
    let size = p
        .runs
        .iter()
        .map(|r| r.style.size)
        .fold(0., f64::max)
        .max(1.)
        * scale;
    let leading = (p.line_spacing * scale - size).max(-size * 0.5);
    let alignment = match p.alignment.as_str() {
        "ctr" => "center",
        "r" => "right",
        _ => "left",
    };
    let justify = matches!(p.alignment.as_str(), "just" | "justLow" | "dist");
    let left = if in_list { 0. } else { p.margin_left * scale };
    let indent = if in_list { 0. } else { p.indent * scale };
    let body = p.runs.iter().map(|r| run(r, scale)).collect::<String>();
    let body = if wrap { body } else { format!("#box[{body}]") };
    let rtl = if p.rtl { "#set text(dir: rtl)\n" } else { "" };
    format!(
        "#v({}pt, weak: false)\n#block(breakable: false, inset: (left: {}pt, right: {}pt))[\n{rtl}#set text(size: {}pt)\n#set par(leading: {}pt, spacing: 0pt, first-line-indent: (amount: {}pt, all: true), justify: {justify})\n#align({alignment})[{body}]\n]\n#v({}pt, weak: false)\n",
        number(p.space_before * scale),
        number(left),
        number(p.margin_right * scale),
        number(size),
        number(leading),
        number(indent),
        number(p.space_after * scale)
    )
}

fn run(run: &Run, scale: f64) -> String {
    let s = &run.style;
    let mut args = vec![
        format!("font: {}", quote(&s.font)),
        format!("size: {}pt", number(s.size * scale)),
        format!(
            "fill: {}",
            s.fill.as_ref().map_or_else(|| color(s.color), brush)
        ),
    ];
    if s.bold {
        args.push("weight: \"bold\"".into());
    }
    if s.italic {
        args.push("style: \"italic\"".into());
    }
    if s.baseline != 0. {
        args.push(format!("baseline: {}pt", number(-s.baseline * scale)));
    }
    if s.letter_spacing != 0. {
        args.push(format!("tracking: {}pt", number(s.letter_spacing * scale)));
    }
    if !s.kerning {
        args.push("kerning: false".into());
    }
    let lang = s.language.split(['-', '_']).next().unwrap_or("en");
    if (2..=3).contains(&lang.len()) && lang.chars().all(|c| c.is_ascii_alphabetic()) {
        args.push(format!("lang: {}", quote(lang)));
    }
    if s.rtl {
        args.push("dir: rtl".into());
    }
    if let Some(outline) = &s.outline {
        args.push(format!("stroke: {}", stroke(outline)));
    }
    let mut body = if let Some(m) = &run.math {
        format!("${}$", math::expression(m))
    } else {
        run.text
            .split('\n')
            .map(|s| {
                s.split('\t')
                    .map(|s| format!("#({})", quote(s)))
                    .collect::<Vec<_>>()
                    .join("#h(2em)")
            })
            .collect::<Vec<_>>()
            .join("#linebreak()")
    };
    body = format!("#text({})[{body}]", args.join(", "));
    if s.underline {
        body = format!("#underline[{body}]");
    }
    if s.strike {
        body = format!("#strike[{body}]");
    }
    if let Some(target) = &run.hyperlink {
        body = format!("#link({})[{body}]", link(target));
    }
    body
}

pub(super) fn numbering(scheme: &str) -> Result<&'static str> {
    Ok(match scheme {
        "arabicPeriod" => "1.",
        "arabicPlain" => "1",
        "arabicParenR" => "1)",
        "arabicParenBoth" => "(1)",
        "alphaLcPeriod" => "a.",
        "alphaUcPeriod" => "A.",
        "alphaLcParenR" => "a)",
        "alphaUcParenR" => "A)",
        "alphaLcParenBoth" => "(a)",
        "alphaUcParenBoth" => "(A)",
        "romanLcPeriod" => "i.",
        "romanUcPeriod" => "I.",
        "romanLcParenR" => "i)",
        "romanUcParenR" => "I)",
        "romanLcParenBoth" => "(i)",
        "romanUcParenBoth" => "(I)",
        _ => bail!("unsupported list numbering scheme: {scheme}"),
    })
}
