# <img src="assets/logo.svg" alt="Typptx" width="100%">

Typptx is a command-line tool that converts between Typst and PowerPoint while keeping content editable.

## Installation

### From crates.io

Requires Rust 1.93+ and a C++17 compiler (MSVC on Windows). HarfBuzz is bundled in the crate.

```sh
cargo install typptx --locked
```

### From prebuilt binaries

Download from [Releases](https://github.com/rice8y/typptx/releases) and add the executable to your `PATH`.

- macOS: Apple Silicon / Intel
- Linux: x86_64, glibc 2.35+
- Windows: x86_64

### From source

```sh
git clone https://github.com/rice8y/typptx.git
cd typptx
cargo install --path . --locked
```

## Usage

```sh
typptx slides.typ -o slides.pptx
# Reverse conversion (Touying by default)
typptx slides.pptx -o imported.typ
```

| Option | Description |
| --- | --- |
| `--math-format office\|svg` | Editable Office Math (default) or SVG equations |
| `--animations native\|slides` | Click animations (default) or separate static slides for each overlay |
| `--image-dpi DPI` | Limit embedded image resolution |
| `--root PATH` | Typst project root |
| `--font-path PATH` | Additional font directory |
| `--input KEY=VALUE` | Typst `sys.inputs` value |
| `--report PATH` | JSON diagnostics |
| `--strict` | Fail on any diagnostic |
| `--allow-image-fallback` | Export only unsupported content as images and report each fallback |
| `--typst-format touying\|plain` | PPTX input: Touying custom theme (default) or package-free Typst |
| `--typst-layout reflow\|fixed` | PPTX input: reconstruct flow layout (default) or retain source coordinates |
| `--skip-unsupported` | PPTX input: explicitly permit omissions reported in diagnostics |

See `typptx --help` for all options.

### PowerPoint to Typst

Importing `slides.pptx` creates:

```text
slides.typ
theme/
  theme.typ
  typography.typ
  layouts.typ
assets/         # images and fonts, when needed
```

Edit `theme/typography.typ` to change fonts, sizes, and spacing.

Text reflows by default; diagrams and ambiguous layouts retain their coordinates. Use `--typst-layout fixed` to preserve source positions throughout.

The default output uses **Touying 0.8.0**. Use `--typst-format plain` for package-free Typst without a separate theme. Load extracted fonts with `--font-path assets/fonts` when compiling.

### Imported charts

Imported charts retain their native chart XML, data caches, embedded workbook, theme, and related assets. Converting the generated Typst back to PowerPoint writes a native chart with its original settings, including 3D view parameters.

The generated `assets/chart-*.json` files contain the chart IR. Existing values, category names, and series titles can be edited in `data[].values.points`; numeric blanks use `null`. Export updates the chart caches and corresponding cells in an embedded `.xlsx` workbook. Keep data identities, formulas, and workbook-bound range lengths unchanged. Formula cells and external workbook links cannot be overwritten through this interface, and spreadsheet formulas are not recalculated.

Typst displays a generated vector preview. After editing the JSON, export to PPTX and reimport to regenerate that preview; editing preview shapes does not change the native chart data. The metadata and JSON files must stay with the generated Typst source for native round trips.

3D previews use the specified rotation, field of view, right-angle axes, height, and depth ratios. Camera fitting, lighting, smooth-curve interpolation, and automatic layout are approximations. Geographic map charts remain unsupported.

### Themes and slide masters

Repeated backgrounds and decorations become shared PowerPoint slide masters, editable under **View → Slide Master**.

## Limitations

- Typst input pages must have the same dimensions. Fonts that are not embedded must be installed locally.
- Layout, typography, and editing structure may differ from the source. Reflow can exceed the slide bounds.
- Unsupported content stops conversion by default. Use `--report` for details, `--allow-image-fallback` for image fallback on export, or `--skip-unsupported` for omissions on import.

## License

This project is distributed under the MIT License. See [LICENSE](https://github.com/rice8y/typptx/blob/main/LICENSE) for details.
