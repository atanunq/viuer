use crate::config::Config;
use crate::error::{ViuError, ViuResult};
use crate::utils::terminal_size;
use crossterm::cursor::{MoveRight, MoveTo, MoveToPreviousLine};
use crossterm::execute;
use crossterm::terminal::{window_size, WindowSize};
use image::{DynamicImage, GenericImageView};
use std::io::Write;

#[cfg(feature = "print-file")]
use std::path::Path;

mod block;
pub use block::BlockPrinter;
use block::SubBlockPrinter;

mod kitty;
pub use kitty::{get_kitty_support, KittyPrinter, KittySupport};

#[cfg(feature = "icy_sixel")]
mod icy_sixel;
#[cfg(feature = "icy_sixel")]
pub use self::icy_sixel::IcySixelPrinter;

#[cfg(feature = "icy_sixel")]
mod sixel_util;
#[cfg(feature = "icy_sixel")]
pub use self::sixel_util::is_sixel_supported;

mod iterm;

#[cfg(feature = "print-file-svg")]
mod svg;

pub(crate) mod read_key;

pub use iterm::iTermPrinter;
pub use iterm::is_iterm_supported;
#[cfg(test)]
use read_key::test_utils::TestKeys;
use read_key::ReadKey;

pub trait Printer {
    // Print the given image in the terminal while respecting the options in the config struct.
    // Return the dimensions of the printed image in **terminal cells**.
    fn print(
        &self,
        // Terminal input which may be used to query for supported capabilities.
        stdin: &impl ReadKey,
        // Terminal output where the Printer should emit the image.
        stdout: &mut impl Write,
        img: &DynamicImage,
        config: &Config,
    ) -> ViuResult<(u32, u32)>;

    #[cfg(feature = "print-file")]
    fn print_from_file<P: AsRef<Path>>(
        &self,
        stdin: &impl ReadKey,
        stdout: &mut impl Write,
        filename: P,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        let img = image::ImageReader::open(filename)?
            .with_guessed_format()?
            .decode()?;
        self.print(stdin, stdout, &img, config)
    }
}

/// The protocol used to display an image in the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Colored Unicode half blocks.
    Blocks,
    /// Colored Unicode fractional blocks and quadrants.
    /// The fallback when auto-detection finds no graphics protocol.
    SubBlocks,
    /// Kitty graphics protocol.
    Kitty,
    /// iTerm inline images protocol.
    ITerm,
    /// Sixel graphics, available with the `icy_sixel` feature.
    #[cfg(feature = "icy_sixel")]
    Sixel,
}

impl Printer for Protocol {
    fn print(
        &self,
        stdin: &impl ReadKey,
        stdout: &mut impl Write,
        img: &DynamicImage,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        match self {
            Protocol::Blocks => BlockPrinter.print(stdin, stdout, img, config),
            Protocol::SubBlocks => SubBlockPrinter.print(stdin, stdout, img, config),
            Protocol::Kitty => KittyPrinter.print(stdin, stdout, img, config),
            Protocol::ITerm => iTermPrinter.print(stdin, stdout, img, config),
            #[cfg(feature = "icy_sixel")]
            Protocol::Sixel => IcySixelPrinter.print(stdin, stdout, img, config),
        }
    }

    #[cfg(feature = "print-file")]
    fn print_from_file<P: AsRef<Path>>(
        &self,
        stdin: &impl ReadKey,
        stdout: &mut impl Write,
        filename: P,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        // Rasterize SVG before dispatch so iTerm's native file path only receives raster files.
        #[cfg(feature = "print-file-svg")]
        if filename
            .as_ref()
            .extension()
            .is_some_and(|ext| ext == "svg")
        {
            let img = svg::try_load_svg_image(filename, config)?;
            return self.print(stdin, stdout, &img, config);
        }

        match self {
            Protocol::Blocks => BlockPrinter.print_from_file(stdin, stdout, filename, config),
            Protocol::SubBlocks => SubBlockPrinter.print_from_file(stdin, stdout, filename, config),
            Protocol::Kitty => KittyPrinter.print_from_file(stdin, stdout, filename, config),
            Protocol::ITerm => iTermPrinter.print_from_file(stdin, stdout, filename, config),
            #[cfg(feature = "icy_sixel")]
            Protocol::Sixel => IcySixelPrinter.print_from_file(stdin, stdout, filename, config),
        }
    }
}

/// Resize a [image::DynamicImage] so that it fits within optional width and height bounds.
/// If none are provided, terminal size is used instead.
/// If both dimensions are provided, resize to match them exactly in terminal cells.
pub fn resize(img: &DynamicImage, width: Option<u32>, height: Option<u32>) -> DynamicImage {
    let (width, height) = half_block_dimensions(img, width, height, false);
    img.resize_exact(width, height, image::imageops::FilterType::CatmullRom)
}

/// Convert the fitted terminal size into one sample per half-cell.
fn half_block_dimensions(
    img: &DynamicImage,
    width: Option<u32>,
    height: Option<u32>,
    preserve_aspect_ratio: bool,
) -> (u32, u32) {
    let (w, h) = find_best_fit(img.dimensions(), width, height, preserve_aspect_ratio);

    // find_best_fit returns values in terminal cells. Hence, we multiply by two
    // because a 5x10 image can fit in 5x5 cells. However, a 5x9 image will also
    // fit in 5x5 and 1 is deducted in such cases.
    (w, (2 * h).saturating_sub(img.height() % 2))
}

/// Find the best dimensions for the printed image from its pixel dimensions and the requested bounds.
/// Returns the dimensions of how the image should be printed in **terminal cells**.
///
/// The behaviour is different based on the provided width and height:
/// - If both are None, the image will be resized to fit in the terminal. Aspect ratio is preserved.
/// - If only one is provided and the other is None, it will fit the image in the provided boundary. Aspect ratio is preserved.
/// - If both are provided, use them as bounds when preserving aspect ratio, or match them exactly otherwise.
fn find_best_fit(
    image_size: (u32, u32),
    width: Option<u32>,
    height: Option<u32>,
    preserve_aspect_ratio: bool,
) -> (u32, u32) {
    if !preserve_aspect_ratio {
        if let (Some(w), Some(h)) = (width, height) {
            return (w, h);
        }
    }

    let window = window_with_cell_dimensions();
    find_best_fit_with_window(
        image_size,
        width,
        height,
        preserve_aspect_ratio,
        window.as_ref(),
    )
}

fn window_with_cell_dimensions() -> Option<WindowSize> {
    // Keep unit tests independent of the terminal that runs them.
    if cfg!(test) {
        None
    } else {
        window_size()
            .ok()
            .filter(|size| size.columns > 0 && size.rows > 0 && size.width > 0 && size.height > 0)
    }
}

fn find_best_fit_with_window(
    image_size: (u32, u32),
    width: Option<u32>,
    height: Option<u32>,
    preserve_aspect_ratio: bool,
    window: Option<&WindowSize>,
) -> (u32, u32) {
    if let (Some(w), Some(h)) = (width, height) {
        if !preserve_aspect_ratio {
            return (w, h);
        }
        if w == 0 || h == 0 {
            return (0, 0);
        }
    }

    match window {
        Some(window) => fit_to_window(image_size, width, height, window),
        None => fit_without_cell_dimensions(image_size, width, height),
    }
}

fn cell_dimensions(window: &WindowSize) -> (f64, f64) {
    (
        f64::from(window.width) / f64::from(window.columns),
        f64::from(window.height) / f64::from(window.rows),
    )
}

fn fit_to_window(
    (img_width, img_height): (u32, u32),
    width: Option<u32>,
    height: Option<u32>,
    window: &WindowSize,
) -> (u32, u32) {
    let columns = u32::from(window.columns);
    let (max_width, max_height) = match (width, height) {
        (Some(w), Some(h)) => (w, h),
        // A single explicit dimension does not constrain the other to the window.
        (Some(w), None) => (w, u32::MAX),
        (None, Some(h)) => (img_width, h),
        // Leave one row for the next prompt when fitting to the window.
        (None, None) => (columns, u32::from((window.rows - 1).max(1))),
    };

    // The size in cells must account for the actual shape of each cell.
    let (cell_width, cell_height) = cell_dimensions(window);
    let rows_per_column = f64::from(img_height) * cell_width / (f64::from(img_width) * cell_height);
    let width_limit = f64::from(max_width.min(img_width));
    let width = width_limit.min(f64::from(max_height) / rows_per_column);
    let height = width * rows_per_column;

    (
        width.ceil() as u32,
        (height.ceil() as u32).max(1).min(max_height),
    )
}

// When pixel dimensions are unavailable, fall back to cells twice as tall as they are wide.
fn fit_without_cell_dimensions(
    (img_width, img_height): (u32, u32),
    width: Option<u32>,
    height: Option<u32>,
) -> (u32, u32) {
    match (width, height) {
        (None, None) => {
            let (term_w, term_h) = terminal_size();
            let (w, h) = fit_dimensions(img_width, img_height, term_w as u32, term_h as u32);

            // One less row because the prompt after executing the command will take a line.
            // Also causes gifs to flicker.
            let h = if h == term_h as u32 { h - 1 } else { h };
            (w, h)
        }
        (Some(w), None) => fit_dimensions(img_width, img_height, w, img_height),
        (None, Some(h)) => fit_dimensions(img_width, img_height, img_width, h),
        (Some(w), Some(h)) => fit_dimensions(img_width, img_height, w, h),
    }
}

/// Given width & height of an image, scale the size so that it can fit within given bounds
/// while preserving aspect ratio. Will only scale down - if dimensions are smaller than the
/// bounds, they will be returned unmodified.
///
/// Note: input bounds are meant to hold dimensions of a terminal, where the height of a cell is
/// twice it's width. It is best illustrated in an example:
///
/// Trying to fit a 100x100 image in 40x15 terminal cells. The best fit, while having an aspect
/// ratio of 1:1, would be to use all of the available height, 15, which is
/// equivalent in size to 30 vertical cells. Hence, the returned dimensions will be 30x15.
///
/// assert_eq!((30, 15), viuer::fit_dimensions(100, 100, 40, 15));
fn fit_dimensions(width: u32, height: u32, bound_width: u32, bound_height: u32) -> (u32, u32) {
    // A height bound larger than any raster image cannot affect the fit.
    let bound_height = (2 * u64::from(bound_height)).min(u64::from(u32::MAX)) as u32;

    if width <= bound_width && height <= bound_height {
        return (width, std::cmp::max(1, height / 2 + height % 2));
    }

    let ratio = u64::from(width) * u64::from(bound_height);
    let nratio = u64::from(bound_width) * u64::from(height);

    let use_width = nratio <= ratio;
    let intermediate = if use_width {
        (nratio / u64::from(width)) as u32
    } else {
        (ratio / u64::from(height)) as u32
    };

    if use_width {
        (bound_width, std::cmp::max(1, intermediate / 2))
    } else {
        // A nonempty image still needs a column when the fitted width is below one cell.
        let fitted_width = intermediate.max(1).min(width).min(bound_width);
        (fitted_width, std::cmp::max(1, bound_height / 2))
    }
}

// Move the cursor to a location from where it should start printing. Calculations are based on
// offsets from the config.
fn adjust_offset(stdout: &mut impl Write, config: &Config) -> ViuResult {
    if config.absolute_offset {
        if config.y >= 0 {
            // If absolute_offset, move to (x,y).
            execute!(stdout, MoveTo(config.x, config.y as u16))?;
        } else {
            //Negative values do not make sense.
            return Err(ViuError::InvalidConfiguration(
                "absolute_offset is true but y offset is negative".to_owned(),
            ));
        }
    } else {
        if config.y < 0 {
            // MoveUp if negative
            execute!(stdout, MoveToPreviousLine(-config.y as u16))?;
        } else {
            // Move down y lines
            for _ in 0..config.y {
                // writeln! is used instead of MoveDown to force scrolldown
                // observed when config.y > 0 and cursor is on the last terminal line
                writeln!(stdout)?;
            }
        }

        // Some terminals interpret 0 as 1, see MoveRight documentation
        if config.x > 0 {
            execute!(stdout, MoveRight(config.x))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_adjust_offset_output(config: &Config, str: &str) {
        let mut vec = Vec::new();
        adjust_offset(&mut vec, config).unwrap();
        assert_eq!(std::str::from_utf8(&vec).unwrap(), str);
    }

    const BEST_FIT_LARGE_IMAGE_SIZE: (u32, u32) = (600, 499);
    const BEST_FIT_SMALL_IMAGE_SIZE: (u32, u32) = (40, 25);

    fn resize_get_large_test_image() -> DynamicImage {
        DynamicImage::ImageRgba8(image::RgbaImage::new(1000, 799))
    }

    fn resize_get_small_test_image() -> DynamicImage {
        DynamicImage::ImageRgba8(image::RgbaImage::new(20, 10))
    }

    // Resize tests

    #[test]
    fn test_resize_none() {
        let width = None;
        let height = None;

        let img = resize_get_large_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 60);
        assert_eq!(new_img.height(), 45);

        let img = resize_get_small_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 20);
        assert_eq!(new_img.height(), 10);
    }

    #[test]
    fn test_resize_some_none() {
        let width = Some(100);
        let height = None;

        let img = resize_get_large_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 100);
        assert_eq!(new_img.height(), 77);

        let img = resize_get_small_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 20);
        assert_eq!(new_img.height(), 10);
    }

    #[test]
    fn test_resize_none_some() {
        let width = None;
        let mut height = Some(90);

        let img = resize_get_large_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 225);
        assert_eq!(new_img.height(), 179);

        height = Some(4);
        let img = resize_get_small_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 16);
        assert_eq!(new_img.height(), 8);
    }

    #[test]
    fn test_resize_some_some() {
        let width = Some(15);
        let height = Some(9);

        let img = resize_get_large_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 15);
        assert_eq!(new_img.height(), 17);

        let img = resize_get_small_test_image();
        let new_img = resize(&img, width, height);
        assert_eq!(new_img.width(), 15);
        assert_eq!(new_img.height(), 18);
    }

    // Best fit tests

    #[test]
    fn fit_uses_reported_cell_proportions() {
        let image_size = (320, 160);
        let window = WindowSize {
            columns: 80,
            rows: 25,
            width: 1120,
            height: 850,
        };
        assert_eq!(fit_to_window(image_size, None, None, &window), (80, 17));
        assert_eq!(
            fit_without_cell_dimensions(image_size, None, None),
            (80, 20)
        );
        assert_eq!(fit_to_window(image_size, Some(40), None, &window), (40, 9));
        assert_eq!(
            fit_to_window(image_size, Some(120), None, &window),
            (120, 25)
        );
        assert_eq!(fit_to_window(image_size, None, Some(10), &window), (49, 10));

        assert_eq!(fit_to_window((320, 80), None, Some(10), &window), (98, 10));
    }

    #[test]
    fn fit_with_one_explicit_dimension_can_exceed_the_window() {
        let image_size = (400, 400);
        let window = WindowSize {
            columns: 80,
            rows: 24,
            width: 800,
            height: 480,
        };

        assert_eq!(
            fit_to_window(image_size, None, Some(100), &window),
            (200, 100)
        );
        assert_eq!(
            fit_to_window(image_size, Some(200), None, &window),
            (200, 100)
        );
    }

    #[test]
    fn fit_uses_full_width_for_bfa_aspect_ratio_in_wide_window() {
        let window = WindowSize {
            columns: 156,
            rows: 40,
            width: 2184,
            height: 1360,
        };
        assert_eq!(fit_to_window((256, 144), None, None, &window), (156, 37));
    }

    #[test]
    fn find_best_fit_none() {
        let width = None;
        let height = None;

        let (w, h) = find_best_fit(BEST_FIT_LARGE_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 57);
        assert_eq!(h, 23);

        let (w, h) = find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 40);
        assert_eq!(h, 13);

        let (w, h) = find_best_fit((160, 80), width, height, false);
        assert_eq!(w, 80);
        assert_eq!(h, 20);
    }

    #[test]
    fn find_best_fit_some_none() {
        let width = Some(100);
        let height = None;

        let (w, h) = find_best_fit(BEST_FIT_LARGE_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 100);
        assert_eq!(h, 41);

        let (w, h) = find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 40);
        assert_eq!(h, 13);

        let width = Some(6);
        let (w, h) = find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 6);
        assert_eq!(h, 1);

        let width = Some(3);
        let (w, h) = find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 3);
        assert_eq!(h, 1);
    }

    #[test]
    fn find_best_fit_none_some() {
        let width = None;
        let height = Some(90);

        let (w, h) = find_best_fit(BEST_FIT_LARGE_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 216);
        assert_eq!(h, 90);

        let height = Some(4);
        let (w, h) = find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 12);
        assert_eq!(h, 4);
    }

    #[test]
    fn find_best_fit_some_some() {
        let width = Some(15);
        let height = Some(9);

        let (w, h) = find_best_fit(BEST_FIT_LARGE_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 15);
        assert_eq!(h, 9);

        let (w, h) = find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, width, height, false);
        assert_eq!(w, 15);
        assert_eq!(h, 9);
    }

    #[test]
    fn find_best_fit_preserves_aspect_ratio_with_both_bounds() {
        assert_eq!(
            find_best_fit(BEST_FIT_LARGE_IMAGE_SIZE, Some(15), Some(9), true),
            (15, 6)
        );
        assert_eq!(
            find_best_fit(BEST_FIT_SMALL_IMAGE_SIZE, Some(15), Some(9), true),
            (15, 4)
        );

        let window = WindowSize {
            columns: 80,
            rows: 25,
            width: 1120,
            height: 850,
        };
        assert_eq!(
            find_best_fit_with_window((320, 160), Some(80), Some(10), true, Some(&window)),
            (49, 10)
        );
        assert_eq!(
            find_best_fit_with_window((320, 160), Some(80), Some(10), false, Some(&window)),
            (80, 10)
        );
    }

    #[test]
    fn test_fit_dimensions() {
        // ratio 1:1
        assert_eq!((40, 20), fit_dimensions(100, 100, 40, 50));
        assert_eq!((20, 10), fit_dimensions(100, 100, 40, 10));
        // ratio 3:2
        assert_eq!((30, 10), fit_dimensions(240, 160, 30, 100));
        // ratio 5:7
        assert_eq!((200, 140), fit_dimensions(300, 420, 320, 140));
    }

    #[test]
    fn test_fit_smaller_than_bounds() {
        assert_eq!((4, 2), fit_dimensions(4, 3, 80, 24));
        assert_eq!((4, 1), fit_dimensions(4, 1, 80, 24));
    }

    #[test]
    fn test_fit_equal_to_bounds() {
        assert_eq!((80, 12), fit_dimensions(80, 24, 80, 24));
    }

    #[test]
    fn test_zero_offset() {
        let config = Config {
            absolute_offset: false,
            x: 0,
            y: 0,
            ..Default::default()
        };
        // Should not move at all
        test_adjust_offset_output(&config, "");
    }

    #[test]
    fn test_adjust_offset_absolute() {
        let mut config = Config {
            absolute_offset: true,
            x: 3,
            y: 4,
            ..Default::default()
        };

        config.x = 3;
        config.y = 0;
        test_adjust_offset_output(&config, "\x1b[1;4H");

        config.x = 7;
        config.y = 4;
        test_adjust_offset_output(&config, "\x1b[5;8H");
    }

    #[test]
    fn test_adjust_offset_not_absolute() {
        let mut config = Config {
            absolute_offset: false,
            x: 3,
            y: 4,
            ..Default::default()
        };
        test_adjust_offset_output(&config, "\n\n\n\n\x1b[3C");

        config.x = 1;
        config.y = -2;
        test_adjust_offset_output(&config, "\x1b[2F\x1b[1C");
    }

    #[test]
    fn test_invalid_adjust_offset() {
        let config = Config {
            absolute_offset: true,
            y: -1,
            ..Default::default()
        };

        let mut vec = Vec::new();
        let err = adjust_offset(&mut vec, &config).unwrap_err();
        assert!(matches!(err, ViuError::InvalidConfiguration { .. }));
    }
}
