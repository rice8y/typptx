#import ("@preview/diatypst:" + sys.inputs.at("version", default: "0.10.1")): *
#show: slides.with(
  title: "Diatypst master demo", subtitle: "Shared subtitle",
  authors: ("Presenter",), date: "2026-01-15",
  ratio: 16/9, toc: false,
  theme: sys.inputs.at("theme", default: "normal"),
  count: sys.inputs.at("count", default: "number"),
  footer-title: "Shared footer", footer-subtitle: "Shared right footer",
)
#set text(font: "Libertinus Serif")

= Section
== First title
Repeated body stays editable on each slide.
== Second title
Repeated body stays editable on each slide.
== Third title
Repeated body stays editable on each slide.
