use super::package::{child, children};
use anyhow::{Result, ensure};
use roxmltree::Node;

pub(super) fn placeholder<'a>(shape: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    shape
        .children()
        .find(|n| n.is_element() && n.tag_name().name().starts_with("nv"))
        .and_then(|n| child(n, "nvPr"))
        .and_then(|n| child(n, "ph"))
}

pub(super) fn layers<'a>(shape: Node<'a, 'a>, ancestors: &[Node<'a, 'a>]) -> Vec<Node<'a, 'a>> {
    let mut layers = vec![shape];
    if let Some(mut ph) = placeholder(shape) {
        // A slide matches its layout by idx (default 0). The layout then
        // matches its master by type, whose idx belongs to a different scope.
        for ancestor in ancestors.iter().rev() {
            let master = ancestor.document().root_element().tag_name().name() == "sldMaster";
            let kind = ph.attribute("type").unwrap_or("obj");
            let master_kind = match kind {
                "ctrTitle" => "title",
                "obj" | "subTitle" | "chart" | "tbl" | "clipArt" | "dgm" | "media" | "pic" => {
                    "body"
                }
                other => other,
            };
            let candidate = children(*ancestor, "sp").find(|n| {
                placeholder(*n).is_some_and(|other| {
                    if master {
                        other.attribute("type").unwrap_or("obj") == master_kind
                    } else {
                        other.attribute("idx").unwrap_or("0") == ph.attribute("idx").unwrap_or("0")
                    }
                })
            });
            if let Some(candidate) = candidate {
                ph = placeholder(candidate).unwrap();
                layers.push(candidate);
            }
        }
    }
    layers.reverse();
    layers
}

pub(super) fn fill<'a>(properties: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
    properties.children().find(|n| {
        n.is_element()
            && matches!(
                n.tag_name().name(),
                "solidFill" | "gradFill" | "noFill" | "blipFill" | "pattFill" | "grpFill"
            )
    })
}

pub(super) fn group_fill<'a>(mut node: Node<'a, 'a>) -> Result<Option<Node<'a, 'a>>> {
    while node.tag_name().name() == "grpFill" {
        let owner = node.parent().and_then(|n| n.parent());
        let parent = owner.and_then(|n| {
            n.ancestors()
                .skip(1)
                .find(|n| matches!(n.tag_name().name(), "grpSp" | "spTree"))
        });
        let Some(inherited) = parent.and_then(|n| child(n, "grpSpPr")).and_then(fill) else {
            return Ok(None);
        };
        node = inherited;
    }
    // A group gradient/picture needs the group's coordinate space, not a
    // separate copy stretched to every child shape's bounds.
    ensure!(
        matches!(node.tag_name().name(), "solidFill" | "noFill"),
        "non-solid group fills are unsupported"
    );
    Ok(Some(node))
}
