// Apply the source text frame's paragraph and list styles to the author's markup.
#let pptx-children(body) = if body.func() == [].func() { body.children } else { (body,) }
#let pptx-paragraphs(body) = pptx-children(body).split(parbreak()).map(parts => parts.sum(default: []))
#let pptx-item-count(body) = calc.max(1, pptx-children(body).filter(it => it.func() in (list.item, enum.item)).len())
#let pptx-style-items(body, style) = {
  for it in pptx-children(body) {
    if it.func() == enum.item { enum.item(it.at("number", default: auto), style(it.body)) }
    else if it.func() == list.item { list.item(style(it.body)) }
    else { it }
  }
}
