# `viuer`

![ci](https://github.com/atanunq/viuer/actions/workflows/ci.yml/badge.svg)

Display images in the terminal with ease.

`viuer` is a Rust library that makes it easy to show images in the terminal.
It has a straightforward interface and is configured through a single struct.
By default, `viuer` detects which graphics protocols the terminal supports and
tries them in this order:

1. Sixel graphics via the pure-Rust `icy_sixel` backend (enabled by default;
   the legacy `sixel` feature aliases `icy_sixel`)
2. [iTerm](https://iterm2.com/documentation-images.html)
3. [Kitty](https://sw.kovidgoyal.net/kitty/graphics-protocol.html)

If none are available, it falls back to Unicode sub-blocks. This renderer samples
an 8×8 grid per terminal cell, then picks a fractional block or quadrant and two
colors that best match those pixels. It needs a terminal font that displays the
Unicode Block Elements glyphs.

Set `Config::protocol` to `Some(Protocol::SubBlocks)` to force sub-blocks, or to
`Some(Protocol::Blocks)` for traditional half blocks (`▄` and `▀`). Both modes
use truecolor when enabled and the 256-color palette otherwise. Set
`Config::transparent` to leave transparent areas unpainted. Terminal glyphs
cannot represent partial opacity, so antialiased edges may look sharper than
with a graphics protocol.

For a demo of the library's usage and example screenshots, see
[`viu`](https://github.com/atanunq/viu?tab=readme-ov-file#examples).

## Usage

With the default features, only [image::DynamicImage](https://docs.rs/image/latest/image/enum.DynamicImage.html) can be printed:

```rust
use viuer::{print, Config};

let conf = Config {
    // Start from row 4 and column 20.
    x: 20,
    y: 4,
    ..Default::default()
};

let img = image::DynamicImage::ImageRgba8(image::RgbaImage::new(20, 10));
print(&img, &conf).expect("Image printing failed.");
```

And with the `print-file` feature, `viuer` can work with files, too:

```rust
use viuer::{print_from_file, Config};

let conf = Config {
    // Set dimensions.
    width: Some(80),
    height: Some(25),
    ..Default::default()
};

// Display `img.jpg` with dimensions 80×25 in terminal cells.
print_from_file("img.jpg", &conf).expect("Image printing failed.");
```

### SVG files

Enable the optional `print-file-svg` Cargo feature to print `.svg` files:

```sh
cargo add viuer --features print-file-svg
```

`print-file-svg` also enables `print-file`. Pass an SVG path to the same API:

```rust
use viuer::{print_from_file, Config};

let conf = Config {
    width: Some(40),
    ..Default::default()
};
print_from_file("logo.svg", &conf).expect("SVG printing failed.");
```

viuer rasterizes the SVG with [resvg](https://crates.io/crates/resvg) before
passing it to the selected terminal protocol, so SVG files work with every
enabled renderer. `Config::svg_pixels_per_cell` controls rasterization resolution
and defaults to 16. Use `Config::width` and `Config::height` to set the display
size in terminal cells.

## Docs

Find all the configuration options in the [full documentation](https://docs.rs/viuer/latest/viuer/).
