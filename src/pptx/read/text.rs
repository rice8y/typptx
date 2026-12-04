use super::{
    Context, math,
    package::{
        boolean, child, children, coordinate, descendant, measure, number, percent,
        supported_element,
    },
};
use crate::ir::{Brush, Bullet, Paragraph, Rect, Run, TextBlock, TextStyle};
use anyhow::{Result, ensure};
use roxmltree::Node;

mod fonts;

pub(super) fn base_style(ctx: &Context<'_>) -> TextStyle {
    TextStyle {
        capitalization: None,
        highlight: None,
        rtl: false,
        font: ctx.theme.minor.clone(),
        pitch_family: 0,
        size: 18.,
        baseline: 0.,
        kerning: true,
        letter_spacing: 0.,
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        color: [0, 0, 0, 255],
        fill: None,
        outline: None,
        language: "en".into(),
    }
}

pub(super) fn block<'a>(
    ctx: &mut Context<'_>,
    layers: &[Node<'a, 'a>],
    roots: &[Node<'a, 'a>],
    bounds: Rect,
) -> Result<TextBlock> {
    let shape = *layers.last().unwrap();
    let body = child(shape, "txBody").unwrap();
    let diagram_style = super::diagram::text_style(shape, roots)?;
    let default_role = if layers
        .iter()
        .any(|n| super::inheritance::placeholder(*n).is_some())
    {
        "obj"
    } else {
        "other"
    };
    let role = layers
        .iter()
        .rev()
        .find_map(|n| descendant(*n, "ph").and_then(|n| n.attribute("type")))
        .unwrap_or(default_role);
    let mut styles = Vec::new();
    for root in roots {
        if root.tag_name().name() == "txStyles" {
            let style = match role {
                "title" | "ctrTitle" => "titleStyle",
                "body" | "obj" | "subTitle" => "bodyStyle",
                _ => "otherStyle",
            };
            if let Some(n) = child(*root, style) {
                styles.push(n);
            }
        } else {
            styles.push(*root);
        }
    }
    let mut inset = [3.6, 7.2, 3.6, 7.2];
    let mut wrap = true;
    let mut anchor = None;
    let mut vertical = None;
    let mut scale = None;
    let mut line_space_reduction = 0.;
    let mut columns = 1;
    let mut column_spacing = 0.;
    let mut fit_to_frame = false;
    let mut text_rotation = 0.;
    let mut base = base_style(ctx);
    for layer in layers {
        if *layer == shape
            && let Some(style) = diagram_style
                .and_then(|n| super::diagram::child(n, "style"))
                .and_then(|n| child(n, "fontRef"))
                .or_else(|| child(*layer, "style").and_then(|n| child(n, "fontRef")))
        {
            base.font = if style.attribute("idx") == Some("major") {
                ctx.theme.major.clone()
            } else {
                ctx.theme.minor.clone()
            };
            if let Some(color) = ctx.theme.color(style, None) {
                base.color = color;
            }
        }
        if let Some(body) = child(*layer, "txBody") {
            if let Some(list) = child(body, "lstStyle") {
                styles.push(list);
            }
            if let Some(p) = child(body, "bodyPr") {
                for (i, key) in ["tIns", "rIns", "bIns", "lIns"].iter().enumerate() {
                    if p.attribute(*key).is_some() {
                        inset[i] = coordinate(p, key, 0.);
                    }
                }
                if let Some(v) = p.attribute("wrap") {
                    wrap = v != "none";
                }
                if let Some(v) = p.attribute("anchor") {
                    anchor = Some(v.into());
                }
                if let Some(v) = p.attribute("vert") {
                    vertical = (v != "horz").then(|| v.into());
                }
                if let Some(fit) = child(p, "normAutofit") {
                    scale = Some(percent(fit, "fontScale", 1.).clamp(0.01, 10.));
                    line_space_reduction = percent(fit, "lnSpcReduction", 0.).clamp(0., 1.);
                } else if child(p, "noAutofit")
                    .or_else(|| child(p, "spAutoFit"))
                    .is_some()
                {
                    scale = None;
                    line_space_reduction = 0.;
                }
                if p.attribute("numCol").is_some() {
                    columns = number(p, "numCol", 1.).clamp(1., 16.) as u32;
                }
                if p.attribute("spcCol").is_some() {
                    column_spacing = (number(p, "spcCol", 0.) / 12700.).max(0.);
                }
                if let Some(warp) = child(p, "prstTxWarp") {
                    fit_to_frame = warp.attribute("prst") == Some("textPlain");
                }
                if p.attribute("rot").is_some() {
                    text_rotation = number(p, "rot", 0.) / 60_000.;
                }
                if child(p, "prstTxWarp").is_some_and(|n| {
                    !matches!(n.attribute("prst"), Some("textNoShape" | "textPlain"))
                }) {
                    ctx.issue(
                        "unsupported_pptx_text",
                        "Warped WordArt text is unsupported.",
                    );
                }
            }
        }
    }
    ensure!(
        vertical
            .as_deref()
            .is_none_or(|v| matches!(v, "horz" | "vert" | "vert270")),
        "unsupported vertical text orientation"
    );
    ctx.check_property_effects(
        &layers
            .iter()
            .filter_map(|n| child(*n, "txBody").and_then(|b| child(b, "bodyPr")))
            .collect::<Vec<_>>(),
    );
    if let Some(properties) = diagram_style.and_then(|n| super::diagram::child(n, "txPr")) {
        ctx.check_property_effects(&[properties]);
    }
    let paragraphs =
        paragraphs_with_reduction(ctx, body, &styles, Some(base), line_space_reduction)?;
    let placeholder = (role != "other").then(|| role.to_owned());
    let role = if paragraphs.iter().any(|p| p.bullet.is_some()) {
        "list"
    } else if matches!(role, "title" | "ctrTitle") {
        "heading"
    } else {
        "text"
    };
    Ok(TextBlock {
        placeholder,
        text_rotation,
        columns,
        column_spacing,
        fit_to_frame,
        inset,
        vertical_alignment: anchor,
        mirror_x: false,
        vertical,
        clip: None,
        font_scale: scale,
        source_id: ctx.source.clone(),
        role: role.into(),
        bounds,
        paragraphs,
        wrap,
    })
}

pub(super) fn paragraphs<'a>(
    ctx: &mut Context<'_>,
    body: Node<'a, 'a>,
    defaults: &[Node<'a, 'a>],
    base: Option<TextStyle>,
) -> Result<Vec<Paragraph>> {
    if let Some(properties) = child(body, "bodyPr") {
        ctx.check_property_effects(&[properties]);
    }
    paragraphs_with_reduction(ctx, body, defaults, base, 0.)
}

fn paragraphs_with_reduction<'a>(
    ctx: &mut Context<'_>,
    body: Node<'a, 'a>,
    defaults: &[Node<'a, 'a>],
    base: Option<TextStyle>,
    line_space_reduction: f64,
) -> Result<Vec<Paragraph>> {
    let mut out = Vec::new();
    for p in children(body, "p") {
        let local = child(p, "pPr");
        let level = local.map_or(0., |n| number(n, "lvl", 0.)).clamp(0., 8.) as u8;
        let key = format!("lvl{}pPr", level + 1);
        let mut props = Vec::new();
        for node in defaults.iter().copied().chain(child(body, "lstStyle")) {
            if node.tag_name().name() == "pPr" {
                props.push(node);
            } else if let Some(n) = child(node, &key) {
                props.push(n);
            }
        }
        props.extend(local);
        let base = base.clone().unwrap_or_else(|| base_style(ctx));
        let run_defaults: Vec<_> = defaults
            .iter()
            .copied()
            .filter(|n| n.tag_name().name() == "font")
            .chain(props.iter().filter_map(|p| child(*p, "defRPr")))
            .collect();
        let mut style = resolve_style(ctx, &base, &run_defaults);
        let mut runs = Vec::new();
        for node in p
            .children()
            .filter(|n| n.is_element() && !matches!(n.tag_name().name(), "pPr" | "endParaRPr"))
        {
            inline(ctx, node, &base, &run_defaults, &mut runs)?;
        }
        let justification = math::justification(p)?;
        for run in &mut runs {
            if run.math.is_some() && !run.math_inline {
                run.math_justification = Some(justification);
            }
        }
        if runs.is_empty() {
            let mut properties = run_defaults.clone();
            properties.extend(child(p, "endParaRPr"));
            ctx.check_property_effects(&properties);
            style = resolve_style(ctx, &base, &properties);
            style.font = ctx.theme.font(&style.font);
            runs.push(run(String::new(), style.clone()));
        }
        let size = runs.iter().map(|r| r.style.size).fold(style.size, f64::max);
        let mut paragraph = Paragraph {
            rtl: false,
            margin_right: 0.,
            runs,
            lines: Vec::new(),
            level,
            bullet: None,
            margin_left: 0.,
            indent: 0.,
            alignment: "l".into(),
            line_spacing: size * 1.2,
            space_before: 0.,
            space_after: 0.,
            tab_stops: Vec::new(),
            break_latin: false,
        };
        let mut percentage_spacing = true;
        for prop in &props {
            if let Some(v) = prop.attribute("algn") {
                paragraph.alignment = v.into();
            }
            if prop.attribute("marL").is_some() {
                paragraph.margin_left = number(*prop, "marL", 0.) / 12700.;
            }
            if prop.attribute("marR").is_some() {
                paragraph.margin_right = number(*prop, "marR", 0.) / 12700.;
            }
            if prop.attribute("indent").is_some() {
                paragraph.indent = number(*prop, "indent", 0.) / 12700.;
            }
            if prop.attribute("rtl").is_some() {
                paragraph.rtl = boolean(*prop, "rtl", false);
            }
            if prop.attribute("latinLnBrk").is_some() {
                paragraph.break_latin = boolean(*prop, "latinLnBrk", false);
            }
            for (key, slot, baseline) in [
                ("lnSpc", &mut paragraph.line_spacing, size * 1.2),
                ("spcBef", &mut paragraph.space_before, size),
                ("spcAft", &mut paragraph.space_after, size),
            ] {
                if let Some(n) = child(*prop, key) {
                    if let Some(n) = child(n, "spcPts") {
                        *slot = number(n, "val", 0.) / 100.;
                        if key == "lnSpc" {
                            percentage_spacing = false;
                        }
                    } else if let Some(n) = child(n, "spcPct") {
                        *slot = percent(n, "val", 1.) * baseline;
                        if key == "lnSpc" {
                            percentage_spacing = true;
                        }
                    }
                }
            }
            if let Some(tabs) = child(*prop, "tabLst") {
                paragraph.tab_stops = children(tabs, "tab")
                    .map(|t| coordinate(t, "pos", 0.))
                    .collect();
                if children(tabs, "tab").next().is_some() {
                    ctx.issue(
                        "pptx_tabs",
                        "Tab stops are approximated as fixed spacing in generated Typst.",
                    );
                }
            }
        }
        // DrawingML subtracts percentage points from percentage line spacing;
        // fixed point spacing and paragraph before/after spacing are unaffected.
        if percentage_spacing {
            paragraph.line_spacing =
                (paragraph.line_spacing - line_space_reduction * size * 1.2).max(0.);
        }
        if paragraph
            .runs
            .iter()
            .any(|r| !r.text.is_empty() || r.math.is_some())
        {
            paragraph.bullet = bullet(ctx, &props, &style)?;
        }
        if paragraph.rtl {
            std::mem::swap(&mut paragraph.margin_left, &mut paragraph.margin_right);
        }
        out.push(paragraph);
    }
    Ok(out)
}

fn run(text: String, style: TextStyle) -> Run {
    Run {
        text,
        style,
        hyperlink: None,
        first_slide_number: None,
        math: None,
        math_inline: false,
        math_justification: None,
        advances: Vec::new(),
        source_line: 0,
        source_width: None,
    }
}

fn inline(
    ctx: &mut Context<'_>,
    node: Node<'_, '_>,
    base: &TextStyle,
    defaults: &[Node<'_, '_>],
    out: &mut Vec<Run>,
) -> Result<()> {
    if !supported_element(node) {
        ctx.issue(
            "unsupported_pptx_text",
            format!(
                "Unsupported text namespace: {:?}",
                node.tag_name().namespace()
            ),
        );
        return Ok(());
    }
    let mut properties = defaults.to_vec();
    properties.extend(child(node, "rPr"));
    ctx.check_property_effects(&properties);
    match node.tag_name().name() {
        "r" | "fld" => {
            let mut style = resolve_style(ctx, base, &properties);
            // Office displays baseline-shifted runs at two thirds of their
            // nominal size. Mirror the writer's compensation, after resolving
            // the baseline and kerning threshold from the nominal size.
            if style.baseline.abs() > 0.001 {
                style.size *= 2. / 3.;
            }
            let is_number =
                node.tag_name().name() == "fld" && node.attribute("type") == Some("slidenum");
            let value = if is_number {
                ctx.slide_number.to_string()
            } else {
                children(node, "t").filter_map(|t| t.text()).collect()
            };
            let hyperlink = child(node, "rPr")
                .and_then(|p| child(p, "hlinkClick"))
                .and_then(|n| ctx.hyperlink(n));
            for (value, font, pitch) in fonts::segments(ctx, &value, &properties, &style) {
                let mut style = style.clone();
                style.font = font;
                style.pitch_family = pitch;
                let mut r = run(value, style);
                r.first_slide_number = is_number.then(|| ctx.slide_number - (ctx.page as i64 - 1));
                r.hyperlink = hyperlink.clone();
                out.push(r);
            }
        }
        "br" => out.push(run("\n".into(), resolve_style(ctx, base, &properties))),
        "m" | "oMath" | "oMathPara" => {
            let math_node = if matches!(node.tag_name().name(), "oMath" | "oMathPara") {
                Some(node)
            } else {
                descendant(node, "oMathPara").or_else(|| descendant(node, "oMath"))
            };
            if let Some(n) = math_node {
                let mut style = resolve_style(ctx, base, defaults);
                style.font = "Cambria Math".into();
                let drawing_properties = || {
                    n.descendants().filter(|n| {
                        n.has_tag_name((
                            "http://schemas.openxmlformats.org/drawingml/2006/main",
                            "rPr",
                        ))
                    })
                };
                if let Some(props) = drawing_properties().next() {
                    apply_style(ctx, &mut style, props);
                    // Older dimension-only controls have no paint.
                    // Recover the equation's paint from its content
                    // without adopting a sizing glyph's font size.
                    if ctx.theme.brush(props, None).is_none()
                        && let Some(paint) =
                            drawing_properties().find_map(|p| ctx.theme.brush(p, None))
                    {
                        match paint {
                            Brush::Solid { color } => {
                                style.color = color;
                                style.fill = None;
                            }
                            fill => style.fill = Some(fill),
                        }
                    }
                }
                if style.baseline.abs() > 0.001 {
                    style.size *= 2. / 3.;
                }
                match math::read_with_style(n, &style, &ctx.theme) {
                    Ok(m) => {
                        let mut r = run(crate::math::plain(&m), style);
                        r.math = Some(m);
                        r.math_inline = n.tag_name().name() != "oMathPara";
                        out.push(r);
                    }
                    Err(e) => ctx.issue("unsupported_pptx_math", format!("{e:#}")),
                }
            } else {
                ctx.issue("unsupported_pptx_math", "Unrecognized Office Math wrapper");
            }
        }
        _ => ctx.issue(
            "unsupported_pptx_text",
            format!("Unknown text content: {}", node.tag_name().name()),
        ),
    }
    Ok(())
}

fn resolve_style(
    ctx: &mut Context<'_>,
    base: &TextStyle,
    properties: &[Node<'_, '_>],
) -> TextStyle {
    let mut style = base.clone();
    for p in properties {
        apply_style(ctx, &mut style, *p);
    }
    // Relative values remain unresolved until the most specific size is known.
    let threshold = properties
        .iter()
        .rev()
        .find(|p| p.attribute("kern").is_some())
        .map_or(12., |p| number(*p, "kern", 0.) / 100.);
    // PowerPoint uses a 12 pt threshold when kern is absent. An explicit zero
    // disables kerning; both decisions use the final nominal run size.
    style.kerning = threshold > 0. && threshold <= style.size;
    if let Some(p) = properties
        .iter()
        .rev()
        .find(|p| p.attribute("baseline").is_some())
    {
        style.baseline = percent(*p, "baseline", 0.) * style.size;
    }
    style
}

pub(super) fn apply_style(ctx: &mut Context<'_>, style: &mut TextStyle, p: Node<'_, '_>) {
    if p.attribute("sz").is_some() {
        style.size = (number(p, "sz", 1800.) / 100.).clamp(0.01, 4000.);
    }
    if p.attribute("b").is_some() {
        style.bold = boolean(p, "b", false);
    }
    if p.attribute("i").is_some() {
        style.italic = boolean(p, "i", false);
    }
    if let Some(v) = p.attribute("u") {
        style.underline = v != "none";
    }
    if let Some(v) = p.attribute("strike") {
        style.strike = v != "noStrike";
    }
    if p.attribute("kern").is_some() {
        style.kerning = number(p, "kern", 0.) > 0. && number(p, "kern", 0.) / 100. <= style.size;
    }
    if p.attribute("spc").is_some() {
        style.letter_spacing = p
            .attribute("spc")
            .and_then(|s| measure(s, 100.))
            .unwrap_or(0.);
    }
    if p.attribute("baseline").is_some() {
        style.baseline = percent(p, "baseline", 0.) * style.size;
    }
    if let Some(v) = p.attribute("lang") {
        style.language = v.into();
    }
    if let Some(font) = child(p, "latin")
        .or_else(|| child(p, "ea"))
        .or_else(|| child(p, "cs"))
    {
        if let Some(name) = font.attribute("typeface") {
            style.font = ctx.theme.font(name);
        }
        style.pitch_family = number(font, "pitchFamily", 0.) as u8;
    }
    ctx.check_gradient(p);
    if let Some(brush) = ctx.theme.brush(p, None) {
        if let Brush::Solid { color } = brush {
            style.color = color;
            style.fill = None;
        } else {
            style.fill = Some(brush);
        }
    }
    if child(p, "noFill").is_some() {
        style.color = [0; 4];
        style.fill = None;
    }
    if let Some(highlight) = child(p, "highlight") {
        style.highlight = ctx.theme.color(highlight, None);
    }
    if let Some(line) = child(p, "ln") {
        ctx.check_gradient(line);
        style.outline = ctx.theme.stroke(line, None);
    }
    if let Some(rtl) = child(p, "rtl") {
        style.rtl = boolean(rtl, "val", true);
    }
    if let Some(cap) = p.attribute("cap") {
        style.capitalization = match cap {
            "none" => None,
            "all" => Some(cap.into()),
            "small" => {
                ctx.issue(
                    "pptx_font_feature",
                    "Small capitals use the font's OpenType smcp feature in Typst; fonts without that feature retain normal letterforms.",
                );
                Some(cap.into())
            }
            _ => {
                ctx.issue(
                    "unsupported_pptx_text",
                    format!("Unknown capitalization: {cap}"),
                );
                None
            }
        };
    }
}

fn bullet(
    ctx: &mut Context<'_>,
    props: &[Node<'_, '_>],
    style: &TextStyle,
) -> Result<Option<Bullet>> {
    let choice = props.iter().rev().find_map(|p| {
        p.children().find(|n| {
            matches!(
                n.tag_name().name(),
                "buNone" | "buChar" | "buAutoNum" | "buBlip"
            )
        })
    });
    let Some(choice) = choice else {
        return Ok(None);
    };
    if choice.tag_name().name() == "buNone" {
        return Ok(None);
    }
    let mut font = style.font.clone();
    let mut size = style.size;
    let mut color = style.color;
    for p in props {
        if let Some(n) = child(*p, "buFont") {
            font = ctx.theme.font(n.attribute("typeface").unwrap_or(""));
        }
        if let Some(n) = child(*p, "buSzPts") {
            size = number(n, "val", style.size * 100.) / 100.;
        }
        if let Some(n) = child(*p, "buSzPct") {
            size = percent(n, "val", 1.) * style.size;
        }
        if child(*p, "buSzTx").is_some() {
            size = style.size;
        }
        if child(*p, "buFontTx").is_some() {
            font = style.font.clone();
        }
        if let Some(n) = child(*p, "buClr") {
            color = ctx.theme.color(n, None).unwrap_or(style.color);
        }
        if child(*p, "buClrTx").is_some() {
            color = style.color;
        }
    }
    Ok(Some(match choice.tag_name().name() {
        "buChar" => Bullet::Character {
            character: choice.attribute("char").unwrap_or("•").into(),
            font,
            color,
            size,
        },
        "buAutoNum" => {
            let start = number(choice, "startAt", 1.);
            ensure!((1.0..=32767.0).contains(&start), "invalid list start");
            Bullet::Number {
                scheme: choice.attribute("type").unwrap_or("arabicPeriod").into(),
                start: Some(start as u32),
            }
        }
        "buBlip" => {
            let blip = child(choice, "blip")
                .ok_or_else(|| anyhow::anyhow!("picture bullet has no image"))?;
            let (extension, bytes, svg) = ctx.image(blip)?;
            Bullet::Picture {
                size: size * 0.7,
                extension,
                bytes,
                svg,
            }
        }
        _ => unreachable!(),
    }))
}
