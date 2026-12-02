use super::*;
use std::io::Read;

const GLOW: &str =
    "<a:effectLst><a:glow rad=\"12700\"><a:srgbClr val=\"FF0000\"/></a:glow></a:effectLst>";
const SCENE: &str = "<a:scene3d><a:camera prst=\"perspectiveFront\"/><a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>";
const CELL: &str = "<a:cell3D><a:bevel w=\"254000\" h=\"254000\"/><a:lightRig rig=\"threePt\" dir=\"t\"/></a:cell3D>";

fn table(properties: &str, cell: &str, body: &str, run: &str) -> String {
    format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"3\" name=\"Table\"/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"1270000\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr>{properties}</a:tblPr><a:tblGrid><a:gridCol w=\"1270000\"/></a:tblGrid><a:tr h=\"1270000\"><a:tc><a:txBody><a:bodyPr>{body}</a:bodyPr><a:lstStyle/><a:p><a:r><a:rPr>{run}</a:rPr><a:t>Cell</a:t></a:r></a:p></a:txBody><a:tcPr>{cell}</a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    )
}

fn effects(p: &Presentation) -> usize {
    p.diagnostics
        .iter()
        .filter(|d| d.code == "pptx_effects")
        .count()
}

#[test]
fn effects_and_3d_are_reported_for_each_content_owner() {
    for effect in [
        GLOW,
        "<a:effectDag><a:alphaInv/></a:effectDag>",
        "<a:effectLst/>",
        "<a:effectDag/>",
        "",
    ] {
        let expected = usize::from(effect == GLOW || effect.contains("alphaInv"));
        for body in [
            shape("Text").replace("<a:r>", &format!("<a:r><a:rPr>{effect}</a:rPr>")),
            table(effect, "", "", ""),
            table("", "", "", effect),
        ] {
            let p = pptx::read(&fixture(&body, vec![])).unwrap();
            assert_eq!(effects(&p), expected, "{body}: {:?}", p.diagnostics);
            assert!(!text(&p).is_empty());
        }
        let source = shape("Text");
        let bytes = fixture(&source, vec![]);
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut parts = Vec::new();
        for i in 0..archive.len() {
            let mut part = archive.by_index(i).unwrap();
            let name = part.name().to_owned();
            let mut xml = String::new();
            part.read_to_string(&mut xml).unwrap();
            if name == "ppt/slides/slide1.xml" {
                xml=xml.replace("<p:cSld>", &format!("<p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"FFFFFF\"/></a:solidFill>{effect}</p:bgPr></p:bg>"));
            }
            parts.push((name, xml));
        }
        let p = pptx::read(&zip(&parts
            .iter()
            .map(|(name, xml)| (name.as_str(), xml.clone()))
            .collect::<Vec<_>>()))
        .unwrap();
        assert_eq!(effects(&p), expected, "{effect}: {:?}", p.diagnostics);
        assert_eq!(text(&p), "Text");
    }
    for effect in [SCENE, "<a:sp3d extrusionH=\"254000\"/>"] {
        for body in [
            shape("3D").replace("bIns=\"0\"/>", &format!("bIns=\"0\">{effect}</a:bodyPr>")),
            table("", "", effect, ""),
        ] {
            let p = pptx::read(&fixture(&body, vec![])).unwrap();
            assert_eq!(effects(&p), 1, "{:?}", p.diagnostics);
        }
    }
    assert_eq!(
        effects(&pptx::read(&fixture(&table("", CELL, "", ""), vec![])).unwrap()),
        1
    );
}

#[test]
fn empty_run_effect_list_clears_inherited_effects() {
    for local in ["", "<a:effectLst/>", "<a:effectDag/>"] {
        let body = shape("Inherited")
            .replace("<a:latin", &format!("{GLOW}<a:latin"))
            .replace("<a:r>", &format!("<a:r><a:rPr>{local}</a:rPr>"));
        let p = pptx::read(&fixture(&body, vec![])).unwrap();
        assert_eq!(
            effects(&p),
            usize::from(local.is_empty()),
            "{:?}",
            p.diagnostics
        );
        assert_eq!(text(&p), "Inherited");
    }
    let body = shape("One")
        .replace("<a:latin", &format!("{GLOW}<a:latin"))
        .replace("</a:p>", "<a:r><a:t>Two</a:t></a:r></a:p>");
    let p = pptx::read(&fixture(&body, vec![])).unwrap();
    assert_eq!(effects(&p), 1);
}

#[test]
fn effects_diagnostics_obey_cli_conversion_modes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.pptx");
    let body = shape("Kept").replace("<a:r>", &format!("<a:r><a:rPr>{GLOW}</a:rPr>"));
    fs::write(&input, fixture(&body, vec![])).unwrap();
    for flag in [None, Some("--strict"), Some("--skip-unsupported")] {
        let output = dir.path().join("output.typ");
        fs::write(&output, "Existing output").unwrap();
        let report = dir.path().join("report.json");
        let mut command = Command::new(env!("CARGO_BIN_EXE_typptx"));
        command
            .arg(&input)
            .arg("-o")
            .arg(&output)
            .arg("--report")
            .arg(&report)
            .arg("--typst-format")
            .arg("plain");
        if let Some(flag) = flag {
            command.arg(flag);
        }
        let result = command.output().unwrap();
        assert_eq!(
            result.status.success(),
            flag != Some("--strict"),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            fs::read_to_string(&report)
                .unwrap()
                .contains("pptx_effects")
        );
        let source = fs::read_to_string(output).unwrap();
        if flag == Some("--strict") {
            assert_eq!(source, "Existing output");
        } else {
            assert!(source.contains("Kept"));
        }
    }
}
