//! Page decorations become reusable masters while editable slide content,
//! animation targets, links, and image relationships retain their ownership.
use std::{
    collections::HashSet,
    io::{Cursor, Read},
    path::{Component, Path},
};
use typptx::{ir::*, lower, pptx, world::CompilerWorld};

type Package = zip::ZipArchive<Cursor<Vec<u8>>>;

fn compile() -> Presentation {
    compile_fixture("touying/masters.typ", &[], lower::AnimationFormat::Native)
}

fn compile_fixture(
    fixture: &str,
    inputs: &[(String, String)],
    animations: lower::AnimationFormat,
) -> Presentation {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let (doc, warnings) = CompilerWorld::new(&root.join(fixture), Some(&root), &[], inputs)
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = lower::convert_with_options(
        &doc,
        &lower::Options {
            animations,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    p
}

fn xml(zip: &mut Package, name: &str) -> String {
    let mut result = String::new();
    zip.by_name(name)
        .unwrap_or_else(|_| panic!("missing part {name}"))
        .read_to_string(&mut result)
        .unwrap();
    result
}

fn text(xml: &str) -> String {
    roxmltree::Document::parse(xml)
        .unwrap()
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "t")
        .filter_map(|n| n.text())
        .collect()
}

fn relationship_path(part: &str) -> String {
    let part = Path::new(part);
    part.parent()
        .unwrap()
        .join("_rels")
        .join(format!(
            "{}.rels",
            part.file_name().unwrap().to_str().unwrap()
        ))
        .to_str()
        .unwrap()
        .replace('\\', "/")
}

fn resolve(part: &str, target: &str) -> String {
    let joined = Path::new(part).parent().unwrap().join(target);
    let mut components = Vec::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                components.pop();
            }
            Component::Normal(name) => components.push(name.to_str().unwrap()),
            _ => {}
        }
    }
    components.join("/")
}

fn related(zip: &mut Package, part: &str, kind: &str) -> String {
    let rels = xml(zip, &relationship_path(part));
    let doc = roxmltree::Document::parse(&rels).unwrap();
    let target = doc
        .descendants()
        .find(|n| n.attribute("Type").is_some_and(|t| t.ends_with(kind)))
        .unwrap_or_else(|| panic!("{part}: missing {kind}"))
        .attribute("Target")
        .unwrap();
    resolve(part, target)
}

fn slide_master(zip: &mut Package, slide: usize) -> String {
    let layout = related(zip, &format!("ppt/slides/slide{slide}.xml"), "/slideLayout");
    related(zip, &layout, "/slideMaster")
}

fn relationship_value(zip: &mut Package, part: &str, id: &str) -> String {
    let rels = xml(zip, &relationship_path(part));
    let doc = roxmltree::Document::parse(&rels).unwrap();
    let rel = doc
        .descendants()
        .find(|n| n.attribute("Id") == Some(id))
        .unwrap();
    let target = rel.attribute("Target").unwrap();
    if rel.attribute("TargetMode") == Some("External") {
        return target.into();
    }
    let path = resolve(part, target);
    if rel.attribute("Type").unwrap().ends_with("/image") {
        let mut bytes = Vec::new();
        zip.by_name(&path).unwrap().read_to_end(&mut bytes).unwrap();
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(bytes)
    } else {
        path
    }
}

fn canonical(zip: &mut Package, part: &str, node: roxmltree::Node<'_, '_>) -> String {
    if node.is_text() {
        return format!("{:?}", node.text().unwrap());
    }
    let mut attributes: Vec<_> = node
        .attributes()
        .filter(|a| {
            !(node.tag_name().name() == "cNvPr" && matches!(a.name(), "id" | "name"))
                && !(node.tag_name().name() == "cNvPr"
                    && a.name() == "descr"
                    && (a.value().is_empty()
                        || a.value().starts_with("Location(")
                        || a.value().starts_with("display-list:")))
        })
        .map(|a| {
            let value = if a.namespace()
                == Some("http://schemas.openxmlformats.org/officeDocument/2006/relationships")
            {
                relationship_value(zip, part, a.value())
            } else {
                a.value().to_owned()
            };
            (a.namespace(), a.name(), value)
        })
        .collect();
    attributes.sort();
    let children: String = node
        .children()
        .filter(|n| n.is_element() || n.is_text())
        .map(|child| canonical(zip, part, child))
        .collect();
    format!(
        "({:?}:{:?}:{attributes:?}:{children})",
        node.tag_name().namespace(),
        node.tag_name().name()
    )
}

fn drawings(zip: &mut Package, part: &str) -> Vec<String> {
    let source = xml(zip, part);
    let tree = roxmltree::Document::parse(&source).unwrap();
    tree.descendants()
        .find(|n| n.tag_name().name() == "spTree")
        .unwrap()
        .children()
        .filter(|n| n.is_element() && !matches!(n.tag_name().name(), "nvGrpSpPr" | "grpSpPr"))
        .map(|node| canonical(zip, part, node))
        .collect()
}

#[test]
fn touying_decorations_are_shared_without_moving_body_or_click_targets() {
    let p = compile();
    assert_eq!(p.slides.len(), 6);
    assert!(p.slides.iter().all(|s| s.page_style.is_some()));
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    let master = slide_master(&mut zip, 2);
    assert_eq!(master, slide_master(&mut zip, 3));
    assert_eq!(master, slide_master(&mut zip, 6));
    assert_ne!(
        master,
        slide_master(&mut zip, 1),
        "cover has its own design"
    );
    assert_ne!(
        master,
        slide_master(&mut zip, 4),
        "focus slide has its own background"
    );
    assert_ne!(
        master,
        slide_master(&mut zip, 5),
        "page-specific background is retained"
    );
    let master_xml = xml(&mut zip, &master);
    let master_text = text(&master_xml);
    assert!(master_text.contains("Shared footer"), "{master_xml}");
    assert!(!master_text.contains("Repeated body"));
    assert!(!master_text.contains("First title"));
    let master_tree = roxmltree::Document::parse(&master_xml).unwrap();
    assert!(
        master_tree
            .descendants()
            .any(|n| n.tag_name().name() == "pic"),
        "logo stays an editable picture on the master"
    );
    let rels = xml(&mut zip, &relationship_path(&master));
    assert!(rels.contains("https://example.org/shared"));
    assert!(rels.contains("https://example.org/logo"));
    for relationship in roxmltree::Document::parse(&rels)
        .unwrap()
        .descendants()
        .filter(|n| n.attribute("Type").is_some_and(|t| t.ends_with("/image")))
    {
        let path = resolve(&master, relationship.attribute("Target").unwrap());
        assert!(zip.by_name(&path).unwrap().size() > 0);
    }
    for (slide, title) in [(2, "First title"), (3, "Second title"), (6, "Third title")] {
        let slide_xml = xml(&mut zip, &format!("ppt/slides/slide{slide}.xml"));
        let content = text(&slide_xml);
        assert!(content.contains(title), "{content}");
        assert!(content.contains("Repeated body stays editable on each slide."));
        assert!(!content.contains("Shared footer"));
        let tree = roxmltree::Document::parse(&slide_xml).unwrap();
        assert!(
            !tree.descendants().any(|n| n.tag_name().name() == "bg"),
            "background is inherited"
        );
        if slide == 2 {
            assert!(content.contains("Second click stays on this slide."));
            let ids: HashSet<_> = tree
                .descendants()
                .filter(|n| n.tag_name().name() == "cNvPr")
                .filter_map(|n| n.attribute("id"))
                .collect();
            let targets: Vec<_> = tree
                .descendants()
                .filter(|n| n.tag_name().name() == "spTgt")
                .collect();
            assert!(!targets.is_empty());
            assert!(
                targets
                    .iter()
                    .all(|n| ids.contains(n.attribute("spid").unwrap()))
            );
        }
    }
    // Moving an object to another part must not change any DrawingML style,
    // geometry, math, image bytes, or hyperlink target. Compare all objects to
    // the ordinary export after resolving part-local relationship IDs.
    assert_same_drawings(&p, &mut zip);
}

fn assert_same_drawings(p: &Presentation, zip: &mut Package) {
    let mut plain = p.clone();
    for slide in &mut plain.slides {
        slide.page_style = None;
    }
    let mut baseline = Package::new(Cursor::new(pptx::write(&plain).unwrap())).unwrap();
    for slide in 1..=p.slides.len() {
        let part = format!("ppt/slides/slide{slide}.xml");
        let master = slide_master(zip, slide);
        let mut inherited = drawings(zip, &master);
        inherited.extend(drawings(zip, &part));
        let mut expected = drawings(&mut baseline, &part);
        inherited.sort();
        expected.sort();
        assert_eq!(
            inherited, expected,
            "slide {slide}: master extraction changed a drawing"
        );
    }
}

#[test]
fn plain_typst_page_styles_share_decorations_and_preserve_layers() {
    let p = compile_fixture("page-masters.typ", &[], lower::AnimationFormat::Native);
    assert_eq!(p.slides.len(), 4);
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    let first = slide_master(&mut zip, 1);
    let second = slide_master(&mut zip, 3);
    assert_eq!(first, slide_master(&mut zip, 2));
    assert_eq!(second, slide_master(&mut zip, 4));
    assert_ne!(first, second, "different backgrounds have separate masters");
    for (master, background) in [(&first, "FFFFFF"), (&second, "EDF4FA")] {
        let source = xml(&mut zip, master);
        let shared = text(&source);
        assert!(source.contains(background));
        assert!(source.contains("153E5C"), "background artwork is shared");
        assert!(
            !source.contains("E65544"),
            "overlapping foreground stays local"
        );
        assert!(shared.contains("Shared header"));
        assert!(shared.contains("Shared footer"));
        assert!(!shared.contains("title"));
        assert!(!shared.contains("Repeated body"));
        assert!(xml(&mut zip, &relationship_path(master)).contains("https://example.org/footer"));
    }
    for (i, title) in [(1, "First"), (2, "Second"), (3, "Third"), (4, "Fourth")] {
        let source = xml(&mut zip, &format!("ppt/slides/slide{i}.xml"));
        let local = text(&source);
        assert!(source.contains("E65544"));
        assert!(local.contains(title));
        assert!(local.contains("Repeated body stays editable on each slide."));
        assert!(local.contains(&i.to_string()));
        assert!(!local.contains("Shared"));
    }
    assert_same_drawings(&p, &mut zip);
}

#[test]
fn repeated_body_is_not_a_master_without_page_decorations() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(
        &input,
        r#"
#set page(width: 400pt, height: 240pt, margin: 30pt)
#set text(font: "Libertinus Serif")
#for i in range(2) {
  [Repeated header-looking body.]
  rect(width: 200pt, height: 20pt, fill: blue)
  pagebreak(weak: true)
}
"#,
    )
    .unwrap();
    let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = lower::convert(&doc).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.slides.len(), 2);
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    for i in 1..=2 {
        let master = slide_master(&mut zip, i);
        assert!(drawings(&mut zip, &master).is_empty());
        let part = format!("ppt/slides/slide{i}.xml");
        assert!(text(&xml(&mut zip, &part)).contains("Repeated header-looking body."));
        assert!(!drawings(&mut zip, &part).is_empty());
    }
    assert_same_drawings(&p, &mut zip);
}

#[test]
fn custom_overlay_producer_shares_only_cross_slide_decorations() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(
        &input,
        r#"
#set text(font: "Libertinus Serif")
#let frame(step, header, body) = page(
  width: 400pt, height: 240pt, margin: 30pt,
  header: header, footer: [Shared footer],
)[
  #metadata((t: "Overlay", v: step)) <pdfpc>
  #body
]
#frame(0, [Only first slide])[First state.]
#frame(1, [Only first slide])[Second state.]
#frame(0, [Only second slide])[Third state.]
"#,
    )
    .unwrap();
    let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    for animations in [
        lower::AnimationFormat::Native,
        lower::AnimationFormat::Slides,
    ] {
        let p = lower::convert_with_options(
            &doc,
            &lower::Options {
                animations,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let native = animations == lower::AnimationFormat::Native;
        assert_eq!(p.slides.len(), if native { 2 } else { 3 });
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        let master = slide_master(&mut zip, 1);
        assert_eq!(text(&xml(&mut zip, &master)), "Shared footer");
        for i in 1..=p.slides.len() {
            assert_eq!(master, slide_master(&mut zip, i));
            let local = text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")));
            assert!(local.contains(if i == p.slides.len() {
                "Only second slide"
            } else {
                "Only first slide"
            }));
        }
        assert_eq!(p.slides[0].animation.is_some(), native);
        assert_same_drawings(&p, &mut zip);
    }
}

#[test]
fn foreground_overlap_stays_local_and_master_links_keep_their_targets() {
    let dir = tempfile::tempdir().unwrap();
    image::RgbImage::from_pixel(20, 10, image::Rgb([30, 90, 150]))
        .save(dir.path().join("logo.png"))
        .unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(&input, r##"
#import "@preview/touying:0.8.0": *
#show: themes.default.default-theme.with(
  config-page(width: 400pt, height: 240pt, margin: 30pt,
    background: place(top + left, rect(width: 400pt, height: 240pt, fill: rgb("#dae9f4"))),
    foreground: place(top + left, dx: 30pt, dy: 30pt, rect(width: 170pt, height: 40pt, fill: rgb("#e65544"))),
    header: align(right, image("logo.png", width: 20pt)),
    footer: link(<destination>)[Shared destination link],
  ),
  config-common(slide-level: 2, new-section-slide-fn: none),
)
#set text(font: "Libertinus Serif")
== First
Under foreground.
== Second
Under foreground. Destination <destination>
"##).unwrap();
    let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = lower::convert(&doc).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    let master = slide_master(&mut zip, 1);
    assert_eq!(master, slide_master(&mut zip, 2));
    let master_xml = xml(&mut zip, &master);
    assert!(
        master_xml.contains("DAE9F4"),
        "background decoration belongs to the master"
    );
    assert!(
        !master_xml.contains("E65544"),
        "foreground must remain above slide content"
    );
    assert!(master_xml.contains("p:pic"));
    assert_eq!(
        related(&mut zip, &master, "/slide"),
        "ppt/slides/slide2.xml"
    );
    for i in 1..=2 {
        assert!(xml(&mut zip, &format!("ppt/slides/slide{i}.xml")).contains("E65544"));
    }
}

#[test]
fn repeated_overlays_do_not_make_slide_specific_labels_shared() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(
        &input,
        r#"
#import "@preview/touying:0.8.0": *
#show: themes.default.default-theme.with(
  config-page(header: [Only this slide], footer: context counter(page).display()),
)
#set text(font: "Libertinus Serif")
== One slide
First step.
#pause
Second step.
"#,
    )
    .unwrap();
    let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    for animations in [
        lower::AnimationFormat::Native,
        lower::AnimationFormat::Slides,
    ] {
        let p = lower::convert_with_options(
            &doc,
            &lower::Options {
                animations,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        for i in 1..=p.slides.len() {
            let master = slide_master(&mut zip, i);
            assert!(!text(&xml(&mut zip, &master)).contains("Only this slide"));
            assert!(
                text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")))
                    .contains("Only this slide")
            );
        }
    }
}

#[test]
fn builtin_touying_themes_share_masters_for_common_page_decorations() {
    for theme in [
        "default",
        "simple",
        "university",
        "metropolis",
        "aqua",
        "dewdrop",
        "stargazer",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("main.typ");
        std::fs::write(
            &input,
            format!(
                r##"
#import "@preview/touying:0.8.0": *
#show: themes.{theme}.{theme}-theme.with(
  config-common(slide-level: 2, new-section-slide-fn: none),
  config-info(title: [Shared theme title], author: [Shared author], date: none),
)
#set text(font: "Libertinus Serif")
= Section
== First body title
Same body remains on the slide.
== Second body title
Same body remains on the slide.
"##
            ),
        )
        .unwrap();
        let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
            .unwrap()
            .compile()
            .unwrap();
        assert!(warnings.is_empty(), "{theme}: {warnings:?}");
        let p = lower::convert(&doc).unwrap();
        assert_eq!(p.slides.len(), 2, "{theme}");
        assert!(p.diagnostics.is_empty(), "{theme}: {:?}", p.diagnostics);
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        let master = slide_master(&mut zip, 1);
        assert_eq!(
            master,
            slide_master(&mut zip, 2),
            "{theme}: a progress bar must not create a master per slide"
        );
        assert!(!text(&xml(&mut zip, &master)).contains("Same body"));
        for i in 1..=2 {
            assert!(
                text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")))
                    .contains("Same body remains on the slide.")
            );
        }
    }
}

#[test]
fn diatypst_normal_and_full_themes_share_editable_masters() {
    for (version, theme) in ["0.9.3", "0.10.1"]
        .into_iter()
        .flat_map(|v| ["normal", "full"].map(|t| (v, t)))
    {
        let p = compile_fixture(
            "diatypst/masters.typ",
            &[
                ("version".into(), version.into()),
                ("theme".into(), theme.into()),
            ],
            lower::AnimationFormat::Native,
        );
        assert_eq!(p.slides.len(), 5, "{theme}");
        assert!(p.slides.iter().all(|s| s.page_style.is_some()));
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        let master = slide_master(&mut zip, 3);
        assert_eq!(master, slide_master(&mut zip, 4), "{theme}");
        assert_eq!(master, slide_master(&mut zip, 5), "{theme}");
        assert_ne!(master, slide_master(&mut zip, 1), "cover");
        assert_ne!(master, slide_master(&mut zip, 2), "section");
        let shared = text(&xml(&mut zip, &master));
        assert!(shared.contains("Shared footer"), "{theme}: {shared}");
        assert!(shared.contains("Shared right footer"), "{theme}: {shared}");
        assert!(!shared.contains("Repeated body"));
        for (i, title) in [(3, "First title"), (4, "Second title"), (5, "Third title")] {
            let local = text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")));
            assert!(local.contains(title), "{theme}: {local}");
            assert!(local.contains("Repeated body stays editable on each slide."));
            assert!(!local.contains("Shared footer"));
            assert!(local.contains(&format!("{i} / 5")), "counter: {local}");
        }
        assert_same_drawings(&p, &mut zip);
    }
}

#[test]
fn polylux_external_template_shares_decorations_and_keeps_clicks_local() {
    for animations in [
        lower::AnimationFormat::Native,
        lower::AnimationFormat::Slides,
    ] {
        let p = compile_fixture("polylux/masters.typ", &[], animations);
        let native = animations == lower::AnimationFormat::Native;
        assert_eq!(p.slides.len(), if native { 5 } else { 6 });
        assert!(p.slides.iter().all(|s| s.page_style.is_some()));
        let body_slides = if native {
            vec![2, 3, 5]
        } else {
            vec![2, 3, 4, 6]
        };
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        let master = slide_master(&mut zip, 2);
        for &i in &body_slides {
            assert_eq!(master, slide_master(&mut zip, i));
            let local = text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")));
            assert!(local.contains("Repeated body stays editable on each slide."));
            assert!(!local.contains("Shared footer"));
        }
        assert_ne!(master, slide_master(&mut zip, 1));
        assert_ne!(master, slide_master(&mut zip, if native { 4 } else { 5 }));
        let shared = text(&xml(&mut zip, &master));
        assert!(shared.contains("Shared footer"));
        assert!(!shared.contains("title"));
        assert!(xml(&mut zip, &relationship_path(&master)).contains("https://example.org/shared"));
        let slide = xml(&mut zip, "ppt/slides/slide2.xml");
        let tree = roxmltree::Document::parse(&slide).unwrap();
        let targets: Vec<_> = tree
            .descendants()
            .filter(|n| n.tag_name().name() == "spTgt")
            .collect();
        assert_eq!(!targets.is_empty(), native);
        for target in targets {
            assert!(
                tree.descendants().any(|n| n.tag_name().name() == "cNvPr"
                    && n.attribute("id") == target.attribute("spid"))
            );
        }
        assert_same_drawings(&p, &mut zip);
    }
}

#[test]
fn local_templates_share_masters_without_package_detection() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("custom-theme.typ"),
        r#"
#let setup(body) = {
  set page(width: 400pt, height: 240pt, margin: 30pt,
    header: [Shared header], footer: context counter(page).display())
  body
}
"#,
    )
    .unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(
        &input,
        r#"
#import "custom-theme.typ": setup
#set text(font: "Libertinus Serif")
#setup[
  First body.
  #pagebreak()
  Second body.
]
// Identical decorations from a different source share the same master.
#page(width: 400pt, height: 240pt, margin: 30pt,
  header: [Shared header], footer: context counter(page).display())[
  Third body.
]
"#,
    )
    .unwrap();
    let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let p = lower::convert(&doc).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    assert_eq!(p.slides.len(), 3);
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    let master = slide_master(&mut zip, 1);
    assert_eq!(master, slide_master(&mut zip, 2));
    assert_eq!(master, slide_master(&mut zip, 3));
    assert_eq!(text(&xml(&mut zip, &master)), "Shared header");
    for (i, body) in [(1, "First body."), (2, "Second body."), (3, "Third body.")] {
        let local = text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")));
        assert!(local.contains(body));
        assert!(local.contains(&i.to_string()));
        assert!(!local.contains("Shared header"));
    }
    assert_same_drawings(&p, &mut zip);
}

#[test]
fn diatypst_dot_navigation_stays_local_and_keeps_destinations() {
    let p = compile_fixture(
        "diatypst/masters.typ",
        &[("count".into(), "dot".into())],
        lower::AnimationFormat::Native,
    );
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    let master = slide_master(&mut zip, 3);
    assert_eq!(master, slide_master(&mut zip, 4));
    assert_eq!(master, slide_master(&mut zip, 5));
    assert!(text(&xml(&mut zip, &master)).contains("Shared footer"));
    for slide in 3..=5 {
        let part = format!("ppt/slides/slide{slide}.xml");
        let source = xml(&mut zip, &part);
        let tree = roxmltree::Document::parse(&source).unwrap();
        let links: Vec<_> = tree
            .descendants()
            .filter(|n| n.tag_name().name() == "hlinkClick")
            .collect();
        let destinations: HashSet<_> = links
            .iter()
            .map(|link| {
                relationship_value(
                    &mut zip,
                    &part,
                    link.attribute((
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                        "id",
                    ))
                    .unwrap(),
                )
            })
            .collect();
        assert_eq!(
            destinations,
            (1..=5)
                .map(|i| format!("ppt/slides/slide{i}.xml"))
                .collect(),
            "each navigation dot stays on slide {slide}"
        );
    }
    assert_same_drawings(&p, &mut zip);
}

#[test]
fn other_polylux_templates_share_their_fixed_footer_labels() {
    for (template, setup, slide) in [
        (
            "friendly",
            r#"
#import "@preview/friendly-polylux:0.1.0" as theme
#show: theme.setup.with(short-title: [Shared title], short-speaker: [Shared speaker])
"#,
            "#slide[= First\nRepeated body.]\n#slide[= Second\nRepeated body.]",
        ),
        (
            "rectangles",
            r#"
#import "@preview/rectangles-polylux:0.1.0": *
#show: rectangles-theme.with(title: [Shared title], authors: ("Shared speaker",), date: "2026-01-15")
"#,
            "#slide(title: [First])[Repeated body.]\n#slide(title: [Second])[Repeated body.]",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("main.typ");
        std::fs::write(
            &input,
            format!(
                r#"
#import "@preview/polylux:0.4.0": *
{setup}
#set text(font: "Libertinus Serif")
{slide}
"#
            ),
        )
        .unwrap();
        let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
            .unwrap()
            .compile()
            .unwrap();
        assert!(
            warnings.iter().all(|w| template == "rectangles"
                && (w.ends_with("unknown font family: new computer modern sans")
                    || w.ends_with("unknown font family: new computer modern sans math"))),
            "{template}: {warnings:?}"
        );
        let p = lower::convert(&doc).unwrap();
        assert!(p.diagnostics.is_empty(), "{template}: {:?}", p.diagnostics);
        assert_eq!(p.slides.len(), 2);
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        let master = slide_master(&mut zip, 1);
        assert_eq!(master, slide_master(&mut zip, 2), "{template}");
        let shared = text(&xml(&mut zip, &master));
        assert!(shared.contains("Shared title"), "{template}: {shared}");
        assert!(shared.contains("Shared speaker"), "{template}: {shared}");
        assert!(!shared.contains("Repeated body"), "{template}");
        assert_same_drawings(&p, &mut zip);
    }
}

#[test]
fn footer_fields_keep_source_positions_without_splitting_body_paragraphs() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(
        &input,
        r#"
#set page(width: 400pt, height: 240pt, margin: 30pt,
  footer: [Shared footer #h(1fr) #context counter(page).display()])
#set text(font: "Libertinus Serif", size: 12pt)
Body left #h(1fr) Body right
#pagebreak()
Body left #h(1fr) Body right
"#,
    )
    .unwrap();
    let (doc, warnings) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let capture = typptx::capture::Capture::new(&doc);
    let p = lower::convert(&doc).unwrap();
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    for (page, slide) in p.slides.iter().enumerate() {
        let blocks: Vec<_> = slide
            .elements
            .iter()
            .filter_map(|e| {
                if let Element::Text(t) = e {
                    Some(t)
                } else {
                    None
                }
            })
            .collect();
        let contents = |t: &TextBlock| {
            t.paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .map(|r| r.text.as_str())
                .collect::<String>()
        };
        let body = blocks
            .iter()
            .find(|b| contents(b).contains("Body left"))
            .unwrap();
        assert!(contents(body).contains("Body right"));
        assert!(contents(body).contains('\t'));
        for label in ["Shared footer".to_string(), (page + 1).to_string()] {
            let block = blocks.iter().find(|b| contents(b) == label).unwrap();
            let (leaf, text) = capture.pages[page]
                .iter()
                .find_map(|leaf| {
                    if let typst::layout::FrameItem::Text(text) = &leaf.item {
                        (text.text.as_str() == label).then_some((leaf, text))
                    } else {
                        None
                    }
                })
                .unwrap();
            assert!(
                (block.bounds.x - leaf.position.0).abs() < 0.01,
                "{label}: horizontal position changed"
            );
            assert!(block.bounds.width >= text.width().to_pt() - 0.01);
            assert!(!block.wrap);
        }
    }
    let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
    let master = slide_master(&mut zip, 1);
    assert!(text(&xml(&mut zip, &master)).contains("Shared footer"));
    assert!(!text(&xml(&mut zip, &master)).contains("Body left"));
}

#[test]
fn polylux_overlays_alone_do_not_make_a_label_shared() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("main.typ");
    std::fs::write(
        &input,
        r#"
#import "@preview/polylux:0.4.0": *
#set page(width: 400pt, height: 240pt, margin: 30pt,
  header: [Only this slide], footer: [Shared-looking label #h(1fr) #toolbox.slide-number])
#set text(font: "Libertinus Serif")
#slide[First step. #uncover(2)[Second step.]]
"#,
    )
    .unwrap();
    let (doc, _) = CompilerWorld::new(&input, None, &[], &[])
        .unwrap()
        .compile()
        .unwrap();
    for animations in [
        lower::AnimationFormat::Native,
        lower::AnimationFormat::Slides,
    ] {
        let p = lower::convert_with_options(
            &doc,
            &lower::Options {
                animations,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
        let mut zip = Package::new(Cursor::new(pptx::write(&p).unwrap())).unwrap();
        for i in 1..=p.slides.len() {
            let master = slide_master(&mut zip, i);
            let shared = text(&xml(&mut zip, &master));
            let local = text(&xml(&mut zip, &format!("ppt/slides/slide{i}.xml")));
            for label in ["Only this slide", "Shared-looking label"] {
                assert!(!shared.contains(label));
                assert!(local.contains(label));
            }
        }
    }
}
