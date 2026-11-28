// Shared masters from ordinary Typst page settings, without a slide package.
#set text(font: "Libertinus Serif", size: 12pt)
#set page(
  width: 400pt, height: 240pt, margin: 30pt,
  header: [Shared header #h(1fr) #context counter(page).display()],
  footer: link("https://example.org/footer")[Shared footer],
  background: place(top + left,
    rect(width: 400pt, height: 12pt, fill: rgb("#153e5c"), stroke: none)),
  foreground: place(top + left, dx: 30pt, dy: 30pt,
    rect(width: 170pt, height: 40pt, fill: rgb("#e65544"), stroke: none)),
)

= First title
Repeated body stays editable on each slide.
#pagebreak()
= Second title
Repeated body stays editable on each slide.
#pagebreak()
#set page(fill: rgb("#edf4fa"))
= Third title
Repeated body stays editable on each slide.
#pagebreak()
= Fourth title
Repeated body stays editable on each slide.
