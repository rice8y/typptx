use super::*;

fn owner(name: &str, shapes: &str, timing: &str, attributes: &str) -> String {
    format!(
        "<p:{name} xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\" {attributes}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld>{timing}</p:{name}>"
    )
}

struct Deck {
    slide: String,
    layout: String,
    master: String,
    show: Option<bool>,
}

impl Deck {
    fn new(shapes: &str, timing: &str) -> Self {
        Self {
            slide: owner("sld", shapes, timing, ""),
            layout: owner("sldLayout", "", "", ""),
            master: owner("sldMaster", "", "", ""),
            show: None,
        }
    }

    fn read(&self) -> Presentation {
        let parts = [
            (
                "_rels/.rels",
                rels(&[("document", "officeDocument", "ppt/presentation.xml")]),
            ),
            (
                "ppt/presentation.xml",
                format!(
                    "<p:presentation xmlns:p=\"{P}\" xmlns:r=\"{R}\"><p:sldIdLst><p:sldId id=\"256\" r:id=\"slide\"/></p:sldIdLst></p:presentation>"
                ),
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                rels(&[
                    ("slide", "slide", "slides/slide1.xml"),
                    ("properties", "presProps", "presProps.xml"),
                ]),
            ),
            ("ppt/slides/slide1.xml", self.slide.clone()),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("layout", "slideLayout", "../slideLayouts/slideLayout1.xml")]),
            ),
            ("ppt/slideLayouts/slideLayout1.xml", self.layout.clone()),
            (
                "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
                rels(&[("master", "slideMaster", "../slideMasters/slideMaster1.xml")]),
            ),
            ("ppt/slideMasters/slideMaster1.xml", self.master.clone()),
            (
                "ppt/presProps.xml",
                format!(
                    "<p:presentationPr xmlns:p=\"{P}\"><p:showPr {}/></p:presentationPr>",
                    self.show
                        .map_or(String::new(), |show| format!("showAnimation=\"{show}\""))
                ),
            ),
        ];
        pptx::read(&zip(&parts)).unwrap()
    }
}

fn text_shape(id: u32, text: &str) -> String {
    shape(text).replace("id=\"2\"", &format!("id=\"{id}\""))
}

fn placeholder(id: u32, index: u32, kind: &str, text: &str) -> String {
    text_shape(id, text).replace(
        "<p:nvPr/>",
        &format!("<p:nvPr><p:ph idx=\"{index}\" type=\"{kind}\"/></p:nvPr>"),
    )
}

fn set(id: u32, target: u32, property: &str) -> String {
    format!(
        "<p:set><p:cBhvr><p:cTn id=\"{id}\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"{target}\"/></p:tgtEl><p:attrNameLst><p:attrName>{property}</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set>"
    )
}

fn timing(sets: &str) -> String {
    format!(
        "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" nodeType=\"tmRoot\"><p:childTnLst><p:seq><p:cTn id=\"2\" nodeType=\"mainSeq\"><p:childTnLst><p:par><p:cTn id=\"3\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"4\" presetID=\"1\" presetClass=\"entr\" nodeType=\"clickEffect\"><p:childTnLst>{sets}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"
    )
}

fn states(p: &Presentation) -> Vec<String> {
    let slide = &p.slides[0];
    let visible = slide.animation.as_ref().map_or_else(
        || vec![(0..slide.elements.len()).collect()],
        |a| a.steps.iter().map(|s| s.visible.clone()).collect(),
    );
    visible
        .into_iter()
        .map(|indices: Vec<usize>| {
            let mut view = p.clone();
            view.slides[0].elements = indices
                .into_iter()
                .map(|i| slide.elements[i].clone())
                .collect();
            text(&view)
        })
        .collect()
}

fn assert_roundtrips(p: &Presentation, expected: &[&str]) {
    assert_eq!(states(p), expected);
    for format in [
        typst_source::SlidePackage::Plain,
        typst_source::SlidePackage::Touying,
    ] {
        let back = compile_import_with(p, format).0;
        assert_eq!(states(&back), expected, "{format:?}");
        let imported = pptx::read(&pptx::write(&back).unwrap()).unwrap();
        assert_eq!(states(&imported), expected, "{format:?}");
        assert!(
            imported.diagnostics.is_empty(),
            "{:?}",
            imported.diagnostics
        );
    }
}

#[test]
fn every_set_in_a_shared_effect_is_retained() {
    let shapes = format!("{}{}", text_shape(2, "A"), text_shape(3, "B"));
    let sets = format!(
        "{}{}",
        set(20, 2, "style.visibility"),
        set(21, 3, "style.visibility")
    );
    let p = Deck::new(&shapes, &timing(&sets)).read();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_roundtrips(&p, &["", "AB"]);
}

#[test]
fn visibility_properties_are_case_insensitive() {
    for property in ["style.visibility", "Style.Visibility", "STYLE.VISIBILITY"] {
        let p = Deck::new(&text_shape(2, "A"), &timing(&set(20, 2, property))).read();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        assert_eq!(states(&p), ["", "A"]);
    }
}

#[test]
fn unsupported_sibling_sequences_and_later_properties_are_diagnosed() {
    let shapes = format!("{}{}", text_shape(2, "A"), text_shape(3, "B"));
    let base = timing(&set(20, 2, "style.visibility"));
    let interactive = base.replace(
        "</p:seq>",
        "</p:seq><p:seq><p:cTn id=\"30\" nodeType=\"interactiveSeq\"/></p:seq>",
    );
    let later = timing(&format!(
        "{}{}",
        set(20, 2, "style.visibility"),
        set(21, 3, "style.fontWeight")
    ));
    let outside = base.replace(
        "</p:seq>",
        &format!("</p:seq>{}", set(31, 3, "style.visibility")),
    );
    for timing in [interactive, later, outside] {
        let p = Deck::new(&shapes, &timing).read();
        assert_eq!(states(&p), ["AB"]);
        assert!(
            p.diagnostics.iter().any(|d| d.code == "pptx_animation"),
            "{:?}",
            p.diagnostics
        );
    }
}

#[test]
fn shape_click_conditions_are_not_promoted_to_slide_clicks() {
    let t = timing(&set(20, 2, "style.visibility")).replace(
        "<p:cond delay=\"indefinite\"/>",
        "<p:cond evt=\"onClick\" delay=\"0\"><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl></p:cond>",
    );
    let p = Deck::new(&text_shape(2, "A"), &t).read();
    assert_eq!(states(&p), ["A"]);
    assert!(p.diagnostics.iter().any(|d| d.code == "pptx_animation"));
}

#[test]
fn inherited_placeholder_targets_use_placeholder_matching_and_flags() {
    for source in ["sldMaster", "sldLayout"] {
        for (enabled, layout_enabled, show_shapes) in [
            (false, true, true),
            (true, true, true),
            (true, false, true),
            (false, true, false),
            (true, true, false),
        ] {
            let mut deck = Deck::new("", "");
            deck.slide = owner(
                "sld",
                &placeholder(2, 7, "obj", "A"),
                "",
                &format!("showMasterPhAnim=\"{enabled}\" showMasterSp=\"{show_shapes}\""),
            );
            deck.layout = owner(
                "sldLayout",
                &placeholder(9, 7, "obj", "Template"),
                &if source == "sldLayout" {
                    timing(&set(20, 9, "style.visibility"))
                } else {
                    String::new()
                },
                &format!("showMasterPhAnim=\"{layout_enabled}\""),
            );
            deck.master = owner(
                "sldMaster",
                &placeholder(5, 99, "body", "Template"),
                &if source == "sldMaster" {
                    timing(&set(20, 5, "style.visibility"))
                } else {
                    String::new()
                },
                "",
            );
            let p = deck.read();
            assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
            assert_roundtrips(
                &p,
                if enabled && (source == "sldLayout" || layout_enabled) {
                    &["", "A"]
                } else {
                    &["A"]
                },
            );
        }
    }
}

#[test]
fn inherited_decoration_targets_do_not_collide_with_slide_shape_ids() {
    let mut deck = Deck::new(&text_shape(2, "Slide"), "");
    deck.master = owner(
        "sldMaster",
        &text_shape(2, "Master"),
        &timing(&set(20, 2, "style.visibility")),
        "",
    );
    let p = deck.read();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert!(
        p.slides[0]
            .page_style
            .as_ref()
            .unwrap()
            .decorations
            .is_empty()
    );
    assert_roundtrips(&p, &["Slide", "MasterSlide"]);
}

#[test]
fn animated_decorations_preserve_paint_order_with_static_decorations() {
    let mut deck = Deck::new(&text_shape(2, "Slide"), "");
    deck.master = owner(
        "sldMaster",
        &format!(
            "{}{}{}",
            text_shape(2, "Before"),
            text_shape(3, "Animated"),
            text_shape(4, "After")
        ),
        &timing(&set(20, 3, "style.visibility")),
        "",
    );
    let p = deck.read();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(
        p.slides[0].page_style.as_ref().unwrap().decorations,
        [0],
        "decorations above an animated shape must stay in foreground order"
    );
    assert_roundtrips(&p, &["BeforeAfterSlide", "BeforeAnimatedAfterSlide"]);
}

#[test]
fn concurrent_inherited_and_local_sequences_are_not_silently_dropped() {
    let mut deck = Deck::new(
        &text_shape(2, "Slide"),
        &timing(&set(20, 2, "style.visibility")),
    );
    deck.master = owner(
        "sldMaster",
        &text_shape(2, "Master"),
        &timing(&set(20, 2, "style.visibility")),
        "",
    );
    let p = deck.read();
    assert_eq!(states(&p), ["MasterSlide"]);
    assert!(p.diagnostics.iter().any(|d| d.code == "pptx_animation"));
}

#[test]
fn disabled_slide_show_animation_stays_static_after_roundtrip() {
    for enabled in [None, Some(true), Some(false)] {
        let mut deck = Deck::new(
            &text_shape(2, "A"),
            &timing(&set(20, 2, "style.visibility")),
        );
        deck.show = enabled;
        let p = deck.read();
        assert_roundtrips(
            &p,
            if enabled == Some(false) {
                &["A"]
            } else {
                &["", "A"]
            },
        );
    }
}
