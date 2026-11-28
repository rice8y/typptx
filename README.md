# <img src="assets/logo.svg" alt="Typptx" width="100%">

Typptx is a command-line tool that converts between Typst and PowerPoint with editable text, lists, tables, equations, and vector shapes.

Typptx has the following features:

- Editable text, lists, and tables
- Native click animations for Touying and Polylux overlays
- Shared Typst page decorations in editable slide masters, including custom themes
- Editable vector shapes from Typst and CeTZ drawings
- Editable Office Math or Typst-rendered SVG equations
- SVG and PDF images with vector graphics preserved
- Hyperlinks and speaker notes
- Font embedding with support for variable fonts
- PPTX import into editable Typst, with a generated Touying custom theme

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
| `--slide-package touying\|plain` | PPTX input: Touying custom theme (default) or package-free Typst |
| `--skip-unsupported` | PPTX input: explicitly permit omissions reported in diagnostics |

See `typptx --help` for all options.

### PowerPoint to Typst

The input extension selects the direction. Importing `slides.pptx` produces `slides.typ`, `slides.theme.typ`, and, when needed, `slides.assets/`. Keep these files together. The theme targets **Touying 0.8.0** and contains shared backgrounds and decorations reconstructed from the PowerPoint masters and layouts. The main file calls `pptx-slide` with the corresponding layout and contains editable text, lists, tables, equations, images, and vector paths. Repeated layouts share one theme definition.

```sh
typptx slides.pptx -o imported.typ --slide-package touying --report import-report.json
typptx imported.typ -o edited.pptx --font-path imported.assets/fonts
```

The generated source uses fixed coordinates to retain slide placement. It reconstructs the presentation's visible objects, not the original Typst macros or a source theme's package configuration. Moving objects or editing content is possible, but a large text edit may need a box-size adjustment. Only Touying currently has a package backend; `--slide-package plain` emits ordinary Typst pages without a presentation-package dependency.

Import resolves slide order, placeholder geometry and formatting, theme colors, groups, rectangular picture crops, merged table cells, Office Math, hyperlinks, and speaker notes. Appear/Disappear animations targeting whole shapes become overlay states that can be exported back to native PowerPoint clicks. Unsupported effects and transitions produce diagnostics. Embedded fonts are extracted when their format and embedding flags permit editing; compressed Office fonts require a locally installed font.

Charts, SmartArt, media, unsupported shape presets, and other unhandled objects stop the CLI by default. Use `--report` to inspect the issues; `--skip-unsupported` explicitly permits omissions. `--strict` also stops on approximation warnings. Typography, font substitution, built-in table styles absent from the file, arrowheads, shadows, and other effects can differ. A round trip preserves supported editable structure; it does not promise an identical PPTX package or pixel-identical rendering.

Library users can call `pptx::read(&bytes)` and `typst_source::write_with_options(...)`. The latter returns a source string and relative-path assets without writing to disk. Inspect the imported presentation's diagnostics before choosing whether to emit it.

### Themes and slide masters

Typst page backgrounds and repeated page decorations automatically become native PowerPoint slide masters. Extraction uses Typst's semantic header, footer, background, and foreground tags, so ordinary `set page(...)` settings and custom templates work without package-specific theme support. Slides with the same background and shared decorations use the same master, which you can edit in **View → Slide Master**.

Changing titles, slide numbers, navigation indicators, and decorations that overlap earlier slide content stay on their individual slides to preserve their content and stacking order. Simple footer labels separated by `h(1fr)` can be shared independently of the slide counter. Artwork placed in ordinary body content and more complex paragraphs that mix fixed and changing content remain on each slide. Overlay boundaries come from the animation metadata reader; repeated steps within one logical slide do not establish a shared label.

Regression tests cover plain Typst, custom templates, Touying's built-in themes, Diatypst's `normal` and `full` themes, and Polylux's Metropolis, Friendly, and Rectangles templates.

## Limitations

- Layout may differ from Typst; all pages must have the same dimensions.
- Centered or complex lists use separate text boxes without automatic renumbering. Complex table cells may also use separate objects.
- Inline graphics and highlights do not follow text edits.
- Rotated and simple horizontally reflected tables use editable text and shapes instead of table cells.
- Other table transforms and some equations require image fallback. Enable it with `--allow-image-fallback`.
- Fonts that cannot be embedded must be installed locally.
- Animations use discrete states. Changed content uses separate objects that overlap in editing and print views and must be edited independently.
- Links target slides, not individual animation steps.

## License

This project is distributed under the MIT License. See [LICENSE](https://github.com/rice8y/typptx/blob/main/LICENSE) for details.
