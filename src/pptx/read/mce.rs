//! Resolve compatibility markup before any OOXML part reader sees it.
use super::package::parse;
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;
use std::collections::BTreeSet;

const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

pub(super) fn understood(namespace: &str) -> bool {
    matches!(
        namespace,
        "http://schemas.openxmlformats.org/presentationml/2006/main"
            | "http://schemas.openxmlformats.org/drawingml/2006/main"
            | "http://schemas.openxmlformats.org/drawingml/2006/chart"
            | "http://schemas.microsoft.com/office/drawing/2014/chartex"
            | "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing"
            | "http://schemas.openxmlformats.org/officeDocument/2006/math"
            | "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            | "http://purl.oclc.org/ooxml/presentationml/main"
            | "http://purl.oclc.org/ooxml/drawingml/main"
            | "http://purl.oclc.org/ooxml/drawingml/chart"
            | "http://purl.oclc.org/ooxml/drawingml/chartDrawing"
            | "http://purl.oclc.org/ooxml/officeDocument/math"
            | "http://purl.oclc.org/ooxml/officeDocument/relationships"
            | "http://schemas.openxmlformats.org/package/2006/relationships"
            | "http://schemas.openxmlformats.org/package/2006/content-types"
            | "http://schemas.microsoft.com/office/drawing/2010/main"
            | "http://schemas.microsoft.com/office/drawing/2016/SVG/main"
            | "http://www.w3.org/XML/1998/namespace"
    )
}

#[derive(Clone, Default)]
struct Scope<'a> {
    ignorable: BTreeSet<&'a str>,
    process: BTreeSet<(&'a str, &'a str)>,
}

impl<'a> Scope<'a> {
    fn extend(&self, node: Node<'a, '_>) -> Result<Self> {
        let mut scope = self.clone();
        if let Some(value) = node.attribute((MC, "Ignorable")) {
            for prefix in value.split_whitespace() {
                scope.ignorable.insert(namespace(node, prefix)?);
            }
        }
        if let Some(value) = node.attribute((MC, "ProcessContent")) {
            for name in value.split_whitespace() {
                let (prefix, local) = name
                    .split_once(':')
                    .context("invalid MCE ProcessContent name")?;
                let ns = namespace(node, prefix)?;
                ensure!(
                    scope.ignorable.contains(ns),
                    "MCE ProcessContent namespace is not ignorable"
                );
                scope.process.insert((ns, local));
            }
        }
        Ok(scope)
    }
}

fn namespace<'a>(node: Node<'a, '_>, prefix: &str) -> Result<&'a str> {
    node.lookup_namespace_uri(Some(prefix))
        .with_context(|| format!("undeclared MCE prefix: {prefix}"))
}

fn must_understand(node: Node<'_, '_>) -> Result<()> {
    if let Some(value) = node.attribute((MC, "MustUnderstand")) {
        for prefix in value.split_whitespace() {
            let ns = namespace(node, prefix)?;
            ensure!(
                understood(ns),
                "MCE MustUnderstand namespace is unsupported: {ns}"
            );
        }
    }
    Ok(())
}

pub(super) fn preprocess(xml: String) -> Result<String> {
    let doc = parse(&xml)?;
    if !doc.descendants().any(|n| {
        n.is_element()
            && (n.tag_name().namespace() == Some(MC)
                || n.attributes().any(|a| a.namespace() == Some(MC)))
    }) {
        return Ok(xml);
    }
    let mut output = String::with_capacity(xml.len());
    emit(
        doc.root_element(),
        &Scope::default(),
        None,
        false,
        0,
        &mut output,
    )?;
    // In particular, a root AlternateContent must leave exactly one root.
    parse(&output).context("MCE processing did not produce a valid XML document")?;
    Ok(output)
}

fn emit<'a>(
    node: Node<'a, 'a>,
    inherited: &Scope<'a>,
    parent: Option<Node<'a, 'a>>,
    opaque: bool,
    depth: usize,
    out: &mut String,
) -> Result<()> {
    ensure!(depth < 256, "MCE nesting exceeds 256 levels");
    if node.is_text() {
        escape(node.text().unwrap_or(""), false, out);
        return Ok(());
    }
    if !node.is_element() {
        return Ok(());
    }
    let name = node.tag_name();
    // The ext element's payload is application-defined, including any MCE.
    let opaque = opaque
        || (name.name() == "ext"
            && name.namespace().is_some_and(understood)
            && node.attribute("uri").is_some());
    let scope = if opaque {
        inherited.clone()
    } else {
        inherited.extend(node)?
    };
    if !opaque {
        if let Some(ns) = name.namespace()
            && !understood(ns)
            && scope.ignorable.contains(ns)
        {
            if !scope.process.contains(&(ns, name.name())) && !scope.process.contains(&(ns, "*")) {
                return Ok(());
            }
            must_understand(node)?;
            for n in node.children() {
                emit(n, &scope, parent, false, depth + 1, out)?;
            }
            return Ok(());
        }
        must_understand(node)?;
        if name.namespace() == Some(MC) {
            ensure!(
                name.name() == "AlternateContent",
                "unexpected MCE element: {}",
                name.name()
            );
            let mut selected = None;
            let mut fallback = None;
            let mut choices = 0;
            for branch in node.children().filter(|n| n.is_element()) {
                let ns = branch.tag_name().namespace().unwrap_or("");
                let branch_scope = scope.extend(branch)?;
                if ns != MC && !understood(ns) && branch_scope.ignorable.contains(ns) {
                    continue;
                }
                ensure!(ns == MC, "unexpected child of MCE AlternateContent");
                match branch.tag_name().name() {
                    "Choice" => {
                        ensure!(fallback.is_none(), "MCE Choice follows Fallback");
                        choices += 1;
                        let required = branch
                            .attribute("Requires")
                            .context("MCE Choice has no Requires")?;
                        ensure!(!required.trim().is_empty(), "MCE Choice has empty Requires");
                        let mut usable = true;
                        for prefix in required.split_whitespace() {
                            usable &= understood(namespace(branch, prefix)?);
                        }
                        if usable && selected.is_none() {
                            selected = Some(branch);
                        }
                    }
                    "Fallback" => {
                        ensure!(fallback.is_none(), "duplicate MCE Fallback");
                        fallback = Some(branch);
                    }
                    other => bail!("unexpected MCE branch: {other}"),
                }
            }
            ensure!(choices > 0, "MCE AlternateContent has no Choice");
            if let Some(branch) = selected.or(fallback) {
                must_understand(branch)?;
                let scope = scope.extend(branch)?;
                for n in branch.children() {
                    emit(n, &scope, parent, false, depth + 1, out)?;
                }
            }
            return Ok(());
        }
    }
    let qualified = qualified(node, name.namespace(), name.name());
    out.push('<');
    out.push_str(&qualified);
    // Unwrapped nodes may have declared prefixes used by their descendants.
    // Compare with the retained parent, not the original XML parent.
    for ns in node.namespaces() {
        if parent.and_then(|p| p.lookup_namespace_uri(ns.name())) == Some(ns.uri()) {
            continue;
        }
        out.push_str(" xmlns");
        if let Some(prefix) = ns.name() {
            out.push(':');
            out.push_str(prefix);
        }
        out.push_str("=\"");
        escape(ns.uri(), true, out);
        out.push('"');
    }
    if node.lookup_namespace_uri(None).is_none()
        && parent.and_then(|p| p.lookup_namespace_uri(None)).is_some()
    {
        out.push_str(" xmlns=\"\"");
    }
    for attr in node.attributes() {
        if !opaque
            && attr
                .namespace()
                .is_some_and(|ns| ns == MC || (!understood(ns) && scope.ignorable.contains(ns)))
        {
            continue;
        }
        out.push(' ');
        out.push_str(&qualified_attr(node, attr.namespace(), attr.name()));
        out.push_str("=\"");
        escape(attr.value(), true, out);
        out.push('"');
    }
    out.push('>');
    for n in node.children() {
        emit(n, &scope, Some(node), opaque, depth + 1, out)?;
    }
    out.push_str("</");
    out.push_str(&qualified);
    out.push('>');
    Ok(())
}

fn qualified(node: Node<'_, '_>, namespace: Option<&str>, local: &str) -> String {
    namespace
        .and_then(|ns| node.lookup_prefix(ns))
        .map_or_else(|| local.to_owned(), |prefix| format!("{prefix}:{local}"))
}

fn qualified_attr(node: Node<'_, '_>, namespace: Option<&str>, local: &str) -> String {
    if namespace == Some("http://www.w3.org/XML/1998/namespace") {
        return format!("xml:{local}");
    }
    namespace
        .and_then(|uri| {
            node.namespaces()
                .find(|ns| ns.uri() == uri && ns.name().is_some())
        })
        .and_then(|ns| ns.name())
        .map_or_else(|| local.to_owned(), |prefix| format!("{prefix}:{local}"))
}

fn escape(value: &str, attribute: bool, out: &mut String) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}
