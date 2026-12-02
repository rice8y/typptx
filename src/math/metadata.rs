//! Office layout properties carried beside editable Typst math content.
use crate::ir::{MathBreakTarget, MathJustification, MathSettings};
use anyhow::{Context, Result, ensure};
use std::num::NonZeroU8;
use typst::foundations::{Content, Dict, NativeElement, SequenceElem, StyledElem, Value};
use typst::introspection::{Introspector, MetadataElem};
use typst::math::EquationElem;
use typst_layout::PagedDocument;

#[derive(Clone, Copy)]
pub(super) enum Marker {
    Break(Option<NonZeroU8>, MathBreakTarget),
    EndBreak,
    Equations,
    Justification(MathJustification),
    Settings(MathSettings),
}

impl Marker {
    pub(super) fn read(content: &Content) -> Result<Option<Self>> {
        let Some(metadata) = content.to_packed::<MetadataElem>() else {
            return Ok(None);
        };
        let Value::Dict(value) = &metadata.value else {
            return Ok(None);
        };
        let Ok(Value::Str(tag)) = value.get("typptx") else {
            return Ok(None);
        };
        let marker = match tag.as_str() {
            "math-break" => Self::Break(
                match value.get("align-at") {
                    Ok(Value::None) => None,
                    Ok(Value::Int(n)) => Some(
                        u8::try_from(*n)
                            .ok()
                            .and_then(NonZeroU8::new)
                            .context("math-break align-at must be between 1 and 255")?,
                    ),
                    _ => anyhow::bail!("math-break metadata needs align-at"),
                },
                match value.get("box-operator") {
                    Ok(Value::Bool(operator_emulator)) => MathBreakTarget::Box {
                        operator_emulator: *operator_emulator,
                    },
                    Ok(Value::None) | Err(_) => MathBreakTarget::Run,
                    _ => anyhow::bail!("math-break box-operator must be a boolean or none"),
                },
            ),
            "math-break-end" => Self::EndBreak,
            "math-equations" => Self::Equations,
            "math-justification" => Self::Justification(string(value, "value")?.parse()?),
            "math-settings" => Self::Settings(MathSettings {
                break_binary: string(value, "break-binary")?.parse()?,
                break_subtraction: string(value, "break-subtraction")?.parse()?,
            }),
            _ => return Ok(None),
        };
        Ok(Some(marker))
    }
}

fn string<'a>(value: &'a Dict, key: &str) -> Result<&'a str> {
    match value.get(key) {
        Ok(Value::Str(text)) => Ok(text.as_str()),
        _ => anyhow::bail!("math metadata needs a string in {key}"),
    }
}

pub(crate) fn justification(content: &Content) -> Result<Option<MathJustification>> {
    if let Some(styled) = content.to_packed::<StyledElem>() {
        return justification(&styled.child);
    }
    if let Some(equation) = content.to_packed::<EquationElem>() {
        return justification(&equation.body);
    }
    if let Some(sequence) = content.to_packed::<SequenceElem>() {
        for child in &sequence.children {
            if let Some(value) = justification(child)? {
                return Ok(Some(value));
            }
        }
    }
    Ok(match Marker::read(content)? {
        Some(Marker::Justification(value)) => Some(value),
        _ => None,
    })
}

pub(crate) fn settings(document: &PagedDocument) -> Result<Option<MathSettings>> {
    let mut settings = None;
    for content in document.introspector().query(&MetadataElem::ELEM.select()) {
        if let Some(Marker::Settings(current)) = Marker::read(&content)? {
            ensure!(
                settings.is_none_or(|previous| previous == current),
                "conflicting document math settings"
            );
            settings = Some(current);
        }
    }
    Ok(settings)
}
