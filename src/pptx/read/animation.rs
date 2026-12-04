use super::{
    Context,
    package::{child, children, descendant, supported_element},
};
use crate::ir::{Animation, AnimationStep};
use anyhow::{Context as _, Result, ensure};
use roxmltree::Node;
use std::collections::{BTreeSet, HashSet};

type Changes = Vec<Vec<(Vec<usize>, bool)>>;

pub(super) fn read(
    ctx: &Context<'_>,
    timings: &[(Node<'_, '_>, &str)],
    count: usize,
) -> Result<Option<Animation>> {
    let mut timelines = Vec::new();
    for &(timing, part) in timings {
        let changes = changes(ctx, timing, part).with_context(|| format!("animation in {part}"))?;
        if !changes.is_empty() {
            timelines.push(changes);
        }
    }
    ensure!(
        timelines.len() <= 1,
        "simultaneous slide, layout, and master timelines are unsupported"
    );
    let Some(changes) = timelines.pop() else {
        return Ok(None);
    };
    ensure!(changes.len() <= 10_000, "invalid animation step count");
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
    Ok(Some(Animation {
        source_pages: (ctx.page..ctx.page + steps.len()).collect(),
        steps,
    }))
}

fn changes(ctx: &Context<'_>, timing: Node<'_, '_>, part: &str) -> Result<Changes> {
    let nodes: Vec<_> = timing
        .descendants()
        .filter(|n| n.is_element() && supported_element(*n))
        .collect();
    ensure!(
        !nodes.iter().any(|n| matches!(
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
    ensure!(
        !nodes
            .iter()
            .any(|n| n.attribute("nodeType") == Some("interactiveSeq")),
        "interactive animation sequences are unsupported; shape triggers cannot be represented as slide clicks"
    );
    ensure!(
        !nodes.iter().any(|n| n.tag_name().name() == "subTnLst"),
        "subordinate animation timelines are unsupported"
    );
    let sets: Vec<_> = nodes
        .iter()
        .copied()
        .filter(|n| n.tag_name().name() == "set")
        .collect();
    if sets.is_empty() {
        return Ok(Vec::new());
    }
    for condition in nodes.iter().filter(|n| n.tag_name().name() == "cond") {
        ensure!(
            condition
                .attribute("evt")
                .is_none_or(|event| matches!(event, "onNext" | "onPrev" | "onClick"))
                && descendant(*condition, "spTgt").is_none()
                && child(*condition, "tn").is_none()
                && child(*condition, "rtn").is_none(),
            "animation event conditions other than slide navigation are unsupported"
        );
        ensure!(
            condition
                .attribute("delay")
                .is_none_or(|delay| matches!(delay.trim(), "0" | "indefinite")),
            "delayed animation conditions are unsupported"
        );
    }
    let sequences: Vec<_> = nodes
        .iter()
        .copied()
        .filter(|n| n.tag_name().name() == "cTn" && n.attribute("nodeType") == Some("mainSeq"))
        .collect();
    ensure!(
        sequences.len() == 1,
        "animation must have one main click sequence"
    );
    let groups = child(sequences[0], "childTnLst").context("animation sequence has no steps")?;
    let mut consumed = HashSet::new();
    let mut changes = Vec::new();
    for group in groups.children().filter(|n| n.is_element()) {
        ensure!(
            !group
                .descendants()
                .any(|n| supported_element(n) && n.tag_name().name() == "seq"),
            "nested animation sequences are unsupported"
        );
        ensure!(
            group
                .descendants()
                .any(|n| n.attribute("delay") == Some("indefinite")
                    || n.attribute("nodeType") == Some("clickEffect")),
            "automatic animation steps are unsupported"
        );
        let mut step = Vec::new();
        for set in group
            .descendants()
            .filter(|n| n.is_element() && supported_element(*n) && n.tag_name().name() == "set")
        {
            consumed.insert(set.id());
            let behavior = child(set, "cBhvr").context("animation has no behavior")?;
            let names = child(behavior, "attrNameLst").context("animation has no property name")?;
            let names: Vec<_> = children(names, "attrName").collect();
            ensure!(
                !names.is_empty()
                    && names.iter().all(|n| n
                        .text()
                        .is_some_and(|name| name.trim().eq_ignore_ascii_case("style.visibility"))),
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
                .get(&format!("{part}#{id}"))
                .context("animation targets an unimported shape")?;
            let value = child(set, "to")
                .and_then(|n| child(n, "strVal"))
                .and_then(|n| n.attribute("val"))
                .context("visibility animation has no value")?;
            ensure!(
                matches!(value, "visible" | "hidden"),
                "invalid animation visibility value"
            );
            // Uninstantiated or disabled template placeholders have no targets.
            if !targets.is_empty() {
                step.push((targets.clone(), value == "visible"));
            }
        }
        if !step.is_empty() {
            changes.push(step);
        }
    }
    ensure!(
        sets.iter().all(|set| consumed.contains(&set.id())),
        "visibility behaviors outside the main click sequence are unsupported"
    );
    Ok(changes)
}
