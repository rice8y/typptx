#import "@preview/touying:0.8.0": *
#import themes.simple: *
#show: simple-theme.with()

== Horizontal alternatives

#align(center, alternatives-cases(("1", "2", "3"), case => {
  let words = ("chlorophyll", "carotene", "anthocyanin")
  stack(dir: ltr, spacing: 1.2em, ..words.enumerate().map(((i, word)) => {
    if i == case { strong(word) } else { text(fill: gray, word) }
  }))
}))
