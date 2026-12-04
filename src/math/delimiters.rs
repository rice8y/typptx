//! Delimiter pairing and middle separators.
use super::{
    Content, DelimiterPair, M, Result, SequenceElem, StyleChain, StyledElem, anyhow, convert_inner,
    ensure, field, layout, required,
};

pub(super) fn left_right(
    layout: &layout::Layout,
    c: &Content,
    styles: StyleChain,
    block: bool,
) -> Result<M> {
    fn has_middle(c: &Content) -> bool {
        if let Some(styled) = c.to_packed::<StyledElem>() {
            has_middle(&styled.child)
        } else if let Some(sequence) = c.to_packed::<SequenceElem>() {
            sequence.children.iter().any(has_middle)
        } else {
            c.elem().name() == "mid"
        }
    }
    let body = field(c, "body").ok_or_else(|| anyhow!("missing math field body"))?;
    if !has_middle(&body) {
        let mut body = convert_inner(layout, &body, styles, block)?;
        if let M::Sequence(ref mut sequence) = body
            && sequence.len() >= 2
        {
            let open = single_delimiter(&sequence[0]);
            let close = single_delimiter(sequence.last().unwrap());
            if open.is_some() || close.is_some() {
                if close.is_some() {
                    sequence.pop();
                }
                if open.is_some() {
                    sequence.remove(0);
                }
                return Ok(M::Delimiter {
                    min_size: None,
                    open: open.unwrap_or_default(),
                    close: close.unwrap_or_default(),
                    body: Box::new(body),
                });
            }
        }
        return Ok(body);
    }
    enum Part {
        Body(M),
        Separator(String),
    }
    fn collect(
        layout: &layout::Layout,
        c: &Content,
        styles: StyleChain,
        block: bool,
        out: &mut Vec<Part>,
    ) -> Result<()> {
        if let Some(styled) = c.to_packed::<StyledElem>() {
            return collect(
                layout,
                &styled.child,
                styles.chain(&styled.styles),
                block,
                out,
            );
        }
        if let Some(sequence) = c.to_packed::<SequenceElem>() {
            for child in &sequence.children {
                collect(layout, child, styles, block, out)?;
            }
        } else if c.elem().name() == "mid" {
            let body = required(layout, c, "body", styles, block)?;
            let separator = single_text(&body)
                .filter(|s| s.chars().count() == 1)
                .ok_or_else(|| anyhow!("a native middle delimiter requires one character"))?;
            out.push(Part::Separator(separator.into()));
        } else {
            ensure!(
                c.elem().name() != "linebreak",
                "multiline middle delimiters require --math-format svg"
            );
            // Nested lr() groups own their middle delimiters.
            out.push(Part::Body(convert_inner(layout, c, styles, block)?));
        }
        Ok(())
    }
    let mut items = Vec::new();
    collect(layout, &body, styles, block, &mut items)?;
    let edge = |part: &Part| match part {
        Part::Body(m) => single_delimiter(m),
        _ => None,
    };
    let open = items.first().and_then(edge);
    let close = items.last().and_then(edge);
    if close.is_some() {
        items.pop();
    }
    if open.is_some() {
        items.remove(0);
    }
    let (open, close) = (open.unwrap_or_default(), close.unwrap_or_default());
    let mut separator = None;
    let mut parts = vec![Vec::new()];
    for item in items {
        match item {
            Part::Body(body) => parts.last_mut().unwrap().push(body),
            Part::Separator(value) => {
                ensure!(
                    separator.as_ref().is_none_or(|s| s == &value),
                    "different middle delimiters in one group require --math-format svg"
                );
                separator = Some(value);
                parts.push(Vec::new());
            }
        }
    }
    if let Some(separator) = separator {
        Ok(M::DelimitedParts {
            open,
            close,
            separator,
            parts: parts.into_iter().map(M::Sequence).collect(),
        })
    } else {
        let body = M::Sequence(parts.pop().unwrap());
        Ok(if open.is_empty() && close.is_empty() {
            body
        } else {
            M::Delimiter {
                min_size: None,
                open,
                close,
                body: Box::new(body),
            }
        })
    }
}

pub(super) fn delimited(delim: DelimiterPair, body: M) -> M {
    M::Delimiter {
        min_size: None,
        open: delim.open().map(String::from).unwrap_or_default(),
        close: delim.close().map(String::from).unwrap_or_default(),
        body: Box::new(body),
    }
}
pub(super) fn single_text(m: &M) -> Option<&str> {
    match m {
        M::Text(t) => Some(t),
        M::Styled { body, .. } => single_text(body),
        _ => None,
    }
}
pub(super) fn single_delimiter(m: &M) -> Option<String> {
    single_text(m)
        .filter(|s| {
            s.chars().count() == 1
                && typst::math::Delimiter::char(s.chars().next().unwrap()).is_ok()
        })
        .map(str::to_owned)
}
