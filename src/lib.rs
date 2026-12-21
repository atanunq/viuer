#![deny(missing_docs)]
// Temporary until https://github.com/rust-lang/rust-clippy/issues/15151 is rolled out
#![allow(clippy::uninlined_format_args)]

//! Library to display images in the terminal.
//!
//! Extracted from [`viu`](https://github.com/atanunq/viu), this library displays images from the
//! [`image`] crate using Sixel, [iTerm](https://iterm2.com/documentation-images.html), or
//! [Kitty](https://sw.kovidgoyal.net/kitty/graphics-protocol.html) graphics. Sixel support is
//! provided by the `icy_sixel` feature, enabled by default.
//!
//! By default, `viuer` detects which protocols the terminal supports, preferring Sixel, then iTerm,
//! then Kitty, and falls back to Unicode sub-blocks. Set [Config::protocol] to choose the
//! output explicitly, for example [Protocol::Blocks] for traditional half blocks.
//!
//! ## Basic Usage
//! The default features of this crate can only work with [image::DynamicImage]. The below example
//! creates a 60x60 gradient and prints it. More options are available through the [Config] struct.
//! ```
//! use image::{DynamicImage, Pixel, Rgba, RgbaImage};
//!
//! let conf = viuer::Config {
//!     absolute_offset: false,
//!     ..Default::default()
//! };
//!
//! let mut img = DynamicImage::ImageRgba8(RgbaImage::new(60, 60));
//! let start = Rgba::from_slice(&[0, 196, 0, 255]);
//! let end = Rgba::from_slice(&[255, 255, 255, 255]);
//! image::imageops::horizontal_gradient(&mut img, start, end);
//!
//! viuer::print(&img, &conf).unwrap();
//! ```
//!
//! ## Decoding files
//! To work directly with files, the non-default `print-file` feature must be enabled.
//!
//! The example below shows how to print the image `img.jpg` in 40x30 terminal cells, with vertical
//! offset of 4 and horizontal of 10, starting from the top left corner.
//! ```no_run
//! let conf = viuer::Config {
//!     width: Some(40),
//!     height: Some(30),
//!     x: 10,
//!     y: 4,
//!     ..Default::default()
//! };
//!
//! #[cfg(feature="print-file")]
//! viuer::print_from_file("img.jpg", &conf).expect("Image printing failed.");
//! ```
//!
//! ### SVG files
//!
//! The optional `print-file-svg` feature enables `print-file` and adds support for `.svg` paths
//! in `print_from_file`. viuer rasterizes the SVG before handing it to the selected protocol, so
//! the same file API works with every enabled renderer. The `Config::svg_pixels_per_cell` field
//! controls rasterization resolution.
//!
//! ```no_run
//! # #[cfg(feature = "print-file-svg")]
//! # {
//! let conf = viuer::Config {
//!     width: Some(40),
//!     ..Default::default()
//! };
//! viuer::print_from_file("logo.svg", &conf).expect("SVG printing failed.");
//! # }
//! ```

#[cfg(feature = "print-file")]
use std::path::Path;

use console::Term;
use crossterm::{
    cursor::{RestorePosition, SavePosition},
    execute,
};
use image::DynamicImage;
use printer::Printer;

mod config;
mod error;
mod printer;
mod utils;

pub use config::Config;
pub use error::{ViuError, ViuResult};
pub use printer::{get_kitty_support, is_iterm_supported, resize, KittySupport, Protocol};
pub use utils::terminal_size;

#[cfg(feature = "icy_sixel")]
pub use printer::is_sixel_supported;

/// Prints an image using the protocol selected by [Config::resolved_protocol].
///
/// Check the [Config] struct for all customization options.
/// ## Example
/// The snippet below reads all of stdin, decodes it with the [`image`] crate
/// and prints it to the terminal. The image will also be resized to fit in the terminal.
///
/// ```no_run
/// use std::io::{stdin, Read};
/// use viuer::{Config, print};
///
/// let stdin = stdin();
/// let mut handle = stdin.lock();
///
/// let mut buf: Vec<u8> = Vec::new();
/// let _ = handle
///     .read_to_end(&mut buf)
///     .expect("Could not read until EOF.");
///
/// let img = image::load_from_memory(&buf).expect("Data from stdin could not be decoded.");
/// print(&img, &Config::default()).expect("Image printing failed.");
/// ```
pub fn print(img: &DynamicImage, config: &Config) -> ViuResult<(u32, u32)> {
    // Resolve before saving the cursor: the Kitty probe uses the same save slot.
    let protocol = config.resolved_protocol();

    let mut stdout = std::io::stdout();
    if config.restore_cursor {
        execute!(&mut stdout, SavePosition)?;
    }

    // This is required to get a "Term" instance for "::read_key"
    let term = Term::stdout();

    let (w, h) = protocol.print(&term, &mut stdout, img, config)?;

    if config.restore_cursor {
        execute!(&mut stdout, RestorePosition)?;
    };

    Ok((w, h))
}

/// Reads and prints an image file using the protocol selected by [Config::resolved_protocol].
///
/// Available with the `print-file` feature. Enable `print-file-svg` to also support files
/// with the `.svg` extension.
///
/// ## Example
/// ```no_run
/// use viuer::{Config, print_from_file};
/// let conf = Config {
///     width: Some(30),
///     transparent: true,
///     ..Default::default()
/// };
/// // Image will be scaled down to width 30. Aspect ratio will be preserved.
/// // Also, the terminal's background color will be used instead of checkerboard pattern.
/// print_from_file("img.jpg", &conf).expect("Image printing failed.");
/// ```
#[cfg(feature = "print-file")]
pub fn print_from_file<P: AsRef<Path>>(filename: P, config: &Config) -> ViuResult<(u32, u32)> {
    // Resolve before saving the cursor: the Kitty probe uses the same save slot.
    let protocol = config.resolved_protocol();

    let mut stdout = std::io::stdout();
    if config.restore_cursor {
        execute!(&mut stdout, SavePosition)?;
    }

    // This is required to get a "Term" instance for "::read_key"
    let term = Term::stdout();

    let (w, h) = protocol.print_from_file(&term, &mut stdout, filename, config)?;

    if config.restore_cursor {
        execute!(&mut stdout, RestorePosition)?;
    };

    Ok((w, h))
}
