use super::{Context, package::*};
use crate::ir::{Animation, AnimationStep};
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;
use std::collections::BTreeSet;

pub(super) fn read(ctx: &Context<'_>, timing: Node<'_, '_>, count: usize) -> Result<Animation> {
    ensure!(
        !timing.descendants().any(|n| n.is_element()
            && matches!(
                n.tag_name().name(),
                "anim"
                    | "animClr"
                    | "animEffect"
                    | "animMotion"
                    | "animRot"
                    | "animScale"
                    | "audio"
                    | "video"
                    | "cmd"
            )),
        "non-visibility animation effects are unsupported"
    );
    let sequence = timing
        .descendants()
        .find(|n| {
            n.is_element()
                && n.tag_name().name() == "cTn"
                && n.attribute("nodeType") == Some("mainSeq")
        })
        .context("animation has no main click sequence")?;
    let groups = child(sequence, "childTnLst").context("animation sequence has no steps")?;
    let mut changes = Vec::new();
    for group in groups.children().filter(|n| n.is_element()) {
        let mut step = Vec::new();
        for effect in group.descendants().filter(|n| {
            n.is_element() && n.tag_name().name() == "cTn" && n.attribute("presetClass").is_some()
        }) {
            ensure!(
                effect.attribute("presetID") == Some("1")
                    && matches!(effect.attribute("presetClass"), Some("entr" | "exit")),
                "only Appear/Disappear click animations are supported"
            );
            let set = descendant(effect, "set").context("animation is not a visibility change")?;
            let behavior = child(set, "cBhvr").context("animation has no behavior")?;
            ensure!(
                descendant(behavior, "attrName").and_then(|n| n.text()) == Some("style.visibility"),
                "animation changes a property other than visibility"
            );
            let target = descendant(behavior, "spTgt").context("animation has no shape target")?;
            ensure!(
                !target.children().any(|n| n.is_element()),
                "paragraph/subshape animation targets are unsupported"
            );
            let id = target
                .attribute("spid")
                .context("animation target has no shape ID")?;
            let targets = ctx
                .targets
                .get(id)
                .context("animation targets an unimported shape")?;
            let value = descendant(set, "strVal")
                .and_then(|n| n.attribute("val"))
                .context("visibility animation has no value")?;
            ensure!(
                matches!(value, "visible" | "hidden"),
                "invalid animation visibility value"
            );
            step.push((targets.clone(), value == "visible"));
        }
        ensure!(
            !step.is_empty(),
            "animation step contains no supported effect"
        );
        changes.push(step);
    }
    ensure!(
        !changes.is_empty() && changes.len() <= 10_000,
        "invalid animation step count"
    );
    let mut visible: BTreeSet<usize> = (0..count).collect();
    let mut seen = BTreeSet::new();
    for step in &changes {
        for (targets, show) in step {
            for &i in targets {
                if seen.insert(i) && *show {
                    visible.remove(&i);
                }
            }
        }
    }
    let mut steps = vec![AnimationStep {
        visible: visible.iter().copied().collect(),
    }];
    for step in changes {
        for (targets, show) in step {
            for i in targets {
                if show {
                    visible.insert(i);
                } else {
                    visible.remove(&i);
                }
            }
        }
        steps.push(AnimationStep {
            visible: visible.iter().copied().collect(),
        });
    }
    Ok(Animation {
        source_pages: (ctx.page..ctx.page + steps.len()).collect(),
        steps,
    })
}
