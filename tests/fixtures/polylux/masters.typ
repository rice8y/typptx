#import "@preview/polylux:0.4.0": *
#import "@preview/metropolis-polylux:0.1.0" as metropolis
#show: metropolis.setup.with(
  footer: link("https://example.org/shared")[Shared footer],
  text-font: "Libertinus Serif", math-font: "New Computer Modern Math",
  code-font: "DejaVu Sans Mono",
)

#slide[
  #set page(header: none, footer: none)
  Metropolis master demo
]

#slide[
  = First title
  Repeated body stays editable on each slide.
  #uncover(2)[Second click stays on this slide.]
]
#slide[
  = Second title
  Repeated body stays editable on each slide.
]
#slide[
  #show: metropolis.focus
  Focus message
]
#slide[
  = Third title
  Repeated body stays editable on each slide.
]
