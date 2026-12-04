//! Plain-text projection and structural queries for math IR.
use super::M;

pub(crate) fn uniform_matrix_cell(m: &M) -> bool {
    match m {
        M::Text(_) => true,
        M::Sequence(seq) => seq.iter().all(uniform_matrix_cell),
        M::Styled { body, .. } => uniform_matrix_cell(body),
        _ => false,
    }
}
pub fn empty(m: &M) -> bool {
    match m {
        M::AlignPoint => true,
        M::Text(t) => t.trim().is_empty(),
        M::Sequence(s) | M::Rows(s) | M::Equations(s) => s.iter().all(empty),
        M::Styled { body, .. } => empty(body),
        _ => false,
    }
}
pub fn plain(m: &M) -> String {
    match m {
        M::AlignPoint | M::Phantom { .. } => String::new(),
        M::Text(t) => t.clone(),
        M::Sequence(s) => s.iter().map(plain).collect(),
        M::Rows(s) | M::Equations(s) => s.iter().map(plain).collect::<Vec<_>>().join("\n"),
        M::Break { body, target, .. } => match target {
            crate::ir::MathBreakTarget::Run => format!("\n{}", plain(body)),
            crate::ir::MathBreakTarget::Box { .. } => plain(body),
        },
        M::Fraction {
            numerator,
            denominator,
            format,
        } => {
            if format == "noBar" {
                format!("binom({},{})", plain(numerator), plain(denominator))
            } else {
                format!("({})/({})", plain(numerator), plain(denominator))
            }
        }
        M::Scripts { base, sub, sup } | M::Limits { base, sub, sup } => {
            format!("{}{}", plain(base), plain_scripts(sub, sup))
        }
        M::PreScripts { base, sub, sup } => format!("{}{}", plain_scripts(sub, sup), plain(base)),
        M::Operator {
            character,
            sub,
            sup,
            ..
        } => format!("{character}{}", plain_scripts(sub, sup)),
        M::Root { body, .. } => format!("√({})", plain(body)),
        M::Delimiter {
            open, close, body, ..
        } => format!("{open}{}{close}", plain(body)),
        M::DelimitedParts {
            open,
            close,
            separator,
            parts,
        } => {
            format!(
                "{open}{}{close}",
                parts.iter().map(plain).collect::<Vec<_>>().join(separator)
            )
        }
        M::Matrix { rows, .. } => rows
            .iter()
            .map(|r| r.iter().map(plain).collect::<Vec<_>>().join(","))
            .collect::<Vec<_>>()
            .join(";"),
        M::Sized { body, .. }
        | M::Cancel { body, .. }
        | M::Accent { body, .. }
        | M::Styled { body, .. }
        | M::Bar { body, .. }
        | M::Group { body, .. } => plain(body),
    }
}
fn plain_scripts(sub: &Option<Box<M>>, sup: &Option<Box<M>>) -> String {
    format!(
        "{}{}",
        sub.as_ref()
            .map(|s| format!("_{{{}}}", plain(s)))
            .unwrap_or_default(),
        sup.as_ref()
            .map(|s| format!("^{{{}}}", plain(s)))
            .unwrap_or_default()
    )
}
