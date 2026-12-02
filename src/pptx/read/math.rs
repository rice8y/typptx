use super::package::{child, children};
use crate::ir::{Brush, MathExpr as M, MathStyle, TextStyle};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;
use std::collections::HashMap;

pub(super) fn settings(root: Node<'_, '_>) -> Result<Option<crate::ir::MathSettings>> {
    let Some(ext) = child(root, "extLst").and_then(|list| {
        children(list, "ext")
            .find(|ext| ext.attribute("uri") == Some(crate::pptx::math::SETTINGS_URI))
    }) else {
        return Ok(None);
    };
    let Some(properties) = child(ext, "m").and_then(|m| child(m, "mathPr")) else {
        return Ok(None);
    };
    let settings = crate::ir::MathSettings {
        break_binary: property(properties, "brkBin").unwrap_or("before").parse()?,
        break_subtraction: property(properties, "brkBinSub").unwrap_or("--").parse()?,
    };
    Ok(Some(settings))
}

pub(super) fn justification(paragraph: Node<'_, '_>) -> Result<crate::ir::MathJustification> {
    // DrawingML uses the first jc for all math in the containing text paragraph.
    let first = paragraph
        .descendants()
        .filter(|node| node.tag_name().name() == "oMathPara")
        .find_map(|node| child(node, "oMathParaPr").and_then(|props| child(props, "jc")));
    first
        .and_then(|node| attr(node, "val"))
        .unwrap_or("centerGroup")
        .parse()
}

#[cfg(test)]
fn read(node: Node<'_, '_>) -> Result<M> {
    expression(&Reader::default(), node, 0)
}

pub(super) fn read_with_style(
    node: Node<'_, '_>,
    style: &TextStyle,
    theme: &super::theme::Theme,
) -> Result<M> {
    let mut reader = Reader::default();
    let base = Format {
        size: style.size,
        baseline: style.baseline,
        fill: style
            .fill
            .clone()
            .unwrap_or(Brush::Solid { color: style.color }),
    };
    reader.collect(node, &base, theme, 0)?;
    expression(&reader, node, 0)
}

#[derive(Clone)]
struct Format {
    size: f64,
    baseline: f64,
    fill: Brush,
}
struct Change {
    scale: f64,
    offset: f64,
    fill: Option<Brush>,
}
#[derive(Default)]
struct Reader {
    changes: HashMap<roxmltree::NodeId, Change>,
}

fn drawing_properties<'a, 'i>(n: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    n.children().find(|n| {
        n.has_tag_name((
            "http://schemas.openxmlformats.org/drawingml/2006/main",
            "rPr",
        ))
    })
}

impl Reader {
    fn collect(
        &mut self,
        n: Node<'_, '_>,
        parent: &Format,
        theme: &super::theme::Theme,
        depth: usize,
    ) -> Result<()> {
        ensure!(depth < 128, "Office Math nesting exceeds 128 levels");
        let props = if n.tag_name().name() == "r" {
            drawing_properties(n)
        } else {
            n.children()
                .filter(|n| n.tag_name().name().ends_with("Pr"))
                .find_map(|p| child(p, "ctrlPr").and_then(drawing_properties))
        };
        let mut current = parent.clone();
        if let Some(props) = props {
            if let Some(size) = attr(props, "sz")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.)
            {
                current.size = size / 100.;
            }
            if let Some(offset) = attr(props, "baseline")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
            {
                current.baseline = offset / 100_000. * current.size;
                // DrawingML applies its script scaling when baseline is set;
                // the writer compensates for it in the nominal font size.
                if offset.abs() > 0. {
                    current.size *= 2. / 3.;
                }
            }
            if let Some(fill) = theme.brush(props, None) {
                current.fill = fill;
            }
            if child(props, "noFill").is_some() {
                current.fill = Brush::Solid { color: [0; 4] };
            }
        }
        let scale = current.size / parent.size;
        let offset = (current.baseline - parent.baseline) / parent.size;
        let fill = (current.fill != parent.fill).then(|| current.fill.clone());
        if (scale - 1.).abs() > 1e-6 || offset.abs() > 1e-6 || fill.is_some() {
            self.changes.insert(
                n.id(),
                Change {
                    scale,
                    offset,
                    fill,
                },
            );
        }
        for child in math_children(n) {
            self.collect(child, &current, theme, depth + 1)?;
        }
        Ok(())
    }

    fn wrap(&self, n: Node<'_, '_>, mut value: M) -> M {
        if let Some(change) = self.changes.get(&n.id()) {
            if let Some(fill) = &change.fill {
                value = M::Styled {
                    body: Box::new(value),
                    style: MathStyle {
                        fill: Some(fill.clone()),
                        ..Default::default()
                    },
                };
            }
            if (change.scale - 1.).abs() > 1e-6 || change.offset.abs() > 1e-6 {
                value = M::Sized {
                    body: Box::new(value),
                    scale: change.scale,
                    offset: change.offset,
                };
            }
        }
        value
    }
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}
fn property<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name).and_then(|n| attr(n, "val"))
}
fn flag(node: Node<'_, '_>, name: &str, default: bool) -> bool {
    child(node, name).map_or(default, |n| {
        attr(n, "val").is_none_or(|v| matches!(v, "1" | "true" | "on"))
    })
}

fn sequence(reader: &Reader, nodes: &[Node<'_, '_>], depth: usize) -> Result<M> {
    let mut seq = nodes
        .iter()
        .map(|&n| expression(reader, n, depth + 1))
        .collect::<Result<Vec<_>>>()?;
    Ok(if seq.len() == 1 {
        seq.pop().unwrap()
    } else {
        M::Sequence(seq)
    })
}

fn math_run_properties<'a, 'input>(n: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    n.children().find(|n| {
        n.tag_name().name() == "rPr"
            && n.tag_name().namespace()
                == Some("http://schemas.openxmlformats.org/officeDocument/2006/math")
    })
}

fn fence_font_size(n: Node<'_, '_>) -> Option<f64> {
    let p = n.children().find(|n| {
        n.tag_name().name() == "rPr"
            && n.tag_name().namespace()
                == Some("http://schemas.openxmlformats.org/drawingml/2006/main")
    })?;
    if attr(child(p, "latin")?, "typeface")? != "Cambria Math" {
        return None;
    }
    let size: f64 = attr(p, "sz")?.parse().ok()?;
    (size.is_finite() && size > 0.0).then_some(size)
}

fn fence_font_reset(n: Node<'_, '_>, size: f64) -> bool {
    n.tag_name().name() == "r"
        && children(n, "t")
            .filter_map(|t| t.text())
            .collect::<String>()
            == "\u{200b}"
        && math_run_properties(n).is_some_and(|p| flag(p, "nor", false))
        && fence_font_size(n) == Some(size)
}

fn fence_strut(n: Node<'_, '_>, ascent: bool) -> Option<f64> {
    use crate::math::layout::{STRUT_ASCENT, STRUT_DESCENT};
    if n.tag_name().name() != "phant" {
        return None;
    }
    let p = child(n, "phantPr")?;
    if flag(p, "show", true)
        || !flag(p, "zeroWid", false)
        || flag(p, "zeroAsc", false) == ascent
        || flag(p, "zeroDesc", false) != ascent
    {
        return None;
    }
    let e = child(n, "e")?;
    let runs: Vec<_> = e
        .children()
        .filter(|n| n.is_element() && !n.tag_name().name().ends_with("Pr"))
        .collect();
    if runs.len() != 1 || runs[0].tag_name().name() != "r" {
        return None;
    }
    let r = runs[0];
    if children(r, "t")
        .filter_map(|t| t.text())
        .collect::<String>()
        != "("
    {
        return None;
    }
    let p = math_run_properties(r)?;
    if !flag(p, "nor", false) || !flag(p, "lit", false) {
        return None;
    }
    Some(fence_font_size(r)? * if ascent { STRUT_ASCENT } else { STRUT_DESCENT })
}

fn math_children<'a, 'i>(n: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    n.children()
        .filter(|n| n.is_element() && !n.tag_name().name().ends_with("Pr"))
        .collect()
}

fn matrix_alignment(n: Node<'_, '_>) -> String {
    child(n, "mPr")
        .and_then(|p| p.descendants().find(|n| n.tag_name().name() == "mcJc"))
        .and_then(|n| attr(n, "val"))
        .unwrap_or("center")
        .into()
}

// The native writer splits augmented matrices at each vertical rule. Its
// zero-width row copies make every segment use the same row heights. Recover
// the visible cells when the same hidden row copy occurs in every segment.
// Edits change visible cells without updating these copies. Unrelated or
// inconsistent zero-width phantoms must still be reported as unsupported.
fn augmented_matrix(
    reader: &Reader,
    arguments: &[Node<'_, '_>],
    depth: usize,
) -> Result<Option<M>> {
    if arguments.len() < 2 {
        return Ok(None);
    }
    let mut rows: Vec<Vec<M>> = Vec::new();
    let mut helpers: Vec<Vec<Option<M>>> = Vec::new();
    let mut alignment = None;
    let mut separators = Vec::new();
    let mut columns = 0;
    for argument in arguments {
        let nodes = math_children(*argument);
        let [matrix] = nodes.as_slice() else {
            return Ok(None);
        };
        if matrix.tag_name().name() != "m" {
            return Ok(None);
        }
        let current_alignment = matrix_alignment(*matrix);
        if alignment.as_ref().is_some_and(|a| a != &current_alignment) {
            return Ok(None);
        }
        alignment = Some(current_alignment);
        let source_rows: Vec<_> = children(*matrix, "mr").collect();
        if source_rows.is_empty() || (!rows.is_empty() && source_rows.len() != rows.len()) {
            return Ok(None);
        }
        if rows.is_empty() {
            rows.resize_with(source_rows.len(), Vec::new);
            helpers.resize_with(source_rows.len(), Vec::new);
        }
        let mut width = None;
        for (i, row) in source_rows.into_iter().enumerate() {
            let cells: Vec<_> = children(row, "e").collect();
            if cells.is_empty() || width.is_some_and(|w| w != cells.len()) {
                return Ok(None);
            }
            width = Some(cells.len());
            let mut helper = None;
            for (j, cell) in cells.into_iter().enumerate() {
                let mut nodes = math_children(cell);
                if j == 0
                    && let Some(&last) = nodes.last()
                    && last.tag_name().name() == "phant"
                    && let Some(p) = child(last, "phantPr")
                    && !flag(p, "show", true)
                    && flag(p, "zeroWid", false)
                    && !flag(p, "zeroAsc", false)
                    && !flag(p, "zeroDesc", false)
                    && let Some(body) = child(last, "e")
                {
                    helper = Some(expression(reader, body, depth + 1)?);
                    nodes.pop();
                }
                rows[i].push(sequence(reader, &nodes, depth + 1)?);
            }
            helpers[i].push(helper);
        }
        columns += width.unwrap();
        separators.push(columns);
    }
    fn flatten<'a>(m: &'a M, out: &mut Vec<&'a M>) {
        if let M::Sequence(s) = m {
            for m in s {
                flatten(m, out);
            }
        } else {
            out.push(m);
        }
    }
    for copies in &helpers {
        if copies.iter().any(Option::is_some) && copies.iter().any(Option::is_none) {
            return Ok(None);
        }
        let mut expected = Vec::new();
        if let Some(Some(first)) = copies.first() {
            flatten(first, &mut expected);
        }
        for copy in copies.iter().flatten() {
            let mut actual = Vec::new();
            flatten(copy, &mut actual);
            if actual != expected {
                return Ok(None);
            }
        }
    }
    separators.pop();
    Ok(Some(M::Matrix {
        rows,
        alignment: alignment.unwrap(),
        separators,
    }))
}

fn expression(reader: &Reader, n: Node<'_, '_>, depth: usize) -> Result<M> {
    ensure!(depth < 128, "Office Math nesting exceeds 128 levels");
    let nested = |name: &str| -> Result<Box<M>> {
        Ok(Box::new(expression(
            reader,
            child(n, name)
                .with_context(|| format!("Office Math {} lacks {name}", n.tag_name().name()))?,
            depth + 1,
        )?))
    };
    let optional = |name: &str| -> Result<Option<Box<M>>> {
        child(n, name)
            .map(|n| expression(reader, n, depth + 1).map(Box::new))
            .transpose()
    };
    let props = |name: &str| child(n, name).unwrap_or(n);
    let value = match n.tag_name().name() {
        "oMathPara" => {
            let mut equations = children(n, "oMath")
                .map(|n| expression(reader, n, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            if equations.len() == 1 {
                equations.pop().unwrap()
            } else {
                M::Equations(equations)
            }
        }
        "oMath" | "e" | "num" | "den" | "deg" | "sub" | "sup" | "lim" | "fName" => {
            let nodes = n
                .children()
                .filter(|n| n.is_element() && !n.tag_name().name().ends_with("Pr"));
            let seq = nodes
                .map(|n| expression(reader, n, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            if seq.len() == 1 {
                seq.into_iter().next().unwrap()
            } else {
                M::Sequence(seq)
            }
        }
        "r" => {
            let text: String = children(n, "t").filter_map(|n| n.text()).collect();
            // Unescaped ampersands in an equation-array row are alignment
            // points; m:lit marks actual ampersand glyphs. Nested fractions
            // and other arguments establish their own math scope.
            let in_array = n.parent().is_some_and(|p| {
                p.tag_name().name() == "e"
                    && p.parent().is_some_and(|p| p.tag_name().name() == "eqArr")
            });
            let literal = math_run_properties(n).is_some_and(|p| flag(p, "lit", false));
            let body = if in_array && !literal && text.contains('&') {
                let mut parts = Vec::new();
                for (i, part) in text.split('&').enumerate() {
                    if i > 0 {
                        parts.push(M::AlignPoint);
                    }
                    if !part.is_empty() {
                        parts.push(M::Text(part.into()));
                    }
                }
                if parts.len() == 1 {
                    parts.pop().unwrap()
                } else {
                    M::Sequence(parts)
                }
            } else {
                M::Text(text)
            };
            let p = math_run_properties(n).unwrap_or(n);
            let normal = flag(p, "nor", false);
            let drawing = drawing_properties(n).unwrap_or(n);
            let style = property(p, "sty");
            let style = MathStyle {
                bold: if normal {
                    attr(drawing, "b").is_some_and(|v| matches!(v, "1" | "true" | "on"))
                } else {
                    matches!(style, Some("b" | "bi"))
                },
                italic: if normal {
                    Some(attr(drawing, "i").is_some_and(|v| matches!(v, "1" | "true" | "on")))
                } else {
                    style.map(|s| matches!(s, "i" | "bi"))
                },
                variant: property(p, "scr").map(str::to_owned),
                normal,
                fill: None,
            };
            if style == MathStyle::default() {
                body
            } else {
                M::Styled {
                    body: Box::new(body),
                    style,
                }
            }
        }
        "t" => M::Text(n.text().unwrap_or("").into()),
        "f" => M::Fraction {
            numerator: nested("num")?,
            denominator: nested("den")?,
            format: property(props("fPr"), "type").unwrap_or("bar").into(),
        },
        "sSup" => M::Scripts {
            base: nested("e")?,
            sub: None,
            sup: optional("sup")?,
        },
        "sSub" => M::Scripts {
            base: nested("e")?,
            sub: optional("sub")?,
            sup: None,
        },
        "sSubSup" => M::Scripts {
            base: nested("e")?,
            sub: optional("sub")?,
            sup: optional("sup")?,
        },
        "sPre" => M::PreScripts {
            base: nested("e")?,
            sub: optional("sub")?,
            sup: optional("sup")?,
        },
        "rad" => M::Root {
            body: nested("e")?,
            index: if flag(props("radPr"), "degHide", false) {
                None
            } else {
                optional("deg")?
            },
        },
        "bar" => M::Bar {
            body: nested("e")?,
            top: property(props("barPr"), "pos") == Some("top"),
        },
        "acc" => M::Accent {
            body: nested("e")?,
            character: property(props("accPr"), "chr").unwrap_or("\u{302}").into(),
        },
        "groupChr" => M::Group {
            body: nested("e")?,
            character: property(props("groupChrPr"), "chr")
                .unwrap_or("\u{23df}")
                .into(),
            top: property(props("groupChrPr"), "pos") == Some("top"),
        },
        "d" => {
            let p = props("dPr");
            let open = property(p, "begChr").unwrap_or("(").into();
            let close = property(p, "endChr").unwrap_or(")").into();
            let arguments: Vec<_> = children(n, "e").collect();
            if property(p, "begChr") == Some("")
                && property(p, "endChr") == Some("")
                && property(p, "sepChr").unwrap_or("|") == "|"
                && let Some(matrix) = augmented_matrix(reader, &arguments, depth + 1)?
            {
                return Ok(reader.wrap(n, matrix));
            }
            // Recover the dimensional constraint rather than importing the
            // invisible sizing glyphs as user-visible mathematical content.
            if arguments.len() == 1 {
                let nodes: Vec<_> = arguments[0]
                    .children()
                    .filter(|n| n.is_element() && !n.tag_name().name().ends_with("Pr"))
                    .collect();
                let size = child(p, "ctrlPr").and_then(fence_font_size);
                if nodes.len() >= 3
                    && let (Some(ascent), Some(descent), Some(size)) = (
                        fence_strut(nodes[nodes.len() - 3], true),
                        fence_strut(nodes[nodes.len() - 2], false),
                        size,
                    )
                    && fence_font_reset(*nodes.last().unwrap(), size)
                {
                    return Ok(reader.wrap(
                        n,
                        M::Delimiter {
                            open,
                            close,
                            body: Box::new(sequence(reader, &nodes[..nodes.len() - 3], depth)?),
                            min_size: Some(crate::ir::MathSize {
                                ascent: ascent / size,
                                descent: descent / size,
                            }),
                        },
                    ));
                }
            }
            let parts = arguments
                .into_iter()
                .map(|n| expression(reader, n, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            if parts.len() == 1 {
                M::Delimiter {
                    open,
                    close,
                    body: Box::new(parts.into_iter().next().unwrap()),
                    min_size: None,
                }
            } else {
                M::DelimitedParts {
                    open,
                    close,
                    separator: property(p, "sepChr").unwrap_or("|").into(),
                    parts,
                }
            }
        }
        "m" => {
            let rows = children(n, "mr")
                .map(|r| {
                    children(r, "e")
                        .map(|e| expression(reader, e, depth + 1))
                        .collect::<Result<Vec<_>>>()
                })
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                !rows.is_empty() && rows.iter().all(|r| !r.is_empty()),
                "Office Math matrix has an empty row"
            );
            let alignment = matrix_alignment(n);
            M::Matrix {
                rows,
                alignment,
                separators: Vec::new(),
            }
        }
        "eqArr" => M::Rows(
            children(n, "e")
                .map(|n| expression(reader, n, depth + 1))
                .collect::<Result<_>>()?,
        ),
        "limLow" | "limUpp" => {
            let lim = optional("lim")?;
            M::Limits {
                base: nested("e")?,
                sub: if n.tag_name().name() == "limLow" {
                    lim.clone()
                } else {
                    None
                },
                sup: if n.tag_name().name() == "limUpp" {
                    lim
                } else {
                    None
                },
            }
        }
        "nary" => {
            let p = props("naryPr");
            let op = M::Operator {
                character: property(p, "chr").unwrap_or("∫").into(),
                sub: if flag(p, "subHide", false) {
                    None
                } else {
                    optional("sub")?
                },
                sup: if flag(p, "supHide", false) {
                    None
                } else {
                    optional("sup")?
                },
                limits: nary_limits(n, p),
            };
            if let Some(e) = child(n, "e") {
                M::Sequence(vec![op, expression(reader, e, depth + 1)?])
            } else {
                op
            }
        }
        "func" => M::Sequence(vec![
            M::Styled {
                body: nested("fName")?,
                style: MathStyle {
                    normal: true,
                    ..Default::default()
                },
            },
            *nested("e")?,
        ]),
        "box" => *nested("e")?,
        "borderBox" => {
            let p = props("borderBoxPr");
            ensure!(
                ["hideTop", "hideBot", "hideLeft", "hideRight"]
                    .iter()
                    .all(|s| flag(p, s, false)),
                "Office Math border boxes with visible borders are unsupported"
            );
            M::Cancel {
                body: nested("e")?,
                rising: flag(p, "strikeBLTR", false),
                falling: flag(p, "strikeTLBR", false),
                horizontal: flag(p, "strikeH", false),
                vertical: flag(p, "strikeV", false),
            }
        }
        "phant" => {
            let p = props("phantPr");
            ensure!(
                !flag(p, "zeroWid", false)
                    && !flag(p, "zeroAsc", false)
                    && !flag(p, "zeroDesc", false),
                "zero-size Office Math phantoms are unsupported"
            );
            if flag(p, "show", true) {
                *nested("e")?
            } else {
                M::Phantom { body: nested("e")? }
            }
        }
        _ => bail!("unsupported Office Math element: {}", n.tag_name().name()),
    };
    manual_break(n, reader.wrap(n, value))
}

fn nary_limits(nary: Node<'_, '_>, properties: Node<'_, '_>) -> bool {
    if let Some(location) = child(properties, "limLoc") {
        return attr(location, "val").unwrap_or("undOvr") == "undOvr";
    }
    let integral = matches!(
        property(properties, "chr").unwrap_or("∫"),
        "∫" | "∬" | "∭" | "∮" | "∯" | "∰"
    );
    let display = nary
        .ancestors()
        .any(|node| node.tag_name().name() == "oMathPara");
    display && !integral
}

fn manual_break(n: Node<'_, '_>, value: M) -> Result<M> {
    use crate::ir::MathBreakTarget;
    let mut target = MathBreakTarget::Run;
    let brk = match n.tag_name().name() {
        "r" => math_run_properties(n).and_then(|p| child(p, "brk")),
        "box" => child(n, "boxPr").and_then(|p| {
            target = MathBreakTarget::Box {
                operator_emulator: flag(p, "opEmu", false),
            };
            child(p, "brk")
        }),
        _ => None,
    };
    if let Some(brk) = brk {
        let align_at = attr(brk, "alnAt")
            .map(|v| {
                v.trim()
                    .parse::<std::num::NonZeroU8>()
                    .context("invalid math break alignment")
            })
            .transpose()?;
        Ok(M::Break {
            body: Box::new(value),
            align_at,
            target,
        })
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn augmented_matrix_helpers_must_agree_across_segments() {
        let copy = "<phant><phantPr><show val=\"0\"/><zeroWid/></phantPr><e><r><t>a</t></r><r><t>b</t></r></e></phant>";
        let xml = format!(
            "<d><dPr><begChr val=\"\"/><endChr val=\"\"/><sepChr val=\"|\"/></dPr><e><m><mr><e><r><t>a</t></r>{copy}</e></mr></m></e><e><m><mr><e><r><t>b</t></r>{copy}</e></mr></m></e></d>"
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        assert!(
            matches!(read(doc.root_element()).unwrap(), M::Matrix { rows, separators, .. }
            if rows == vec![vec![M::Text("a".into()), M::Text("b".into())]] && separators == vec![1])
        );
        for altered in [
            xml.replacen(copy, &copy.replace("<t>b</t>", "<t>x</t>"), 1),
            xml.replacen(copy, "", 1),
            xml.replace("<show val=\"0\"/>", "<show val=\"1\"/>"),
            xml.replace("<zeroWid/>", "<zeroWid/><zeroAsc/>"),
        ] {
            let doc = roxmltree::Document::parse(&altered).unwrap();
            assert!(
                read(doc.root_element()).is_err(),
                "unrecognized row phantom was discarded"
            );
        }
    }

    #[test]
    fn saved_fence_constraints_require_the_complete_font_reset() {
        // PowerPoint normalizes booleans to on/off and val-less properties
        // when saving. Its extra run attributes must not break recognition.
        let xml = r#"<m:d xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
          <m:dPr><m:ctrlPr><a:rPr sz="2400" i="1"><a:latin typeface="Cambria Math"/></a:rPr></m:ctrlPr></m:dPr>
          <m:e><m:r><m:t>x</m:t></m:r>
            <m:phant><m:phantPr><m:show m:val="off"/><m:zeroWid m:val="on"/><m:zeroDesc m:val="on"/></m:phantPr>
              <m:e><m:r><m:rPr><m:lit/><m:nor/></m:rPr><a:rPr sz="4919" i="0"><a:latin typeface="Cambria Math"/></a:rPr><m:t>(</m:t></m:r></m:e>
            </m:phant>
            <m:phant><m:phantPr><m:show m:val="off"/><m:zeroWid m:val="on"/><m:zeroAsc m:val="on"/></m:phantPr>
              <m:e><m:r><m:rPr><m:lit/><m:nor/></m:rPr><a:rPr sz="10288" i="0"><a:latin typeface="Cambria Math"/></a:rPr><m:t>(</m:t></m:r></m:e>
            </m:phant>
            <m:r><m:rPr><m:nor/></m:rPr><a:rPr sz="2400" i="0"><a:latin typeface="Cambria Math"/></a:rPr><m:t>&#x200b;</m:t></m:r>
          </m:e>
        </m:d>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let M::Delimiter { body, min_size, .. } = read(doc.root_element()).unwrap() else {
            panic!("saved delimiter was lost");
        };
        assert_eq!(*body, M::Text("x".into()));
        let size = min_size.unwrap();
        assert!((size.ascent + size.descent - 2.392).abs() < 0.001);
        for altered in [
            xml.replace("&#x200b;", "y"),
            xml.replace(
                "<m:nor/></m:rPr><a:rPr sz=\"2400\"",
                "</m:rPr><a:rPr sz=\"2400\"",
            ),
            xml.replace("sz=\"2400\" i=\"0\"", "sz=\"2500\" i=\"0\""),
            xml.replace("<m:t>(</m:t>", "<m:t>(</m:t><m:t>y</m:t>"),
        ] {
            let doc = roxmltree::Document::parse(&altered).unwrap();
            assert!(
                read(doc.root_element()).is_err(),
                "unrecognized phantom was silently discarded"
            );
        }
    }

    #[test]
    fn phantoms_are_visible_unless_explicitly_hidden() {
        for (show, hidden) in [("", false), ("<show/>", false), ("<show val=\"0\"/>", true)] {
            let xml = format!("<phant><phantPr>{show}</phantPr><e><r><t>x</t></r></e></phant>");
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let m = read(doc.root_element()).unwrap();
            if hidden {
                assert!(matches!(m, M::Phantom { body } if *body == M::Text("x".into())));
            } else {
                assert_eq!(m, M::Text("x".into()));
            }
        }
    }
}
