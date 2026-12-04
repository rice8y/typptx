//! Adapt source glyph advances to editable PowerPoint runs.
use super::{Paragraph, Run, centipt, emu};
use crate::ir::TextAdvance;

const OFFICE_ADVANCE_STEPS_PER_POINT: f64 = 8.;
const SPACING_UNITS_PER_POINT: f64 = 100.;
const EMU_PER_POINT: f64 = 12700.;

/// Office rounds nominal advances to 1/8pt; DrawingML spacing uses 1/100pt.
/// Compensate the cumulative difference without splitting complex clusters.
pub(in crate::pptx) fn table_paragraph(paragraph: &Paragraph, available_width: f64) -> Paragraph {
    adapt_advances(paragraph, Some(available_width))
}

pub(super) fn safe_advances(run: &Run) -> bool {
    run.math.is_none()
        && run.style.baseline == 0.
        && !run.style.rtl
        && !run.advances.is_empty()
        && run
            .text
            .chars()
            .eq(run.advances.iter().map(|advance| advance.character))
}

struct LineMetrics {
    source_width: f64,
    office_width: f64,
    fully_measured: bool,
    last_adjustable_run: Option<usize>,
    trailing_tracking: f64,
}

impl LineMetrics {
    fn new() -> Self {
        Self {
            source_width: 0.,
            office_width: 0.,
            fully_measured: true,
            last_adjustable_run: None,
            trailing_tracking: 0.,
        }
    }

    fn skip_unmeasured_span(&mut self) {
        self.fully_measured = false;
        self.source_width = 0.;
        self.office_width = 0.;
    }

    fn spacing_for(&mut self, advance: &TextAdvance, font_size: f64) -> f64 {
        let font_size_centipoints = centipt(font_size) as f64;
        let nominal_width = (advance.nominal * font_size_centipoints / SPACING_UNITS_PER_POINT
            * OFFICE_ADVANCE_STEPS_PER_POINT)
            .round()
            / OFFICE_ADVANCE_STEPS_PER_POINT;
        self.source_width += advance.shaped * font_size;
        let correction = self.source_width - self.office_width - nominal_width;
        let spacing = (correction * SPACING_UNITS_PER_POINT).round() / SPACING_UNITS_PER_POINT;
        self.office_width += nominal_width + spacing;
        spacing
    }

    fn fit_soft_line(
        &self,
        paragraph: &Paragraph,
        line_index: usize,
        available_width: Option<f64>,
        runs: &mut [Run],
    ) {
        // Unknown native metrics prevent line fitting, but known spans can
        // still receive advance compensation before and after that span.
        if !self.fully_measured || !paragraph.lines.is_empty() {
            return;
        }
        let (Some(available_width), Some(last_run)) = (available_width, self.last_adjustable_run)
        else {
            return;
        };
        let first_line_indent = if line_index == 0 {
            paragraph.indent.max(0.)
        } else {
            0.
        };
        let margins = (emu(paragraph.margin_left)
            + emu(paragraph.margin_right)
            + emu(first_line_indent)) as f64
            / EMU_PER_POINT;
        let line_width = available_width - margins;
        // Typst excludes trailing tracking when it fits a line. Preserve its
        // glyph origins and soft wrap by adjusting only the final advance.
        let source_fits =
            self.source_width <= line_width + self.trailing_tracking + 2. / EMU_PER_POINT;
        if !source_fits {
            return;
        }
        let office_budget = ((line_width + 1e-9) * OFFICE_ADVANCE_STEPS_PER_POINT).floor()
            / OFFICE_ADVANCE_STEPS_PER_POINT;
        if self.office_width > office_budget {
            let excess = self.office_width - office_budget;
            runs[last_run].style.letter_spacing -=
                (excess * SPACING_UNITS_PER_POINT - 1e-9).ceil() / SPACING_UNITS_PER_POINT;
        }
    }
}

pub(super) fn adapt_advances(paragraph: &Paragraph, available_width: Option<f64>) -> Paragraph {
    let mut output = paragraph.clone();
    if paragraph.rtl {
        return output;
    }
    output.runs.clear();

    for line_runs in paragraph
        .runs
        .chunk_by(|left, right| left.source_line == right.source_line)
    {
        let mut metrics = LineMetrics::new();
        let mut character_index = 0;
        let last_visible_character = line_runs
            .iter()
            .flat_map(|run| run.text.chars())
            .enumerate()
            .filter(|(_, character)| !character.is_whitespace())
            .map(|(index, _)| index)
            .last();

        for run in line_runs {
            let needs_compensation =
                safe_advances(run) && (available_width.is_some() || run.style.letter_spacing != 0.);
            if !needs_compensation {
                character_index += run.text.chars().count();
                output.runs.push(run.clone());
                // Hard breaks have no width; opaque clusters, equations, and
                // script runs use native metrics that we cannot predict.
                if run.math.is_some() || run.text.chars().any(|character| character != '\n') {
                    metrics.skip_unmeasured_span();
                }
                continue;
            }
            let mut glyph_template = run.clone();
            glyph_template.text.clear();
            glyph_template.advances.clear();
            glyph_template.source_width = None;
            glyph_template.style.kerning = false; // Already in the shaped advances.
            for advance in &run.advances {
                let is_trimmed_space = advance.character.is_whitespace()
                    && advance.shaped.abs() < 1e-9
                    && last_visible_character.is_none_or(|last| character_index > last);
                character_index += 1;
                let mut glyph_run = glyph_template.clone();
                glyph_run.text = advance.character.to_string();
                if is_trimmed_space {
                    // Retain an editable space's native width, but omit its
                    // trimmed advance from the measured line budget.
                    glyph_run.style = run.style.clone();
                    output.runs.push(glyph_run);
                    continue;
                }
                glyph_run.style.letter_spacing = metrics.spacing_for(advance, run.style.size);
                output.runs.push(glyph_run);
                metrics.last_adjustable_run = Some(output.runs.len() - 1);
                metrics.trailing_tracking = run.style.letter_spacing.max(0.);
            }
        }
        metrics.fit_soft_line(
            paragraph,
            line_runs[0].source_line,
            available_width,
            &mut output.runs,
        );
    }
    output.runs = merge_adjacent_runs(output.runs);
    output
}

fn merge_adjacent_runs(runs: Vec<Run>) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::new();
    for run in runs {
        if let Some(previous) = merged
            .last_mut()
            .filter(|previous| can_merge(previous, &run))
        {
            previous.text.push_str(&run.text);
            previous.source_width = previous
                .source_width
                .zip(run.source_width)
                .map(|(left, right)| left + right);
        } else {
            merged.push(run);
        }
    }
    merged
}

fn can_merge(left: &Run, right: &Run) -> bool {
    left.style == right.style
        && left.hyperlink == right.hyperlink
        && left.math.is_none()
        && right.math.is_none()
        && left.source_line == right.source_line
        && left.advances.is_empty()
        && right.advances.is_empty()
}
