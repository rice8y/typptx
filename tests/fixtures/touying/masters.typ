#import "@preview/touying:0.8.0": *
#import themes.university: *
#show: university-theme.with(
  aspect-ratio: "16-9",
  footer-a: link("https://example.org/shared")[Shared footer],
  config-colors(primary: rgb("#153e5c"), secondary: rgb("#31708e")),
  config-info(
    title: [Master demo],
    author: [Presenter],
    date: datetime(year: 2026, month: 1, day: 15),
    logo: link("https://example.org/logo")[#image("../powerpoint/marker.svg", width: 20pt)],
  ),
  config-common(new-section-slide-fn: none, enable-pdfpc: false),
)
#set text(font: "Libertinus Serif")

#title-slide()

= Section

== First title
Repeated body stays editable on each slide.

#pause
Second click stays on this slide.

== Second title
Repeated body stays editable on each slide.

#focus-slide[Focus message]

#slide(config: config-page(fill: rgb("#edf4fa")))[
  Different background.
]

== Third title
Repeated body stays editable on each slide.
