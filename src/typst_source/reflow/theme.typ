// Flowing content uses Typst's paragraph layout. These settings are shared by all slides.
// Set pptx-margin to a length/dictionary to replace the inferred content margins.
#let pptx-margin = auto
#let pptx-leading = 0.65em
#let pptx-par-spacing = 0.8em
#let pptx-block-gap = 0.9em
#let pptx-column-gap = 1.5em
// Keep source cell padding relative to table type; a length/dictionary overrides it.
#let pptx-cell-inset = auto
#let pptx-check-overflow = true

#let pptx-prose(role: "body", fill: pptx-ink, weight: "regular", stretch: 100%, lang: "en", body) = {
  set text(
    font: if role == "title" { pptx-title-font } else if role == "table" { pptx-table-font } else { pptx-font },
    size: if role == "title" { pptx-title-size } else if role == "table" { pptx-table-size } else { pptx-body-size },
    fill: fill, weight: weight, stretch: stretch, lang: lang, top-edge: "cap-height", bottom-edge: "baseline",
  )
  set par(leading: pptx-leading, spacing: pptx-par-spacing, linebreaks: "optimized")
  set list(indent: 0em, body-indent: 0.55em, spacing: pptx-par-spacing)
  set enum(indent: 0em, body-indent: 0.55em, spacing: pptx-par-spacing)
  set block(above: 0pt, below: 0pt)
  if role == "title" {
    set heading(numbering: none, outlined: false)
    show heading: it => text(size: pptx-title-size, weight: weight, it.body)
    heading(level: 1, body)
  } else {
    body
  }
}

#let pptx-stack(..items) = stack(dir: ttb, spacing: pptx-block-gap, ..items.pos())
#let pptx-columns(widths: (1fr, 1fr), ..items) = grid(
  columns: widths, column-gutter: pptx-column-gap, align: top + left, ..items.pos(),
)

// A figure retains its internal coordinates and scales down as a single unit.
#let pptx-canvas(width: 1pt, height: 1pt, body) = layout(size => {
  let factor = calc.min(1.0, size.width / width)
  block(width: width * factor, height: height * factor, breakable: false)[
    #place(top + left)[#scale(x: factor * 100%, y: factor * 100%, origin: top + left, reflow: false)[
      #block(width: width, height: height, breakable: false, body)
    ]]
  ]
})

#let pptx-flow(width: 1pt, height: 1pt, inset: 0pt, body) = {
  set text(font: pptx-font, size: pptx-body-size, fill: pptx-ink)
  set par(leading: pptx-leading, spacing: pptx-par-spacing)
  set block(above: 0pt, below: 0pt)
  block(width: width, height: height, inset: if pptx-margin == auto { inset } else { pptx-margin }, breakable: false)[
    #layout(size => {
      let content = block(width: size.width, breakable: false, body)
      let measured = measure(content)
      // Wait for the first layout pass so the error identifies the edited slide.
      if pptx-check-overflow and counter("typptx-slide").final().first() > 0 {
        assert(measured.height <= size.height + 0.5pt,
          message: "Slide " + str(counter("typptx-slide").get().first() + 1) + " exceeds its content area after reflow. Split the content or adjust the shared theme; text is not automatically shrunk.")
      }
      content
    })
  ]
}
