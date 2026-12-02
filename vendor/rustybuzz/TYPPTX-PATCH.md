# Rustybuzz RTL kerning patch

With `kern=0`, an early `continue` in `src/hb/kerning.rs` skipped restoration of RTL glyph order, causing Typst to panic. The patch restores the order after legacy kerning processing while respecting the requested kerning setting.

The override applies to source builds and release binaries. Cargo [removes patches when packaging](https://doc.rust-lang.org/cargo/commands/cargo-package.html), so crates.io installations require a published, compatible dependency containing this fix.
