//! Keep the allocated table region even when Typst flattens its soft frame.
use super::BASE;
use std::sync::LazyLock;
use typst::diag::SourceResult;
use typst::engine::Engine;
use typst::foundations::{
    Content, Dict, IntoValue, NativeElement, NativeRuleMap, Packed, StyleChain, Target,
};
use typst::introspection::{Locator, MetadataElem, Tag, TagFlags};
use typst::layout::{BlockBody, BlockElem, Fragment, FrameItem, Point, Regions};
use typst::model::TableElem;

static RULES: LazyLock<NativeRuleMap> = LazyLock::new(|| (BASE.routines.rules)());

pub(super) fn rules() -> NativeRuleMap {
    let mut rules = RULES.clone();
    rules.replace(Target::Paged, show);
    rules
}

fn show(elem: &Packed<TableElem>, _: &mut Engine, _: StyleChain) -> SourceResult<Content> {
    Ok(BlockElem::multi_layouter(elem.clone(), layout).pack())
}

fn layout(
    elem: &Packed<TableElem>,
    engine: &mut Engine,
    locator: Locator,
    styles: StyleChain,
    regions: Regions,
) -> SourceResult<Fragment> {
    // Delegate to the original callback with identical inputs. Only the
    // non-rendering region markers below differ from Typst's table frames.
    let body = RULES.get(Target::Paged, elem.pack_ref()).unwrap().apply(
        elem.pack_ref(),
        engine,
        styles,
    )?;
    let block = body.to_packed::<BlockElem>().unwrap();
    let Some(BlockBody::MultiLayouter(callback)) = block.body.get_ref(styles) else {
        unreachable!("Typst's table rule must provide a multi-region layouter")
    };
    let mut fragment = callback.call(engine, locator, styles, regions)?;
    if let Some(source) = elem.location() {
        for (index, frame) in fragment.iter_mut().enumerate() {
            let value: Dict = [
                ("typptx-table-region".into(), source.into_value()),
                ("width".into(), frame.width().to_pt().into_value()),
                ("height".into(), frame.height().to_pt().into_value()),
            ]
            .into_iter()
            .collect();
            let mut marker = MetadataElem::new(value.into_value()).pack();
            let location = source.variant(0x54424C00000000 + index);
            marker.set_location(location);
            let flags = TagFlags {
                introspectable: false,
                tagged: false,
            };
            frame.push(Point::zero(), FrameItem::Tag(Tag::Start(marker, flags)));
            frame.push(Point::zero(), FrameItem::Tag(Tag::End(location, 0, flags)));
        }
    }
    Ok(fragment)
}
