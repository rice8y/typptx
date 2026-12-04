use super::font::Face;
use super::{Writer, brush, color, link, math, number, quote, stroke};
use crate::ir::{Bullet, Paragraph, Run, TextBlock};
use anyhow::{Result, bail};

impl Writer {
    pub(super) fn text_block(&mut self, block: &TextBlock) -> Result<String> {
        let scale = block.font_scale.unwrap_or(1.);
        if block.fit_to_frame {
            return Ok(fitted_text(block, None));
        }
        let content = self.paragraphs(&block.paragraphs, scale, block.wrap)?;
        text_frame(block, content)
    }

    pub(super) fn editable_text(
        &mut self,
        block: &TextBlock,
        slots: &mut super::editable::Slots,
    ) -> Result<String> {
        let role = match block.placeholder.as_deref() {
            Some("title" | "ctrTitle") => "title",
            Some("subTitle") => "subtitle",
            Some("ftr" | "hdr" | "dt") => return self.text_block(block),
            Some("sldNum") => "page-number",
            _ => "body",
        };
        let scale = block.font_scale.unwrap_or(1.);
        if block.fit_to_frame {
            return Ok(fitted_text(block, Some((slots, role))));
        }
        let mut content = String::new();
        for group in block
            .paragraphs
            .chunk_by(|a, b| a.bullet.is_some() == b.bullet.is_some())
        {
            if group[0].bullet.is_none() {
                content.push_str(&self.editable_prose(group, role, scale, block.wrap, slots));
            } else if let Some(list) = self.editable_list(group, role, scale, block.wrap, slots)? {
                content.push_str(&list);
            } else {
                let body = self.in_main(|w| w.paragraphs(group, scale, block.wrap))?;
                let slot = slots.bind(role, format!("[{body}]"));
                content.push_str(&format!("#{slot}\n"));
            }
        }
        text_frame(block, content)
    }

    fn editable_prose(
        &self,
        paragraphs: &[Paragraph],
        role: &str,
        scale: f64,
        wrap: bool,
        slots: &mut super::editable::Slots,
    ) -> String {
        let mut content = String::new();
        let mut paragraphs = paragraphs.iter().peekable();
        while let Some(p) = paragraphs.next() {
            if p.runs.iter().all(|r| r.text.is_empty() && r.math.is_none()) {
                content.push_str(&paragraph(p, scale, false, wrap));
                continue;
            }
            let (frame, mut body) = editable_paragraph(p, scale, false, wrap);
            // Equal paragraph styles share a single author-editable content block.
            while let Some(next) = paragraphs.peek() {
                if next
                    .runs
                    .iter()
                    .all(|r| r.text.is_empty() && r.math.is_none())
                {
                    break;
                }
                let (next_frame, next_body) = editable_paragraph(next, scale, false, wrap);
                if next_frame != frame {
                    break;
                }
                body.push_str("\n\n");
                body.push_str(&next_body);
                paragraphs.next();
            }
            let argument = if role == "page-number" && body == slots.slide.to_string() {
                format!("[{}]", slide_number(1))
            } else if role == "page-number"
                && p.runs.len() == 1
                && p.runs[0].first_slide_number.is_some()
            {
                format!("[{body}]")
            } else {
                slots.bind(role, format!("[{body}]"))
            };
            content.push_str(&format!(
                "#for item in pptx-paragraphs({argument}) [\n{frame}]\n"
            ));
        }
        content
    }

    fn editable_list(
        &mut self,
        paragraphs: &[Paragraph],
        role: &str,
        scale: f64,
        wrap: bool,
        slots: &mut super::editable::Slots,
    ) -> Result<Option<String>> {
        let first = &paragraphs[0];
        let marker = match &first.bullet {
            Some(Bullet::Number { scheme, start })
                if scheme == "arabicPeriod" && start.unwrap_or(1) == 1 =>
            {
                "+"
            }
            Some(Bullet::Character { character, .. }) if character == "•" => "-",
            _ => return Ok(None),
        };
        let mut common = None;
        let mut items = Vec::new();
        for p in paragraphs {
            if p.level != first.level
                || p.bullet != first.bullet
                || p.runs.iter().all(|r| r.text.is_empty() && r.math.is_none())
            {
                return Ok(None);
            }
            let (frame, body) = editable_paragraph(p, scale, true, wrap);
            if common.get_or_insert(frame.clone()) != &frame {
                return Ok(None);
            }
            items.push(format!("{marker} {}", body.replace('\n', "\n  ")));
        }
        let slot = slots.bind(role, format!("[\n{}\n]", items.join("\n")));
        let (style, kind, settings) =
            self.list_style(first, 0., scale, &format!("pptx-item-count({slot})"))?;
        Ok(Some(format!(
            "#context {{ {style}\nset {kind}({settings})\npptx-style-items({slot}, item => [{}])\n}}\n",
            common.unwrap()
        )))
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
                "text({}, size: {}pt, fill: {}, {})",
                Face::new(font, false).arguments(),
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
        let (style, kind, settings) =
            self.list_style(first, parent_indent, scale, &items.len().to_string())?;
        Ok((
            index,
            format!(
                "#context {{\n{style}\n{kind}({settings} {} )\n}}\n",
                items.join(",\n")
            ),
        ))
    }

    fn list_style(
        &mut self,
        first: &Paragraph,
        parent_indent: f64,
        scale: f64,
        count: &str,
    ) -> Result<(String, &'static str, String)> {
        let bullet = first.bullet.as_ref().unwrap();
        let indent = (first.margin_left + first.indent - parent_indent) * scale;
        let body_offset = -first.indent * scale;
        let (function, marker_args, marker) = if let Bullet::Number { scheme, start } = bullet {
            let pattern = numbering(scheme)?;
            let start = start.unwrap_or(1);
            (
                "enum",
                format!("numbering: {}, start: {start},", quote(pattern)),
                format!("numbering({}, {start} + {count} - 1)", quote(pattern)),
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
        let marker_color = first.runs.first().map_or([0, 0, 0, 255], |r| r.style.color);
        let face = Face::new(font, false);
        let style = format!(
            "set text(font: {}, size: {}pt, fill: {})\nset par(leading: {}pt - measure(text({}, size: {}pt, \"Mg\")).height)",
            quote(face.family),
            number(size),
            color(marker_color),
            number(first.line_spacing * scale),
            face.arguments(),
            number(size)
        );
        let settings = format!(
            "tight: true, spacing: auto, indent: {}pt, body-indent: {}pt - measure({marker}).width, {marker_args}",
            number(indent),
            number(body_offset)
        );
        Ok((style, function, settings))
    }
}

/// WordArt measures its glyphs before fitting them. Reference the same editable
/// run in both passes, including when the author changes its text or equation.
fn fitted_text(
    block: &TextBlock,
    mut slots: Option<(&mut super::editable::Slots, &str)>,
) -> String {
    let scale = block.font_scale.unwrap_or(1.);
    let mut measured = Vec::new();
    let mut fitted = Vec::new();
    for paragraph in &block.paragraphs {
        let mut natural = String::new();
        let mut final_size = String::new();
        for run in &paragraph.runs {
            let body = if let Some((slots, role)) = &mut slots {
                let body = run_content(run, true);
                format!("#{}", slots.bind(role, format!("[{body}]")))
            } else {
                run_content(run, false)
            };
            let mut plain = run.clone();
            plain.style.outline = None;
            natural.push_str(&decorate(&plain, run_args(&plain, scale, ""), body.clone()));
            final_size.push_str(&decorate(run, run_args(run, scale, " * fit"), body));
        }
        measured.push(natural);
        fitted.push(final_size);
    }
    // Resize the font before fitting the width to keep its DrawingML outline thickness.
    let body = format!(
        "#context {{ let natural = box[#set text(top-edge: \"bounds\", bottom-edge: \"bounds\");{}]; let fit = {}pt / calc.max(measure(natural).height, 0.01pt); let body = box[#set text(top-edge: \"bounds\", bottom-edge: \"bounds\");{}]; scale(x: {}pt / calc.max(measure(body).width, 0.01pt) * 100%, origin: top + left, reflow: false, body) }}",
        measured.join("#linebreak()"),
        number(block.bounds.height),
        fitted.join("#linebreak()"),
        number(block.bounds.width)
    );
    rotate_body(body, block.text_rotation)
}

fn text_frame(block: &TextBlock, mut content: String) -> Result<String> {
    if block.columns > 1 {
        content = format!(
            "#columns({}, gutter: {}pt)[{content}]",
            block.columns,
            number(block.column_spacing)
        );
    }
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
                body = format!("#rotate(90deg, origin: center + horizon, reflow: false)[{body}]")
            }
            "vert270" => {
                body = format!("#rotate(-90deg, origin: center + horizon, reflow: false)[{body}]")
            }
            "horz" => {}
            _ => bail!("unsupported vertical text orientation: {vertical}"),
        }
    }
    Ok(rotate_body(body, block.text_rotation))
}

fn rotate_body(body: String, angle: f64) -> String {
    if angle.abs() < 1e-8 {
        body
    } else {
        format!(
            "#rotate({}deg, origin: center + horizon, reflow: false)[{body}]",
            number(angle)
        )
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
    if p.runs.iter().all(|r| r.text.is_empty() && r.math.is_none()) {
        return format!(
            "#v({}pt, weak: false)\n",
            number((p.space_before + p.line_spacing + p.space_after) * scale)
        );
    }
    paragraph_frame(p, scale, in_list, wrap, paragraph_runs(p, scale))
}

fn paragraph_runs(p: &Paragraph, scale: f64) -> String {
    // DrawingML ignores trailing paragraph whitespace when wrapping. Typst
    // literal text retains it and can push the preceding word onto a new line.
    let last = p
        .runs
        .iter()
        .rposition(|r| r.math.is_some() || !r.text.trim_end_matches([' ', '\t']).is_empty());
    p.runs
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if last.is_none_or(|last| i >= last) {
                let mut r = r.clone();
                r.text.truncate(r.text.trim_end_matches([' ', '\t']).len());
                run(&r, scale)
            } else {
                run(r, scale)
            }
        })
        .collect::<String>()
}

pub(super) fn editable_paragraph(
    p: &Paragraph,
    scale: f64,
    in_list: bool,
    wrap: bool,
) -> (String, String) {
    if let Some(first) = p.runs.first()
        && (p.runs.len() == 1
            || p.runs.iter().all(|r| {
                r.style == first.style
                    && r.style.letter_spacing == 0.
                    && r.hyperlink.is_none()
                    && r.first_slide_number.is_none()
                    && r.math.is_none()
            }))
    {
        let mut r = first.clone();
        if p.runs.len() > 1 {
            r.text = p.runs.iter().map(|r| r.text.as_str()).collect();
        }
        r.text.truncate(r.text.trim_end_matches([' ', '\t']).len());
        let body = run_content(&r, true);
        let item = decorate(&r, run_args(&r, scale, ""), "#item".into());
        return (paragraph_frame(p, scale, in_list, wrap, item), body);
    }
    let body = paragraph_runs(p, scale);
    (
        paragraph_frame(p, scale, in_list, wrap, "#item".into()),
        body,
    )
}

fn paragraph_frame(p: &Paragraph, scale: f64, in_list: bool, wrap: bool, body: String) -> String {
    let size = p
        .runs
        .iter()
        .map(|r| r.style.size)
        .fold(0., f64::max)
        .max(1.)
        * scale;
    let metric_run = p
        .runs
        .iter()
        .max_by(|a, b| a.style.size.total_cmp(&b.style.size));
    let font = metric_run.map_or("Arial", |r| r.style.font.as_str());
    let face = Face::new(font, metric_run.is_some_and(|r| r.style.bold));
    let leading = format!(
        "{}pt - measure(text({}, size: {}pt, \"Mg\")).height",
        number(p.line_spacing * scale),
        face.arguments(),
        number(size),
    );
    let alignment = match p.alignment.as_str() {
        "ctr" => "center",
        "r" => "right",
        _ => "left",
    };
    let justify = matches!(p.alignment.as_str(), "just" | "justLow" | "dist");
    let left = if in_list { 0. } else { p.margin_left * scale };
    let indent = if in_list { 0. } else { p.indent * scale };
    let body = if wrap { body } else { format!("#box[{body}]") };
    let rtl = if p.rtl { "#set text(dir: rtl)\n" } else { "" };
    format!(
        "#v({}pt, weak: false)\n#context [#block(width: 100%, breakable: false, inset: (left: {}pt, right: {}pt))[\n{rtl}#set text(size: {}pt, hyphenate: false)\n#set par(linebreaks: \"simple\", leading: {}, spacing: 0pt, first-line-indent: (amount: {}pt, all: true), justify: {justify})\n#align({alignment})[{body}]\n]]\n#v({}pt, weak: false)\n",
        number(p.space_before * scale),
        number(left),
        number(p.margin_right * scale),
        number(size),
        leading,
        number(indent),
        number(p.space_after * scale)
    )
}

fn run(run: &Run, scale: f64) -> String {
    decorated_run(run, run_args(run, scale, ""))
}

fn run_args(run: &Run, scale: f64, runtime_scale: &str) -> Vec<String> {
    let s = &run.style;
    let mut args = vec![
        Face::new(&s.font, s.bold).arguments(),
        format!("size: {}pt{runtime_scale}", number(s.size * scale)),
        format!(
            "fill: {}",
            s.fill.as_ref().map_or_else(|| color(s.color), brush)
        ),
    ];
    if s.italic {
        args.push("style: \"italic\"".into());
    }
    if s.baseline != 0. {
        args.push(format!(
            "baseline: {}pt{runtime_scale}",
            number(-s.baseline * scale)
        ));
    }
    if s.letter_spacing != 0. {
        let amount = number(s.letter_spacing * scale);
        if !run.text.is_empty() && run.text.chars().all(|c| matches!(c, ' ' | '\u{a0}')) {
            // Tracking does not affect an isolated terminal space in Typst.
            // Apply the stored advance to each space without adding it twice.
            args.push("tracking: 0pt".into());
            args.push(format!("spacing: 100% + {amount}pt{runtime_scale}"));
        } else {
            args.push(format!("tracking: {amount}pt{runtime_scale}"));
        }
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
    args
}

pub(super) fn decorated_run(run: &Run, args: Vec<String>) -> String {
    decorate(run, args, run_content(run, false))
}

fn slide_number(first_number: i64) -> String {
    let counter = r#"counter("typptx-slide").get().first()"#;
    // The counter holds the number of completed logical slides at this location.
    format!("#context str({counter} + {first_number})")
}

pub(super) fn run_content(run: &Run, markup: bool) -> String {
    if let Some(first_number) = run.first_slide_number {
        slide_number(first_number)
    } else if let Some(m) = &run.math {
        math::equation(m, run)
    } else {
        run.text
            .split('\n')
            .map(|s| {
                s.split('\t')
                    .map(|s| {
                        if markup {
                            super::editable::literal(s)
                        } else {
                            format!("#({})", quote(s))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("#h(2em)")
            })
            .collect::<Vec<_>>()
            .join(if markup { "\\\n" } else { "#linebreak()" })
    }
}

pub(super) fn decorate(run: &Run, args: Vec<String>, mut body: String) -> String {
    let s = &run.style;
    if run.math.is_none() {
        body = match s.capitalization.as_deref() {
            Some("all") => format!("#upper[{body}]"),
            Some("small") => format!("#smallcaps[{body}]"),
            _ => body,
        };
    }
    if !args.is_empty() {
        body = format!("#text({})[{body}]", args.join(", "));
    }
    if let Some(highlight) = s.highlight {
        body = format!(
            "#highlight(fill: {}, extent: 0pt)[{body}]",
            color(highlight)
        );
    }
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
