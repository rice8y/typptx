use anyhow::{Context, Result, ensure};
use clap::Parser;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use typptx::{compiler::world::CompilerWorld, lower, pptx, typst_source};

#[derive(Parser)]
#[command(
    version,
    about = "Convert between Typst and structurally editable PowerPoint"
)]
struct Args {
    /// Typst source or PPTX file. The extension selects the conversion direction.
    input: PathBuf,
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Typst project root (defaults to the input's directory).
    #[arg(long)]
    root: Option<PathBuf>,
    /// Additional font directories, in priority order.
    #[arg(long)]
    font_path: Vec<PathBuf>,
    /// Set a Typst sys.inputs value (KEY=VALUE).
    #[arg(long="input",value_parser=parse_input)]
    inputs: Vec<(String, String)>,
    /// Write the intermediate representation as JSON for inspection.
    #[arg(long)]
    dump_ir: Option<PathBuf>,
    /// Write a JSON conversion report.
    #[arg(long)]
    report: Option<PathBuf>,
    /// Require a report without diagnostics (native export is already the default).
    #[arg(long)]
    strict: bool,
    /// Explicitly permit SVG/PNG fallback for unsupported blocks (loses editability).
    #[arg(long, conflicts_with = "strict")]
    allow_image_fallback: bool,
    /// For PPTX input, explicitly omit unsupported objects listed in the report.
    #[arg(long, conflicts_with = "strict")]
    skip_unsupported: bool,
    /// Typst output format for PPTX input (default: touying).
    #[arg(long, value_enum)]
    typst_format: Option<typst_source::SlidePackage>,
    /// PPTX input: reflow editable content (default), or retain fixed coordinates.
    #[arg(long, value_enum)]
    typst_layout: Option<typst_source::LayoutMode>,
    /// For PPTX input, also compile the generated Typst source to a PDF alongside it.
    #[arg(long)]
    compile: bool,
    /// Limit raster image resolution (no upscaling) and set PNG preview/fallback DPI.
    #[arg(long, value_name = "DPI", value_parser = clap::value_parser!(u32).range(1..))]
    image_dpi: Option<u32>,
    /// Export equations as editable Office Math or as Typst-rendered SVG pictures.
    #[arg(long, value_enum, default_value_t = lower::MathFormat::Office)]
    math_format: lower::MathFormat,
    /// Native click animations or a separate static slide for each overlay.
    #[arg(long, value_enum, default_value_t = lower::AnimationFormat::Native)]
    animations: lower::AnimationFormat,
    /// Export the original Typst pages as PNGs for visual comparison.
    #[arg(long)]
    reference_dir: Option<PathBuf>,
}

fn parse_input(value: &str) -> std::result::Result<(String, String), String> {
    value
        .split_once('=')
        .filter(|(key, _)| !key.is_empty())
        .map(|(k, v)| (k.into(), v.into()))
        .ok_or_else(|| "expected KEY=VALUE".into())
}

fn main() -> Result<()> {
    let args = Args::parse();
    if args
        .input
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pptx"))
    {
        return import_pptx(args);
    }
    ensure!(
        !args.skip_unsupported,
        "--skip-unsupported is only available for PPTX input"
    );
    ensure!(
        args.typst_format.is_none(),
        "--typst-format is only available for PPTX input"
    );
    ensure!(
        args.typst_layout.is_none(),
        "--typst-layout is only available for PPTX input"
    );
    ensure!(!args.compile, "--compile is only available for PPTX input");
    let output = args
        .output
        .unwrap_or_else(|| args.input.with_extension("pptx"));
    let mut destinations = vec![output.clone()];
    destinations.extend(args.report.iter().chain(args.dump_ir.iter()).cloned());
    validate_destinations(&args.input, &destinations)?;
    let world = CompilerWorld::new(
        &args.input,
        args.root.as_deref(),
        &args.font_path,
        &args.inputs,
    )?;
    let (document, warnings) = world.compile()?;
    for warning in &warnings {
        eprintln!("Typst warning: {warning}");
    }
    let mut presentation = lower::convert_with_options(
        &document,
        &lower::Options {
            allow_image_fallback: args.allow_image_fallback,
            image_dpi: args.image_dpi,
            math_format: args.math_format,
            animations: args.animations,
        },
    )?;
    world.locate_diagnostics(&mut presentation);
    if let Some(dir) = &args.reference_dir {
        destinations
            .extend((0..document.pages().len()).map(|i| dir.join(format!("page-{}.png", i + 1))));
        validate_destinations(&args.input, &destinations)?;
    }
    for d in &presentation.diagnostics {
        let position = d
            .source
            .as_ref()
            .map(|s| format!("{}:{}:{}: ", s.file, s.line, s.column))
            .unwrap_or_default();
        eprintln!(
            "{position}page {} [{}] {}: {}",
            d.page,
            d.code,
            d.element.as_deref().unwrap_or(&d.source_id),
            d.message
        );
    }
    if let Some(path) = args.report {
        save(
            &path,
            &serde_json::to_vec_pretty(&presentation.diagnostics)?,
        )?;
    }
    if let Some(path) = args.dump_ir {
        save(&path, &serde_json::to_vec_pretty(&presentation)?)?;
    }
    ensure!(
        !args.strict || presentation.diagnostics.is_empty(),
        "strict conversion stopped: {} diagnostics; no PPTX was written",
        presentation.diagnostics.len()
    );
    let bytes = pptx::write(&presentation)?;
    save(&output, &bytes)?;
    if let Some(dir) = args.reference_dir {
        std::fs::create_dir_all(&dir)?;
        for (idx, page) in document.pages().iter().enumerate() {
            save(
                &dir.join(format!("page-{}.png", idx + 1)),
                &typst_render::render(page, &Default::default()).encode_png()?,
            )?;
        }
    }
    use typptx::ir::Element;
    let (mut text, mut tables, mut charts, mut shapes, mut pictures, mut fallbacks, mut svg_math) =
        (0, 0, 0, 0, 0, 0, 0);
    for element in presentation
        .slides
        .iter()
        .flat_map(|s| s.elements.iter().flat_map(Element::walk_native))
    {
        match element {
            Element::Linked { .. } | Element::Group(_) => {}
            Element::Text(_) => text += 1,
            Element::Table(_) => tables += 1,
            Element::Chart(_) => charts += 1,
            Element::Shape(_) => shapes += 1,
            Element::Picture { .. } => pictures += 1,
            Element::Drawing { .. } => fallbacks += 1,
            Element::MathSvg { .. } => svg_math += 1,
        }
    }
    eprintln!(
        "Wrote {} ({} slides; {text} text boxes, {tables} tables, {charts} charts, {shapes} shapes, {pictures} original pictures, {svg_math} SVG equations, {fallbacks} image fallbacks)",
        output.display(),
        presentation.slides.len()
    );
    Ok(())
}

fn import_pptx(args: Args) -> Result<()> {
    ensure!(
        args.compile
            || (args.root.is_none() && args.font_path.is_empty() && args.inputs.is_empty()),
        "--root, --font-path, and --input require --compile for PPTX input"
    );
    ensure!(
        !args.allow_image_fallback
            && args.image_dpi.is_none()
            && args.reference_dir.is_none()
            && args.math_format == lower::MathFormat::Office
            && args.animations == lower::AnimationFormat::Native,
        "--allow-image-fallback, --image-dpi, --reference-dir, --math-format svg, and --animations slides apply only to Typst input"
    );
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| args.input.with_extension("typ"));
    let pdf_output = args.compile.then(|| output.with_extension("pdf"));
    let mut destinations = vec![output.clone()];
    if let Some(pdf) = &pdf_output {
        ensure!(
            !output
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")),
            "-o names the Typst source; --compile creates the corresponding .pdf"
        );
        destinations.push(pdf.clone());
    }
    destinations.extend(args.report.iter().chain(args.dump_ir.iter()).cloned());
    validate_destinations(&args.input, &destinations)?;
    let bytes = std::fs::read(&args.input)
        .with_context(|| format!("cannot read {}", args.input.display()))?;
    let presentation = pptx::read(&bytes)?;
    for d in &presentation.diagnostics {
        eprintln!(
            "slide {} [{}] {}: {}",
            d.page, d.code, d.source_id, d.message
        );
    }
    let strict_failure = args.strict && !presentation.diagnostics.is_empty();
    let unsupported = !args.skip_unsupported
        && presentation
            .diagnostics
            .iter()
            .any(|d| d.code.starts_with("unsupported_"));
    if strict_failure || unsupported {
        save_import_reports(&args, &presentation)?;
        ensure!(
            !strict_failure,
            "strict conversion stopped: {} diagnostics; no Typst was written",
            presentation.diagnostics.len()
        );
        anyhow::bail!(
            "PPTX contains unsupported objects; see --report, or explicitly omit them with --skip-unsupported; no Typst was written"
        );
    }
    let bundle = typst_source::write_with_options(
        &presentation,
        "assets",
        &typst_source::Options {
            slide_package: args.typst_format.unwrap_or_default(),
            layout: args.typst_layout.unwrap_or_default(),
        },
    )?;
    let parent = output.parent().unwrap_or(Path::new("."));
    let assets: Vec<_> = bundle.assets.iter().map(|a| parent.join(&a.path)).collect();
    destinations.extend(assets.iter().cloned());
    validate_destinations(&args.input, &destinations)?;
    save_import_reports(&args, &presentation)?;
    for (asset, path) in bundle.assets.iter().zip(assets) {
        save(&path, &asset.bytes)?;
    }
    save(&output, bundle.source.as_bytes())?;
    eprintln!(
        "Wrote {} ({} slides; {} supporting files)",
        output.display(),
        presentation.slides.len(),
        bundle.assets.len()
    );
    if let Some(pdf) = pdf_output {
        let mut font_paths = args.font_path;
        if !presentation.fonts.is_empty() {
            font_paths.push(parent.join("assets/fonts"));
        }
        if let Some(cache) = office_font_cache() {
            for path in cloud_font_dirs(&cache) {
                if !font_paths.contains(&path) {
                    font_paths.push(path);
                }
            }
        }
        let (bytes, warnings) =
            CompilerWorld::compile_pdf(&output, args.root.as_deref(), &font_paths, &args.inputs)
                .with_context(|| format!("cannot compile {} to PDF", output.display()))?;
        for warning in warnings {
            eprintln!("Typst warning: {warning}");
        }
        save(&pdf, &bytes)?;
        eprintln!("Wrote {}", pdf.display());
    }
    Ok(())
}

fn office_font_cache() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(std::env::home_dir()?.join("Library/Group Containers/UBF8T346G9.Office/FontCache"))
    } else if cfg!(windows) {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        local
            .is_absolute()
            .then(|| local.join("Microsoft/FontCache"))
    } else {
        None
    }
}

fn cloud_font_dirs(cache: &Path) -> Vec<PathBuf> {
    let Ok(entries) = cache.read_dir() else {
        return Vec::new();
    };
    let mut versions = Vec::new();
    for entry in entries.flatten() {
        if let Some(version) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.parse::<u32>().ok())
        {
            let fonts = entry.path().join("CloudFonts");
            if fonts.is_dir() {
                versions.push((version, fonts));
            }
        }
    }
    versions.sort_unstable_by(|a, b| b.cmp(a));
    versions.into_iter().map(|(_, path)| path).collect()
}

fn save_import_reports(args: &Args, presentation: &typptx::ir::Presentation) -> Result<()> {
    if let Some(path) = &args.report {
        save(path, &serde_json::to_vec_pretty(&presentation.diagnostics)?)?;
    }
    if let Some(path) = &args.dump_ir {
        save(path, &serde_json::to_vec_pretty(presentation)?)?;
    }
    Ok(())
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    pending.write_all(bytes)?;
    pending.as_file().sync_all()?;
    pending
        .persist(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

fn validate_destinations(input: &Path, destinations: &[PathBuf]) -> Result<()> {
    let input = input.canonicalize()?;
    let mut seen = std::collections::HashSet::<PathBuf>::new();
    for path in destinations {
        let resolved = resolved_path(path)?;
        ensure!(
            resolved != input,
            "output must not overwrite the input source: {}",
            path.display()
        );
        ensure!(
            !resolved.starts_with(&input) && !resolved.is_dir(),
            "output needs a file path with directory parents: {}",
            path.display()
        );
        ensure!(
            seen.iter()
                .all(|other| !resolved.starts_with(other) && !other.starts_with(&resolved)),
            "output paths must be distinct, non-nested files: {}",
            path.display()
        );
        seen.insert(resolved);
    }
    Ok(())
}

fn resolved_path(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    if absolute.exists() {
        return Ok(absolute.canonicalize()?);
    }
    let parent = absolute.parent().context("output needs a filename")?;
    let name = absolute.file_name().context("output needs a filename")?;
    Ok(resolved_path(parent)?.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_only_cloud_font_directories_in_descending_version_order() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("FontCache");
        assert!(cloud_font_dirs(&cache).is_empty());

        for path in [
            "4/CloudFonts",
            "10/CloudFonts",
            "11/PreviewFont",
            "other/CloudFonts",
        ] {
            std::fs::create_dir_all(cache.join(path)).unwrap();
        }
        assert_eq!(
            cloud_font_dirs(&cache),
            [cache.join("10/CloudFonts"), cache.join("4/CloudFonts")]
        );
    }
}
