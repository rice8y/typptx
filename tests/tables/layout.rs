use super::*;
use typptx::{capture::Capture, graphics};
use typst::{LibraryExt, layout::FrameItem};

struct VanillaWorld<'a> {
    inner: &'a CompilerWorld,
    library: typst::utils::LazyHash<typst::Library>,
}

impl typst::World for VanillaWorld<'_> {
    fn library(&self) -> &typst::utils::LazyHash<typst::Library> {
        &self.library
    }
    fn book(&self) -> &typst::utils::LazyHash<typst::text::FontBook> {
        self.inner.book()
    }
    fn main(&self) -> typst::syntax::FileId {
        self.inner.main()
    }
    fn source(&self, id: typst::syntax::FileId) -> typst::diag::FileResult<typst::syntax::Source> {
        self.inner.source(id)
    }
    fn file(
        &self,
        id: typst::syntax::FileId,
    ) -> typst::diag::FileResult<typst::foundations::Bytes> {
        self.inner.file(id)
    }
    fn font(&self, index: usize) -> Option<typst::text::Font> {
        self.inner.font(index)
    }
    fn today(
        &self,
        offset: Option<typst::foundations::Duration>,
    ) -> Option<typst::foundations::Datetime> {
        self.inner.today(offset)
    }
}

#[test]
fn allocated_region_capture_preserves_typst_geometry_and_page_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("table.typ");
    fs::write(
        &input,
        r#"
        #set page(width:320pt,height:240pt,margin:20pt)
        #set text(font:"Libertinus Serif",size:18pt)
        #show table.cell: set text(fill:blue)
        #table(columns:(90pt,120pt),rows:(40pt,50pt),inset:0pt,
            table.cell(colspan:2,rowspan:2)[#block(width:100%)[Merged]])
        #block(width:220pt)[#table(columns:(40%,60%),[A],[B])]
        #table(columns:2,[#table(columns:2,[Inner],[Cells])],[Outer])
        #set text(dir:rtl)
        #table(columns:(90pt,120pt),rows:(40pt,50pt),gutter:5pt,
            table.cell(colspan:2)[Wide],[A],[B])
        #set text(dir:ltr)
        #table(columns:(90pt,120pt),
            table.header([Head],[Value]),
            table.cell(rowspan:2)[#for i in range(18) {[Row #i] + parbreak()}],
            [First],[Second])
    "#,
    )
    .unwrap();
    let world = CompilerWorld::new(&input, None, &[], &[]).unwrap();
    let ours = world.compile().unwrap().0;
    // Routines omit their function pointers from the cache key; avoid reusing
    // instrumented frames in the independent, unmodified compilation.
    typst::comemo::evict(0);
    let vanilla = VanillaWorld {
        inner: &world,
        library: typst::utils::LazyHash::new(typst::Library::default()),
    };
    let original = typst::compile::<typst_layout::PagedDocument>(&vanilla)
        .output
        .unwrap();
    assert!(original.pages().len() > 2);
    assert_eq!(ours.pages().len(), original.pages().len());
    compare(&measure(&original), &measure(&ours), "pages".into());
    typst::comemo::evict(0);
}

// Frame flattening can change rasterizer rounding at identical glyph positions.
// Compare the painted geometry directly, as well as its styles and page order.
fn measure(document: &typst_layout::PagedDocument) -> serde_json::Value {
    let capture = Capture::new(document);
    serde_json::Value::Array(capture.pages.iter().map(|leaves| {
        let mut marks = Vec::new();
        for leaf in leaves {
            match &leaf.item {
                FrameItem::Text(text) => {
                    let mut advance = 0.;
                    for glyph in &text.glyphs {
                        let x = advance + glyph.x_offset.at(text.size).to_pt();
                        let y = -glyph.y_offset.at(text.size).to_pt();
                        marks.push(serde_json::json!({
                            "glyph":glyph.id,"size":text.size.to_pt(),
                            "font":text.font.info().family,"fill":format!("{:?}", text.fill),
                            "position":[leaf.position.0+leaf.transform.sx.get()*x+leaf.transform.kx.get()*y,
                                leaf.position.1+leaf.transform.ky.get()*x+leaf.transform.sy.get()*y],
                            "advance":glyph.x_advance.at(text.size).to_pt(),
                        }));
                        advance += glyph.x_advance.at(text.size).to_pt();
                    }
                }
                FrameItem::Shape(..) => marks.push(serde_json::to_value(graphics::shape(leaf).unwrap()).unwrap()),
                _ => {}
            }
        }
        serde_json::Value::Array(marks)
    }).collect())
}
fn compare(a: &serde_json::Value, b: &serde_json::Value, path: String) {
    match (a, b) {
        (serde_json::Value::Number(a), serde_json::Value::Number(b)) => {
            assert!(
                (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-9,
                "{path}: {a} != {b}"
            );
        }
        (serde_json::Value::Array(a), serde_json::Value::Array(b)) => {
            assert_eq!(a.len(), b.len(), "{path}: different object count");
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                compare(a, b, format!("{path}[{i}]"));
            }
        }
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            assert_eq!(
                a.keys().collect::<Vec<_>>(),
                b.keys().collect::<Vec<_>>(),
                "{path}"
            );
            for (key, a) in a {
                compare(a, &b[key], format!("{path}.{key}"));
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}
