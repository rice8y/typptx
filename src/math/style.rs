//! Native math alphabet and run styling.
use super::{EquationElem, M, MathStyle, MathVariant, Result, StyleChain, bail};

pub(super) fn styled_text(text: String, styles: StyleChain, normal: bool) -> Result<M> {
    let variant = styles
        .get(EquationElem::variant)
        .map(|variant| {
            Ok(match variant {
                MathVariant::Plain => "roman",
                MathVariant::Fraktur => "fraktur",
                MathVariant::SansSerif => "sans-serif",
                MathVariant::Monospace => "monospace",
                MathVariant::DoubleStruck => "double-struck",
                MathVariant::Chancery | MathVariant::Roundhand => "script",
                _ => bail!("unsupported mathematical alphabet"),
            }
            .to_owned())
        })
        .transpose()?;
    let style = MathStyle {
        bold: styles.get(EquationElem::bold),
        italic: if normal {
            Some(false)
        } else {
            styles.get(EquationElem::italic)
        },
        variant,
        normal,
        fill: None,
    };
    let body = M::Text(text);
    Ok(if style == MathStyle::default() {
        body
    } else {
        M::Styled {
            body: Box::new(body),
            style,
        }
    })
}
