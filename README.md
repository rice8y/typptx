# <img src="assets/logo.svg" alt="Typptx" width="100%">

Typptx is a command-line tool that converts between Typst documents (`.typ`) and PowerPoint presentations (`.pptx`) while keeping content editable.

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
# Generate imported.typ and imported.pdf together
typptx slides.pptx -o imported.typ --compile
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
| `--compile` | PPTX input: also compile the generated Typst source to a PDF with the same basename |
| `--skip-unsupported` | PPTX input: explicitly permit omissions reported in diagnostics |

See `typptx --help` for all options.

### PPTX to Typst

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

The default output uses **Touying 0.8.0**. Use `--typst-format plain` for package-free Typst without a separate theme.

`--compile` uses the built-in Typst compiler and loads fonts extracted from the presentation. Use `--font-path PATH` to include additional fonts. If compilation fails, the generated source is available to edit. When compiling separately with the Typst CLI, pass `--font-path assets/fonts` to load extracted fonts.

### Themes and slide masters

Repeated backgrounds and decorations become shared slide masters. In PowerPoint, choose **View → Slide Master** to edit them.

## Limitations

- Typst input pages must have the same dimensions. Fonts that are not embedded must be installed locally.
- Layout, typography, and editing structure may differ from the source. Reflow can exceed the slide bounds.
- Unsupported content stops conversion by default. Use `--report` for details, `--allow-image-fallback` for image fallback on export, or `--skip-unsupported` for omissions on import.

## License

This project is distributed under the MIT License. See [LICENSE](https://github.com/rice8y/typptx/blob/main/LICENSE) for details.
