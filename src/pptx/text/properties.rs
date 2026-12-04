//! DrawingML run, paragraph, and list properties.
use super::{
    Brush, Bullet, Paragraph, Relationships, Run, TextBlock, TextPointValue, a, centipt, color,
    coordinate32, emu, enumeration, gradient, outline, percentage, solid,
};

macro_rules! character_properties {
    ($run:expr,$link:expr,$ty:ident,$field:ident,$choice:ident) => {{
        let s = &$run.style;
        // Office scales script runs to about two thirds of their nominal size.
        let size = if s.baseline.abs() > 0.001 {
            s.size * 1.5
        } else {
            s.size
        };
        a::$ty {
            language: Some(s.language.clone()),
            font_size: Some(centipt(size) as i32),
            baseline: Some(percentage(s.baseline / size)),
            spacing: Some(TextPointValue::Points100(centipt(s.letter_spacing) as i32)),
            // An omitted kern attribute disables kerning in Office table cells.
            // Use a positive threshold to enable the source's kerning setting.
            kerning: Some(if s.kerning { 1 } else { 0 }),
            bold: Some(s.bold.into()),
            capital: s.capitalization.as_deref().map(enumeration),
            italic: Some(s.italic.into()),
            underline: Some(enumeration(if s.underline { "sng" } else { "none" })),
            strike: Some(enumeration(if s.strike { "sngStrike" } else { "noStrike" })),
            dirty: Some(false.into()),
            right_to_left: Some(a::RightToLeft {
                val: Some(s.rtl.into()),
            }),
            $field: Some(match &s.fill {
                None => a::$choice::SolidFill(Box::new(solid(s.color))),
                Some(Brush::Solid { color }) => a::$choice::SolidFill(Box::new(solid(*color))),
                Some(b) => a::$choice::GradientFill(Box::new(gradient(b))),
            }),
            highlight: s.highlight.map(|c| {
                Box::new(a::Highlight {
                    highlight_choice: Some(a::HighlightChoice::RgbColorModelHex(Box::new(color(
                        c,
                    )))),
                })
            }),
            outline: s.outline.as_ref().map(|s| Box::new(outline(Some(s)))),
            latin_font: Some(a::LatinFont {
                typeface: Some(s.font.clone()),
                pitch_family: Some(s.pitch_family as i8),
                ..Default::default()
            }),
            east_asian_font: Some(a::EastAsianFont {
                typeface: Some(s.font.clone()),
                ..Default::default()
            }),
            complex_script_font: Some(a::ComplexScriptFont {
                typeface: Some(s.font.clone()),
                ..Default::default()
            }),
            hyperlink_on_click: $link.map(|link: &a::HyperlinkOnClick| Box::new(link.clone())),
            ..Default::default()
        }
    }};
}
pub(in crate::pptx) fn run_properties(
    run: &Run,
    link: Option<&a::HyperlinkOnClick>,
) -> a::RunProperties {
    let link = link.cloned().map(|mut link| {
        use ooxmlsdk::{common::XmlNamespace, namespaces::XmlKnownNamespace, schemas::ahyp};
        // A run's solid/gradient fill alone does not override the theme's
        // hyperlink color. Explicitly retain the source text fill in Office.
        link.hyperlink_extension_list = Some(a::HyperlinkExtensionList {
            hyperlink_extension: vec![a::HyperlinkExtension {
                uri: "{A12FA001-AC4F-418D-AE19-62706E023703}".into(),
                hyperlink_extension_choice: Some(a::HyperlinkExtensionChoice::HyperlinkColor(
                    ahyp::HyperlinkColor {
                        xmlns: vec![XmlNamespace::known(XmlKnownNamespace::Ahyp)],
                        val: ahyp::HyperlinkColorEnum::Tx,
                    },
                )),
            }],
            ..Default::default()
        });
        link
    });
    character_properties!(
        run,
        link.as_ref(),
        RunProperties,
        run_properties_choice1,
        RunPropertiesChoice
    )
}
pub(super) fn default_properties(run: &Run) -> a::DefaultRunProperties {
    character_properties!(
        run,
        None::<&a::HyperlinkOnClick>,
        DefaultRunProperties,
        default_run_properties_choice1,
        DefaultRunPropertiesChoice
    )
}
pub(super) fn end_properties(run: &Run) -> a::EndParagraphRunProperties {
    character_properties!(
        run,
        None::<&a::HyperlinkOnClick>,
        EndParagraphRunProperties,
        end_paragraph_run_properties_choice1,
        EndParagraphRunPropertiesChoice
    )
}
pub(in crate::pptx) fn properties(p: &Paragraph, rels: &Relationships) -> a::ParagraphProperties {
    let mut out = a::ParagraphProperties {
        level: Some(i32::from(p.level)),
        // PowerPoint mirrors paragraph margins when rtl is set: marL is
        // still the leading margin, while our IR stores physical sides.
        left_margin: Some(emu(if p.rtl { p.margin_right } else { p.margin_left }) as i32),
        right_margin: Some(emu(if p.rtl { p.margin_left } else { p.margin_right }) as i32),
        right_to_left: Some(p.rtl.into()),
        indent: Some(emu(p.indent) as i32),
        alignment: Some(enumeration(&p.alignment)),
        latin_line_break: Some(p.break_latin.into()),
        font_alignment: Some(enumeration("base")),
        line_spacing: Some(Box::new(a::LineSpacing {
            line_spacing_choice: Some(a::LineSpacingChoice::SpacingPoints(a::SpacingPoints {
                val: centipt(p.line_spacing) as i32,
            })),
        })),
        space_before: Some(Box::new(a::SpaceBefore {
            space_before_choice: Some(a::SpaceBeforeChoice::SpacingPoints(a::SpacingPoints {
                val: centipt(p.space_before) as i32,
            })),
        })),
        space_after: Some(Box::new(a::SpaceAfter {
            space_after_choice: Some(a::SpaceAfterChoice::SpacingPoints(a::SpacingPoints {
                val: centipt(p.space_after) as i32,
            })),
        })),
        ..Default::default()
    };
    out.paragraph_properties_choice4 = Some(match &p.bullet {
        Some(bullet @ Bullet::Picture { size, .. }) => {
            out.paragraph_properties_choice2 = Some(
                a::ParagraphPropertiesChoice2::BulletSizePoints(a::BulletSizePoints {
                    // PowerPoint draws picture bullets at 70% of this nominal
                    // point size. Keep the realized image height from Typst.
                    val: centipt(*size / 0.7) as i32,
                }),
            );
            a::ParagraphPropertiesChoice4::PictureBullet(Box::new(a::PictureBullet {
                blip: Box::new(rels.bullet(bullet)),
            }))
        }
        Some(Bullet::Character {
            character,
            font,
            color: c,
            size,
        }) => {
            out.paragraph_properties_choice1 = Some(a::ParagraphPropertiesChoice::BulletColor(
                Box::new(a::BulletColor {
                    bullet_color_choice: Some(a::BulletColorChoice::RgbColorModelHex(Box::new(
                        color(*c),
                    ))),
                }),
            ));
            out.paragraph_properties_choice2 = Some(
                a::ParagraphPropertiesChoice2::BulletSizePoints(a::BulletSizePoints {
                    val: centipt(*size) as i32,
                }),
            );
            out.paragraph_properties_choice3 =
                Some(a::ParagraphPropertiesChoice3::BulletFont(a::BulletFont {
                    typeface: Some(font.clone()),
                    ..Default::default()
                }));
            a::ParagraphPropertiesChoice4::CharacterBullet(a::CharacterBullet {
                char: character.clone(),
            })
        }
        Some(Bullet::Number { scheme, start }) => {
            a::ParagraphPropertiesChoice4::AutoNumberedBullet(a::AutoNumberedBullet {
                r#type: enumeration(scheme),
                start_at: start.map(|s| s as i32),
            })
        }
        None => a::ParagraphPropertiesChoice4::NoBullet,
    });
    if !p.tab_stops.is_empty() {
        out.tab_stop_list = Some(a::TabStopList {
            tab_stop: p
                .tab_stops
                .iter()
                .map(|pos| a::TabStop {
                    position: Some(coordinate32(
                        pos + if p.rtl { p.margin_right } else { p.margin_left },
                    )),
                    alignment: Some(enumeration(if p.rtl { "r" } else { "l" })),
                })
                .collect(),
        });
    }
    if let Some(run) = p
        .runs
        .iter()
        .find(|r| r.style.baseline == 0.)
        .or(p.runs.first())
    {
        let mut run = run.clone();
        run.style.baseline = 0.;
        out.default_run_properties = Some(Box::new(default_properties(&run)));
    }
    out
}

// The schema names the same paragraph attributes separately for each list level.
// Keep their mapping in one macro so fixes affect the paragraph and all levels.
macro_rules! list_level {
    ($p:expr,$rels:expr,$ty:ident,$f1:ident,$e1:ident,$f2:ident,$e2:ident,$f3:ident,$e3:ident,$f4:ident,$e4:ident) => {{
        let p = properties($p, $rels);
        Box::new(a::$ty {
            left_margin: p.left_margin,
            right_margin: p.right_margin,
            level: p.level,
            indent: p.indent,
            alignment: p.alignment,
            default_tab_size: p.default_tab_size,
            right_to_left: p.right_to_left,
            east_asian_line_break: p.east_asian_line_break,
            font_alignment: p.font_alignment,
            latin_line_break: p.latin_line_break,
            height: p.height,
            line_spacing: p.line_spacing,
            space_before: p.space_before,
            space_after: p.space_after,
            tab_stop_list: p.tab_stop_list,
            default_run_properties: p.default_run_properties,
            extension_list: p.extension_list,
            $f1: p.paragraph_properties_choice1.map(|v| match v {
                a::ParagraphPropertiesChoice::BulletColorText => a::$e1::BulletColorText,
                a::ParagraphPropertiesChoice::BulletColor(v) => a::$e1::BulletColor(v),
            }),
            $f2: p.paragraph_properties_choice2.map(|v| match v {
                a::ParagraphPropertiesChoice2::BulletSizeText => a::$e2::BulletSizeText,
                a::ParagraphPropertiesChoice2::BulletSizePercentage(v) => {
                    a::$e2::BulletSizePercentage(v)
                }
                a::ParagraphPropertiesChoice2::BulletSizePoints(v) => a::$e2::BulletSizePoints(v),
            }),
            $f3: p.paragraph_properties_choice3.map(|v| match v {
                a::ParagraphPropertiesChoice3::BulletFontText => a::$e3::BulletFontText,
                a::ParagraphPropertiesChoice3::BulletFont(v) => a::$e3::BulletFont(v),
            }),
            $f4: p.paragraph_properties_choice4.map(|v| match v {
                a::ParagraphPropertiesChoice4::NoBullet => a::$e4::NoBullet,
                a::ParagraphPropertiesChoice4::AutoNumberedBullet(v) => {
                    a::$e4::AutoNumberedBullet(v)
                }
                a::ParagraphPropertiesChoice4::CharacterBullet(v) => a::$e4::CharacterBullet(v),
                a::ParagraphPropertiesChoice4::PictureBullet(v) => a::$e4::PictureBullet(v),
            }),
        })
    }};
}
pub(super) fn list_style(block: &TextBlock, rels: &Relationships) -> a::ListStyle {
    let mut style = a::ListStyle::default();
    if block.role != "list" || block.paragraphs.is_empty() {
        return style;
    }
    for level in 0..9 {
        let source = block
            .paragraphs
            .iter()
            .find(|p| p.level == level && p.bullet.is_some())
            .unwrap_or(&block.paragraphs[0]);
        let mut p = source.clone();
        p.level = level;
        // A continued nested item can be the first paragraph in this box.
        // Synthesized parent-level defaults cannot have negative margins.
        p.margin_left =
            (p.margin_left + 18. * (f64::from(level) - f64::from(source.level))).max(0.);
        if let Some(Bullet::Number { start, .. }) = &mut p.bullet {
            *start = None;
        }
        match level {
            0 => {
                style.level1_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level1ParagraphProperties,
                    level1_paragraph_properties_choice1,
                    Level1ParagraphPropertiesChoice,
                    level1_paragraph_properties_choice2,
                    Level1ParagraphPropertiesChoice2,
                    level1_paragraph_properties_choice3,
                    Level1ParagraphPropertiesChoice3,
                    level1_paragraph_properties_choice4,
                    Level1ParagraphPropertiesChoice4
                ))
            }
            1 => {
                style.level2_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level2ParagraphProperties,
                    level2_paragraph_properties_choice1,
                    Level2ParagraphPropertiesChoice,
                    level2_paragraph_properties_choice2,
                    Level2ParagraphPropertiesChoice2,
                    level2_paragraph_properties_choice3,
                    Level2ParagraphPropertiesChoice3,
                    level2_paragraph_properties_choice4,
                    Level2ParagraphPropertiesChoice4
                ))
            }
            2 => {
                style.level3_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level3ParagraphProperties,
                    level3_paragraph_properties_choice1,
                    Level3ParagraphPropertiesChoice,
                    level3_paragraph_properties_choice2,
                    Level3ParagraphPropertiesChoice2,
                    level3_paragraph_properties_choice3,
                    Level3ParagraphPropertiesChoice3,
                    level3_paragraph_properties_choice4,
                    Level3ParagraphPropertiesChoice4
                ))
            }
            3 => {
                style.level4_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level4ParagraphProperties,
                    level4_paragraph_properties_choice1,
                    Level4ParagraphPropertiesChoice,
                    level4_paragraph_properties_choice2,
                    Level4ParagraphPropertiesChoice2,
                    level4_paragraph_properties_choice3,
                    Level4ParagraphPropertiesChoice3,
                    level4_paragraph_properties_choice4,
                    Level4ParagraphPropertiesChoice4
                ))
            }
            4 => {
                style.level5_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level5ParagraphProperties,
                    level5_paragraph_properties_choice1,
                    Level5ParagraphPropertiesChoice,
                    level5_paragraph_properties_choice2,
                    Level5ParagraphPropertiesChoice2,
                    level5_paragraph_properties_choice3,
                    Level5ParagraphPropertiesChoice3,
                    level5_paragraph_properties_choice4,
                    Level5ParagraphPropertiesChoice4
                ))
            }
            5 => {
                style.level6_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level6ParagraphProperties,
                    level6_paragraph_properties_choice1,
                    Level6ParagraphPropertiesChoice,
                    level6_paragraph_properties_choice2,
                    Level6ParagraphPropertiesChoice2,
                    level6_paragraph_properties_choice3,
                    Level6ParagraphPropertiesChoice3,
                    level6_paragraph_properties_choice4,
                    Level6ParagraphPropertiesChoice4
                ))
            }
            6 => {
                style.level7_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level7ParagraphProperties,
                    level7_paragraph_properties_choice1,
                    Level7ParagraphPropertiesChoice,
                    level7_paragraph_properties_choice2,
                    Level7ParagraphPropertiesChoice2,
                    level7_paragraph_properties_choice3,
                    Level7ParagraphPropertiesChoice3,
                    level7_paragraph_properties_choice4,
                    Level7ParagraphPropertiesChoice4
                ))
            }
            7 => {
                style.level8_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level8ParagraphProperties,
                    level8_paragraph_properties_choice1,
                    Level8ParagraphPropertiesChoice,
                    level8_paragraph_properties_choice2,
                    Level8ParagraphPropertiesChoice2,
                    level8_paragraph_properties_choice3,
                    Level8ParagraphPropertiesChoice3,
                    level8_paragraph_properties_choice4,
                    Level8ParagraphPropertiesChoice4
                ))
            }
            8 => {
                style.level9_paragraph_properties = Some(list_level!(
                    &p,
                    rels,
                    Level9ParagraphProperties,
                    level9_paragraph_properties_choice1,
                    Level9ParagraphPropertiesChoice,
                    level9_paragraph_properties_choice2,
                    Level9ParagraphPropertiesChoice2,
                    level9_paragraph_properties_choice3,
                    Level9ParagraphPropertiesChoice3,
                    level9_paragraph_properties_choice4,
                    Level9ParagraphPropertiesChoice4
                ))
            }
            _ => unreachable!(),
        }
    }
    style
}
