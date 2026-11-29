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

The default output uses **Touying 0.8.0**. Use `--typst-format plain` for package-free Typst without a separate theme. Load extracted fonts with `--font-path assets/fonts` when compiling.

PPTX import reads EMF/WMF and TIFF pictures, text highlights and columns, capitalization and font-supported small caps, rotated text and table cells, plain WordArt, and editable embedded EOT fonts (including MTX compression). The 187 DrawingML preset geometries retain their adjustment guides and paths. Bitmap color replacement includes transparent colors.

Cached bar, line, area, scatter, pie, doughnut, radar, and combined charts become editable marks and labels. Numeric and logarithmic axes, saved axis limits, and fixed, percentage, or cached custom error bars are supported. Automatic layout may differ from Office, and linked workbooks are not evaluated.

### Themes and slide masters

Repeated Typst backgrounds and page decorations become shared PowerPoint slide masters, editable under **View → Slide Master**. This works with `set page(...)` and custom templates. Slide-specific or overlapping decorations stay on individual slides.

## Limitations

- Layout may change. All pages must have the same dimensions, and fonts that cannot be embedded must be installed locally.
- Complex lists, tables, and transformed content may use separate objects or require `--allow-image-fallback`.
- Inline graphics and changed animation states may need separate edits.
- PPTX import uses fixed coordinates and does not recover original Typst macros.
- Office chart layout, blurred shadows, and font-dependent wrapping can differ. Unsupported path-gradient fills are reported rather than replaced by a shifted gradient.
- Smoothed chart curves, trendlines, statistical error bars, 3D charts, warped WordArt, and CJK vertical typesetting remain unsupported. Rotated horizontal text is supported.
- Unsupported PPTX objects stop conversion. Use `--report` for details or `--skip-unsupported` to omit them.

## License

This project is distributed under the MIT License. See [LICENSE](https://github.com/rice8y/typptx/blob/main/LICENSE) for details.
