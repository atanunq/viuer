mod maskers;
mod masks;

use crate::error::{ViuError, ViuResult};
use crate::printer::{adjust_offset, find_best_fit, half_block_dimensions, Printer, ReadKey};
use crate::Config;

use ansi_colours::ansi256_from_rgb;
use image::{imageops, imageops::FilterType, DynamicImage, GenericImageView, Rgba, RgbaImage};
use std::io::Write;
use termcolor::{BufferedStandardStream, Color, ColorChoice, ColorSpec, WriteColor};

use self::maskers::{LOWER_HALF_BLOCK, UPPER_HALF_BLOCK};
use self::masks::{
    choose_mask_and_colors, half_block_sample, HALF_BLOCK_ROWS, SUBPIXEL_COLUMNS, SUBPIXEL_ROWS,
};
use crossterm::cursor::MoveRight;
use crossterm::execute;

// A terminal cell can only paint a color or leave it empty. Use majority
// coverage so a few antialiased edge pixels don't paint a whole region.
const MIN_VISIBLE_ALPHA: u8 = 128;

const CHECKERBOARD_BACKGROUND_LIGHT: (u8, u8, u8) = (153, 153, 153);
const CHECKERBOARD_BACKGROUND_DARK: (u8, u8, u8) = (102, 102, 102);

#[derive(Debug)]
pub struct BlockPrinter;

impl Printer for BlockPrinter {
    fn print(
        &self,
        _stdin: &impl ReadKey,
        _stdout: &mut impl Write,
        img: &DynamicImage,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        // termcolor supplies a color-aware stream on both ANSI and Windows consoles.
        let mut stream = BufferedStandardStream::stdout(ColorChoice::Always);
        print_half_blocks(&mut stream, img, config)
    }
}

#[derive(Debug)]
pub(super) struct SubBlockPrinter;

impl Printer for SubBlockPrinter {
    fn print(
        &self,
        _stdin: &impl ReadKey,
        _stdout: &mut impl Write,
        img: &DynamicImage,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        let mut stream = BufferedStandardStream::stdout(ColorChoice::Always);
        print_sub_blocks(&mut stream, img, config)
    }
}

/// Fit the image in terminal cells, then draw each cell with its best-matching
/// glyph. Half-block fallbacks average the samples already resized for that cell.
/// Return the number of terminal columns and rows printed.
fn print_sub_blocks(
    stdout: &mut impl WriteColor,
    img: &DynamicImage,
    config: &Config,
) -> ViuResult<(u32, u32)> {
    if img.width() == 0 || img.height() == 0 || config.width == Some(0) || config.height == Some(0)
    {
        return Err(ViuError::InvalidConfiguration(
            "sub-block image dimensions must be nonzero".into(),
        ));
    }
    let sample_size_error =
        || ViuError::InvalidConfiguration("sub-block image dimensions are out of range".into());
    if config
        .height
        .is_some_and(|height| height > u32::MAX / SUBPIXEL_ROWS)
    {
        return Err(sample_size_error());
    }
    let (width, rows) = find_best_fit(
        img.dimensions(),
        config.width,
        config.height,
        config.preserve_aspect_ratio,
    );
    let sample_width = width
        .checked_mul(SUBPIXEL_COLUMNS)
        .filter(|&width| width > 0)
        .ok_or_else(sample_size_error)?;
    // Sample every fitted cell in full, regardless of the source image's height.
    let sample_height = rows
        .checked_mul(SUBPIXEL_ROWS)
        .filter(|&height| height > 0)
        .ok_or_else(sample_size_error)?;
    let half_block_height = sample_height / HALF_BLOCK_ROWS;
    let samples = resize_block_samples(
        img,
        sample_width,
        sample_height,
        FilterType::Triangle,
        config.transparent,
    );

    // The row writer applies the horizontal offset at the start of each row.
    adjust_offset(stdout, &Config { x: 0, ..*config })?;

    write_block_rows(stdout, width, half_block_height, config.x, |x, y, _| {
        if let Some((glyph, foreground, background)) =
            choose_mask_and_colors(&samples, x * SUBPIXEL_COLUMNS, y * HALF_BLOCK_ROWS, config)
        {
            let mut colors = ColorSpec::new();
            colors.set_fg(Some(foreground)).set_bg(Some(background));
            return Some((glyph, colors));
        }

        let top = half_block_sample(&samples, x, y, config.transparent);
        let top = half_block_color((x, y, &top), config);
        let bottom = half_block_sample(&samples, x, y + 1, config.transparent);
        let bottom = half_block_color((x, y + 1, &bottom), config);
        half_block_cell(top, bottom)
    })
}

/// Filter transparent images with premultiplied colors so hidden RGB values
/// cannot bleed into visible edges. Restore straight alpha for glyph matching.
fn resize_block_samples(
    img: &DynamicImage,
    width: u32,
    height: u32,
    filter: FilterType,
    transparent: bool,
) -> RgbaImage {
    if img.dimensions() == (width, height) {
        return img.to_rgba8();
    }
    if !transparent || !img.color().has_alpha() {
        return img.resize_exact(width, height, filter).into_rgba8();
    }

    let mut premultiplied = img.to_rgba32f();
    for Rgba([r, g, b, alpha]) in premultiplied.pixels_mut() {
        *r *= *alpha;
        *g *= *alpha;
        *b *= *alpha;
    }
    let mut samples = imageops::resize(&premultiplied, width, height, filter);
    for Rgba([r, g, b, alpha]) in samples.pixels_mut() {
        if *alpha > 0. {
            *r /= *alpha;
            *g /= *alpha;
            *b /= *alpha;
        }
    }
    DynamicImage::ImageRgba32F(samples).into_rgba8()
}

/// Render the image as two vertical color samples per terminal cell.
fn print_half_blocks(
    stdout: &mut impl WriteColor,
    img: &DynamicImage,
    config: &Config,
) -> ViuResult<(u32, u32)> {
    // The row writer applies the horizontal offset at the start of each row.
    adjust_offset(stdout, &Config { x: 0, ..*config })?;

    let (width, height) = half_block_dimensions(
        img,
        config.width,
        config.height,
        config.preserve_aspect_ratio,
    );
    let img_buffer = resize_block_samples(
        img,
        width,
        height,
        FilterType::CatmullRom,
        config.transparent,
    );

    write_block_rows(stdout, width, height, config.x, |x, y, has_bottom| {
        let top = half_block_color((x, y, img_buffer.get_pixel(x, y)), config);
        let bottom = if has_bottom {
            half_block_color((x, y + 1, img_buffer.get_pixel(x, y + 1)), config)
        } else {
            None
        };
        half_block_cell(top, bottom)
    })
}

/// Write either text renderer's cells, handling offsets, empty cells, and row breaks.
/// `height` and the row passed to `cell` are in half-cell units.
fn write_block_rows(
    stdout: &mut impl WriteColor,
    width: u32,
    height: u32,
    x_offset: u16,
    mut cell: impl FnMut(u32, u32, bool) -> Option<(char, ColorSpec)>,
) -> ViuResult<(u32, u32)> {
    for y in (0..height).step_by(2) {
        if x_offset > 0 {
            execute!(stdout, MoveRight(x_offset))?;
        }
        let has_bottom = y + 1 < height;
        for x in 0..width {
            if let Some((glyph, colors)) = cell(x, y, has_bottom) {
                stdout.set_color(&colors)?;
                write!(stdout, "{glyph}")?;
            } else {
                execute!(stdout, MoveRight(1))?;
            }
        }
        if height - y > 2 {
            stdout.reset()?;
            writeln!(stdout, "\r")?;
        }
    }
    // Advance to the line after the image without inserting an extra blank row.
    stdout.reset()?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok((width, height.div_ceil(2)))
}

/// `▀` and `▄` are complementary, so there is no need to score both shapes.
/// Use `▀` only when the lower half must stay empty, such as on an unpaired row.
fn half_block_cell(top: Option<Color>, bottom: Option<Color>) -> Option<(char, ColorSpec)> {
    let mut colors = ColorSpec::new();
    let glyph = if let Some(bottom) = bottom {
        colors.set_fg(Some(bottom)).set_bg(top);
        LOWER_HALF_BLOCK
    } else {
        colors.set_fg(Some(top?));
        UPPER_HALF_BLOCK
    };
    Some((glyph, colors))
}

/// Leave a half cell unpainted if less than half of it is covered.
fn half_block_color((col, row, pixel): (u32, u32, &Rgba<u8>), config: &Config) -> Option<Color> {
    if config.transparent && pixel[3] < MIN_VISIBLE_ALPHA {
        return None;
    }
    Some(terminal_color(
        pixel_rgb(row, col, pixel, config),
        config.truecolor,
    ))
}

#[inline(always)]
fn checkerboard(row: u32, col: u32) -> (u8, u8, u8) {
    if row % 2 == col % 2 {
        CHECKERBOARD_BACKGROUND_DARK
    } else {
        CHECKERBOARD_BACKGROUND_LIGHT
    }
}

/// Preserve RGB when truecolor is enabled; otherwise map to the ANSI 256-color palette.
#[inline(always)]
fn terminal_color(rgb: (u8, u8, u8), truecolor: bool) -> Color {
    if truecolor {
        Color::Rgb(rgb.0, rgb.1, rgb.2)
    } else {
        Color::Ansi256(ansi256_from_rgb(rgb))
    }
}

/// Composes the foreground over the background.
///
/// This assumes unpremultiplied alpha.
#[inline(always)]
fn over(fg: u8, bg: u8, alpha: u8) -> u8 {
    ((fg as u16 * alpha as u16 + bg as u16 * (255u16 - alpha as u16)) / 255) as _
}

/// Composes the foreground over the background.
///
/// This assumes premultiplied alpha (standard Porter-Duff compositing).
#[inline(always)]
fn over_porter_duff(fg: u8, bg: u8, alpha: u8) -> u8 {
    // The foreground already includes alpha; only scale the background's contribution.
    fg.saturating_add((u16::from(bg) * (255 - u16::from(alpha)) / 255) as u8)
}

/// Blend against the checkerboard when transparency is disabled. The coordinates
/// are in half-block samples so both renderers use the same checkerboard pattern.
#[inline(always)]
fn pixel_rgb(row: u32, col: u32, color: &Rgba<u8>, config: &Config) -> (u8, u8, u8) {
    let alpha = color[3];

    if !config.transparent && alpha < 255 {
        // We need to blend the pixel's color with the checkerboard pattern.
        let checker = checkerboard(row, col);

        if alpha == 0 {
            checker
        } else if config.premultiplied_alpha {
            (
                over_porter_duff(color[0], checker.0, alpha),
                over_porter_duff(color[1], checker.1, alpha),
                over_porter_duff(color[2], checker.2, alpha),
            )
        } else {
            (
                over(color[0], checker.0, alpha),
                over(color[1], checker.1, alpha),
                over(color[2], checker.2, alpha),
            )
        }
    } else {
        (color[0], color[1], color[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termcolor::{Ansi, Color};

    #[test]
    fn blends_premultiplied_pixels_without_scaling_foreground_twice() {
        let config = Config {
            premultiplied_alpha: true,
            ..Default::default()
        };
        let pixel = Rgba([128, 0, 0, 128]);
        assert_eq!(pixel_rgb(0, 0, &pixel, &config), (178, 50, 50));
    }

    #[test]
    fn sub_blocks_leave_fully_transparent_cells_unpainted() {
        let img = DynamicImage::new_rgba8(8, 8);
        let config = Config {
            width: Some(1),
            height: Some(1),
            transparent: true,
            absolute_offset: false,
            ..Default::default()
        };
        let mut stream = Ansi::new(Vec::new());

        assert_eq!(
            print_sub_blocks(&mut stream, &img, &config).unwrap(),
            (1, 1)
        );
        assert_eq!(stream.get_ref(), b"\x1b[1C\x1b[0m\n");
    }

    #[test]
    fn sub_block_fallback_averages_the_visible_half_of_the_sample_grid() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(8, 8, |x, y| {
            if y < 4 {
                Rgba([if x < 4 { 100 } else { 200 }, 0, 0, 255])
            } else if x == 0 {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([255, 255, 255, 0])
            }
        }));
        let config = Config {
            width: Some(1),
            height: Some(1),
            transparent: true,
            absolute_offset: false,
            truecolor: true,
            ..Default::default()
        };
        let mut stream = Ansi::new(Vec::new());

        assert_eq!(
            print_sub_blocks(&mut stream, &img, &config).unwrap(),
            (1, 1)
        );
        assert_eq!(
            std::str::from_utf8(stream.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;2;150;0;0m▀\x1b[0m\n"
        );
    }

    #[test]
    fn transparent_pixels_do_not_tint_block_edges() {
        let render = |hidden_rgb, sub_blocks| {
            let img = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(20, 19, |x, y| {
                if (y / 2..y / 2 + 5).contains(&x) {
                    Rgba([0, 0, 0, 255])
                } else {
                    Rgba([hidden_rgb, hidden_rgb, hidden_rgb, 0])
                }
            }));
            let config = Config {
                width: Some(3),
                height: Some(3),
                transparent: true,
                truecolor: true,
                ..Default::default()
            };
            let mut stream = Ansi::new(Vec::new());
            if sub_blocks {
                print_sub_blocks(&mut stream, &img, &config).unwrap();
            } else {
                print_half_blocks(&mut stream, &img, &config).unwrap();
            }
            stream.into_inner()
        };

        for sub_blocks in [false, true] {
            let output = render(255, sub_blocks);
            assert!(std::str::from_utf8(&output)
                .unwrap()
                .contains("\x1b[38;2;0;0;0m"));
            assert_eq!(output, render(0, sub_blocks));
        }
    }

    #[test]
    fn test_block_printer_e2e() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::new(5, 4));
        let mut buf = Ansi::new(vec![]);

        let config = Config {
            truecolor: false,
            ..Default::default()
        };

        let (w, h) = print_half_blocks(&mut buf, &img, &config).unwrap();
        assert_eq!((w, h), (5, 2));

        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[1;1H\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\r\n\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\n"
        );
    }

    #[test]
    fn test_block_printer_e2e_transparent() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::new(5, 4));
        let mut buf = Ansi::new(vec![]);

        let config = Config {
            transparent: true,
            ..Default::default()
        };

        let (w, h) = print_half_blocks(&mut buf, &img, &config).unwrap();
        assert_eq!((w, h), (5, 2));

        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[1;1H\x1b[1C\x1b[1C\x1b[1C\x1b[1C\x1b[1C\x1b[0m\r\n\x1b[1C\x1b[1C\x1b[1C\x1b[1C\x1b[1C\x1b[0m\n"
        );
    }

    #[test]
    fn test_block_printer_e2e_odd_height() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::new(4, 3));
        let mut buf = Ansi::new(vec![]);

        let config = Config {
            truecolor: false,
            absolute_offset: false,
            ..Default::default()
        };
        let (w, h) = print_half_blocks(&mut buf, &img, &config).unwrap();
        assert_eq!((w, h), (4, 2));

        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\r\n\x1b[0m\x1b[38;5;241m▀\x1b[0m\x1b[38;5;247m▀\x1b[0m\x1b[38;5;241m▀\x1b[0m\x1b[38;5;247m▀\x1b[0m\n"
        );
    }

    #[test]
    fn half_block_cells_paint_only_the_visible_halves() {
        let top = Color::Rgb(15, 25, 35);
        let bottom = Color::Rgb(10, 20, 30);
        assert!(half_block_cell(None, None).is_none());
        for (top, bottom, glyph, fg, bg) in [
            (None, Some(bottom), '▄', bottom, None),
            (Some(top), None, '▀', top, None),
            (Some(top), Some(bottom), '▄', bottom, Some(top)),
        ] {
            let (character, colors) = half_block_cell(top, bottom).unwrap();
            assert_eq!(character, glyph);
            assert_eq!(colors.fg(), Some(&fg));
            assert_eq!(colors.bg().copied(), bg);
        }
    }

    #[test]
    fn sub_blocks_fit_tall_image_to_at_least_one_column() {
        let img = DynamicImage::new_rgb8(100, 1000);
        let config = Config {
            width: Some(80),
            height: Some(4),
            preserve_aspect_ratio: true,
            absolute_offset: false,
            ..Default::default()
        };
        let mut stream = Ansi::new(Vec::new());

        assert_eq!(
            print_sub_blocks(&mut stream, &img, &config).unwrap(),
            (1, 4)
        );
        assert_eq!(
            std::str::from_utf8(stream.get_ref())
                .unwrap()
                .lines()
                .count(),
            4
        );
    }

    #[test]
    fn sub_blocks_fill_the_requested_rows_for_odd_and_even_source_heights() {
        let (width, height) = (6, 3);
        let config = Config {
            width: Some(width),
            height: Some(height),
            ..Default::default()
        };
        let render = |image_height| {
            let img = DynamicImage::new_rgb8(8, image_height);
            let mut stream = Ansi::new(Vec::new());
            assert_eq!(
                print_sub_blocks(&mut stream, &img, &config).unwrap(),
                (width, height)
            );
            let output = std::str::from_utf8(stream.get_ref()).unwrap();
            assert_eq!(output.lines().count(), height as usize);
            assert_eq!(
                output.matches(LOWER_HALF_BLOCK).count(),
                (width * height) as usize
            );
            stream.into_inner()
        };
        assert_eq!(render(9), render(8));
    }
}
