# <img src="assets/logo.svg" alt="Typptx" width="100%">

Typptx is a command-line tool that converts between Typst and PowerPoint with editable text, lists, tables, equations, and vector shapes.

- Native click animations for Touying and Polylux overlays
- Shared slide masters and generated Touying themes
- SVG and PDF images with vector graphics preserved
- Hyperlinks, speaker notes, and embedded fonts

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

SmartArt with a saved drawing is imported as editable shapes, text, and lists. The importer uses the saved geometry and resolves text font references from the diagram's data model, layout, and quick style, following [MS-ODRAWXML](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-odrawxml/c36c1152-3aec-45e5-8f16-936da2678e5d).

Picture brightness and contrast (`lum`) are applied to raster image assets while preserving transparency. Neutral settings preserve the original media bytes. Nonzero corrections on vector images remain unsupported, and the original correction settings are not retained for editing.

Annotations attached to charts (`userShapes`) are imported as editable text, shapes, and pictures above the chart, with their relative or absolute anchor sizes and drawing order preserved. They become separate slide objects, so resizing a chart after conversion does not automatically resize its annotations.

Bubble charts with cached X, Y, and size values are imported as editable circles and labels. Area- and diameter-based sizing, bubble scale, negative sizes, point formatting, and X/Y error bars are supported. Bubbles are clipped to the plot area; 3D shading is approximated with flat circles and reported in diagnostics.

Stock charts are imported as editable high/low lines, candlestick bodies, markers, and labels. Body spacing and formatting, missing values, reversed axes, calendar date spacing, and combinations with volume columns are supported. Smoothed series curves and picture markers remain unsupported and are reported in diagnostics; other chart marks are retained.

The default output uses **Touying 0.8.0**. Use `--typst-format plain` for package-free Typst without a separate theme. Load extracted fonts with `--font-path assets/fonts` when compiling.

### Themes and slide masters

Repeated backgrounds and decorations become shared PowerPoint slide masters, editable under **View → Slide Master**.

## Limitations

- Typst input pages must have the same dimensions. Fonts that are not embedded must be installed locally.
- RTL text with kerning disabled can trigger an upstream Typst/Rustybuzz crash with some fonts.
- Complex content may use separate objects or require `--allow-image-fallback` when exporting to PPTX.
- Reflow can exceed a slide's height. Split the content or adjust the theme when compilation reports overflow.
- Editable equations use Cambria Math. Matrix fences retain source dimensions with invisible sizing elements, but font variants and row spacing can still differ. After shrinking a matrix, its original minimum fence height remains until the equation is regenerated.
- Imported charts become shapes and labels. Linked workbooks are not evaluated.
- Imported SmartArt retains its last saved layout as individual objects. Its data model and automatic layout behavior are not preserved; diagrams without a saved drawing are unsupported.
- Some Office chart features, gradients, and effects, as well as warped WordArt and CJK vertical typesetting, are unsupported.
- Unsupported PPTX objects stop conversion. Use `--report` for details or `--skip-unsupported` to omit them.

## License

This project is distributed under the MIT License. See [LICENSE](https://github.com/rice8y/typptx/blob/main/LICENSE) for details.
