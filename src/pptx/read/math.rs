use super::package::{child, children};
use crate::ir::{MathExpr as M, MathStyle};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;

pub(super) fn read(node: Node<'_, '_>) -> Result<M> {
    expression(node, 0)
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
fn expression(n: Node<'_, '_>, depth: usize) -> Result<M> {
    ensure!(depth < 128, "Office Math nesting exceeds 128 levels");
    let nested = |name: &str| -> Result<Box<M>> {
        Ok(Box::new(expression(
            child(n, name)
                .with_context(|| format!("Office Math {} lacks {name}", n.tag_name().name()))?,
            depth + 1,
        )?))
    };
    let optional = |name: &str| -> Result<Option<Box<M>>> {
        child(n, name)
            .map(|n| expression(n, depth + 1).map(Box::new))
            .transpose()
    };
    let props = |name: &str| child(n, name).unwrap_or(n);
    Ok(match n.tag_name().name() {
        "oMath" | "oMathPara" | "e" | "num" | "den" | "deg" | "sub" | "sup" | "lim" | "fName" => {
            let nodes = n
                .children()
                .filter(|n| n.is_element() && !n.tag_name().name().ends_with("Pr"));
            let seq = nodes
                .map(|n| expression(n, depth + 1))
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
            let literal = child(n, "rPr").is_some_and(|p| flag(p, "lit", false));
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
            let Some(p) = child(n, "rPr") else {
                return Ok(body);
            };
            let style = property(p, "sty");
            let style = MathStyle {
                bold: matches!(style, Some("b" | "bi")),
                italic: style.map(|s| matches!(s, "i" | "bi")),
                variant: property(p, "scr").map(str::to_owned),
                normal: flag(p, "nor", false),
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
            top: property(props("barPr"), "pos") != Some("bot"),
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
            let parts = children(n, "e")
                .map(|n| expression(n, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            if parts.len() == 1 {
                M::Delimiter {
                    open,
                    close,
                    body: Box::new(parts.into_iter().next().unwrap()),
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
                        .map(|e| expression(e, depth + 1))
                        .collect::<Result<Vec<_>>>()
                })
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                !rows.is_empty() && rows.iter().all(|r| !r.is_empty()),
                "Office Math matrix has an empty row"
            );
            let alignment = child(n, "mPr")
                .and_then(|p| {
                    p.descendants()
                        .find(|n| n.is_element() && n.tag_name().name() == "mcJc")
                })
                .and_then(|n| attr(n, "val"))
                .unwrap_or("center")
                .into();
            M::Matrix {
                rows,
                alignment,
                separators: Vec::new(),
            }
        }
        "eqArr" => M::Rows(
            children(n, "e")
                .map(|n| expression(n, depth + 1))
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
                limits: property(p, "limLoc") == Some("undOvr"),
            };
            if let Some(e) = child(n, "e") {
                M::Sequence(vec![op, expression(e, depth + 1)?])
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
