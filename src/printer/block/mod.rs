mod maskers;
mod masks;

use crate::error::{ViuError, ViuResult};
use crate::printer::{adjust_offset, find_best_fit, Printer, ReadKey};
use crate::Config;

use ansi_colours::ansi256_from_rgb;
use image::{imageops::FilterType, DynamicImage, GenericImageView, Rgba};
use std::io::Write;
use termcolor::{BufferedStandardStream, Color, ColorChoice, ColorSpec, WriteColor};

use self::masks::{choose_mask_and_colors, SUBPIXEL_COLUMNS, SUBPIXEL_ROWS};
use crossterm::cursor::MoveRight;
use crossterm::execute;

const UPPER_HALF_BLOCK: char = '▀';
const LOWER_HALF_BLOCK: char = '▄';

const CHECKERBOARD_BACKGROUND_LIGHT: (u8, u8, u8) = (153, 153, 153);
const CHECKERBOARD_BACKGROUND_DARK: (u8, u8, u8) = (102, 102, 102);

#[derive(Debug)]
pub struct BlockPrinter;

impl Printer for BlockPrinter {
    fn print(
        &self,
        _stdin: &impl ReadKey,
        // TODO: The provided object is not used because termcolor needs an implementation of the WriteColor trait
        _stdout: &mut impl Write,
        img: &DynamicImage,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        let mut stream = BufferedStandardStream::stdout(ColorChoice::Always);
        print_to_writecolor(&mut stream, img, config)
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
/// glyph. Keep a second, two-samples-per-cell image for cells that need the
/// half-block renderer. Return the number of columns and rows printed.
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
    let (width, rows) = find_best_fit(img, config.width, config.height);
    let sample_width = width
        .checked_mul(SUBPIXEL_COLUMNS)
        .filter(|&width| width > 0)
        .ok_or_else(sample_size_error)?;
    // Keep an odd source image's final half row consistent with the half-block renderer.
    let sample_height = rows
        .checked_mul(SUBPIXEL_ROWS)
        .filter(|&height| height > 0)
        .ok_or_else(sample_size_error)?
        - (img.height() % 2) * (SUBPIXEL_ROWS / 2);
    let half_block_height = sample_height / (SUBPIXEL_ROWS / 2);
    let halves = img
        .resize_exact(width, half_block_height, FilterType::CatmullRom)
        .into_rgba8();
    let samples = img
        .resize_exact(sample_width, sample_height, FilterType::Triangle)
        .into_rgba8();

    // adjust with x=0 and handle horizontal offset entirely below
    adjust_offset(stdout, &Config { x: 0, ..*config })?;

    for row in 0..rows {
        let y = row * 2;
        let upper_half_only = y + 1 == half_block_height;
        if config.x > 0 {
            execute!(stdout, MoveRight(config.x))?;
        }
        for x in 0..width {
            let mut colors = ColorSpec::new();
            if !upper_half_only {
                if let Some((character, foreground, background)) = choose_mask_and_colors(
                    &samples,
                    x * SUBPIXEL_COLUMNS,
                    row * SUBPIXEL_ROWS,
                    config,
                ) {
                    colors.set_fg(Some(foreground)).set_bg(Some(background));
                    stdout.set_color(&colors)?;
                    write!(stdout, "{character}")?;
                    continue;
                }
            }

            colors.set_bg(half_block_color((x, y, halves.get_pixel(x, y)), config));
            if !upper_half_only {
                colors.set_fg(half_block_color(
                    (x, y + 1, halves.get_pixel(x, y + 1)),
                    config,
                ));
            }
            write_colored_character(stdout, &colors, upper_half_only)?;
        }
        if row + 1 < rows {
            stdout.reset()?;
            writeln!(stdout, "\r")?;
        }
    }
    // Advance to the line after the image without inserting an extra blank row.
    stdout.reset()?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok((width, rows))
}

/// Render the image as two vertical color samples per terminal cell.
fn print_to_writecolor(
    stdout: &mut impl WriteColor,
    img: &DynamicImage,
    config: &Config,
) -> ViuResult<(u32, u32)> {
    // adjust with x=0 and handle horizontal offset entirely below
    adjust_offset(stdout, &Config { x: 0, ..*config })?;

    // resize the image so that it fits in the constraints, if any
    let img = super::resize(img, config.width, config.height);
    let (width, height) = img.dimensions();

    let mut row_color_buffer: Vec<ColorSpec> = vec![ColorSpec::new(); width as usize];
    let img_buffer = img.to_rgba8(); //TODO: Can conversion be avoided?

    for (curr_row, img_row) in img_buffer.enumerate_rows() {
        let is_even_row = curr_row % 2 == 0;
        let is_last_row = curr_row == height - 1;

        // move right if x offset is specified
        if config.x > 0 && (!is_even_row || is_last_row) {
            execute!(stdout, MoveRight(config.x))?;
        }

        for pixel in img_row {
            // choose the half block's color
            let color = half_block_color((pixel.0, curr_row, pixel.2), config);

            // Even rows modify the background, odd rows the foreground
            // because lower half blocks are used by default
            let colorspec = &mut row_color_buffer[pixel.0 as usize];
            if is_even_row {
                colorspec.set_bg(color);
                if is_last_row {
                    write_colored_character(stdout, colorspec, true)?;
                }
            } else {
                colorspec.set_fg(color);
                write_colored_character(stdout, colorspec, false)?;
            }
        }

        if !is_even_row && !is_last_row {
            stdout.reset()?;
            writeln!(stdout, "\r")?;
        }
    }

    stdout.reset()?;
    writeln!(stdout)?;
    stdout.flush()?;

    Ok((width, height / 2 + height % 2))
}

/// Draw a half-block cell. Choose which half the glyph covers so any transparent
/// half remains unpainted; skip the cell entirely when neither half has a color.
fn write_colored_character(
    stdout: &mut impl WriteColor,
    c: &ColorSpec,
    is_last_row: bool,
) -> ViuResult {
    let out_color;
    let mut new_color;
    let out_char;
    // On the last row use upper blocks and leave the bottom half empty (transparent)
    if is_last_row {
        new_color = ColorSpec::new();
        if let Some(bg) = c.bg() {
            new_color.set_fg(Some(*bg));
            out_char = UPPER_HALF_BLOCK;
        } else {
            execute!(stdout, MoveRight(1))?;
            return Ok(());
        }
        out_color = &new_color;
    } else {
        match (c.fg(), c.bg()) {
            (None, None) => {
                // completely transparent
                execute!(stdout, MoveRight(1))?;
                return Ok(());
            }
            (Some(bottom), None) => {
                // only top transparent
                new_color = ColorSpec::new();
                new_color.set_fg(Some(*bottom));
                out_color = &new_color;
                out_char = LOWER_HALF_BLOCK;
            }
            (None, Some(top)) => {
                // only bottom transparent
                new_color = ColorSpec::new();
                new_color.set_fg(Some(*top));
                out_color = &new_color;
                out_char = UPPER_HALF_BLOCK;
            }
            (Some(_top), Some(_bottom)) => {
                // both parts have a color
                out_color = c;
                out_char = LOWER_HALF_BLOCK;
            }
        }
    }
    stdout.set_color(out_color)?;
    write!(stdout, "{}", out_char)?;

    Ok(())
}

/// A fully transparent sample has no terminal color in transparent mode.
fn half_block_color((col, row, pixel): (u32, u32, &Rgba<u8>), config: &Config) -> Option<Color> {
    if config.transparent && pixel[3] == 0 {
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

#[inline(always)]
/// Preserve RGB when truecolor is enabled; otherwise map to the ANSI 256-color palette.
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
    ((fg as u16 + bg as u16 * (255u16 - alpha as u16)) / 255) as _
}

#[inline(always)]
/// Blend against the checkerboard when transparency is disabled. The coordinates
/// are in half-block samples so both renderers use the same checkerboard pattern.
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
    // Note: truecolor is not supported in CI. Hence, it should be disabled when writing the tests

    #[test]
    fn test_block_printer_e2e() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::new(5, 4));
        let mut buf = Ansi::new(vec![]);

        let config = Config {
            truecolor: false,
            ..Default::default()
        };

        let (w, h) = print_to_writecolor(&mut buf, &img, &config).unwrap();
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

        let (w, h) = print_to_writecolor(&mut buf, &img, &config).unwrap();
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
        let (w, h) = print_to_writecolor(&mut buf, &img, &config).unwrap();
        assert_eq!((w, h), (4, 2));

        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\x1b[38;5;247m\x1b[48;5;241m▄\x1b[0m\x1b[38;5;241m\x1b[48;5;247m▄\x1b[0m\r\n\x1b[0m\x1b[38;5;241m▀\x1b[0m\x1b[38;5;247m▀\x1b[0m\x1b[38;5;241m▀\x1b[0m\x1b[38;5;247m▀\x1b[0m\n"
        );
    }

    #[test]
    fn test_write_colored_char_only_fg() {
        let mut buf = Ansi::new(vec![]);
        let mut c = ColorSpec::new();

        c.set_fg(Some(Color::Rgb(10, 20, 30)));

        write_colored_character(&mut buf, &c, false).unwrap();
        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;2;10;20;30m▄"
        );
    }

    #[test]
    fn test_write_colored_char_only_bg() {
        let mut buf = Ansi::new(vec![]);
        let mut c = ColorSpec::new();

        c.set_bg(Some(Color::Rgb(50, 60, 70)));

        write_colored_character(&mut buf, &c, false).unwrap();
        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;2;50;60;70m▀"
        );
    }

    #[test]
    fn test_write_colored_char_fg_and_bg() {
        let mut buf = Ansi::new(vec![]);
        let mut c = ColorSpec::new();

        c.set_fg(Some(Color::Rgb(10, 20, 30)));
        c.set_bg(Some(Color::Rgb(15, 25, 35)));

        write_colored_character(&mut buf, &c, false).unwrap();
        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;2;10;20;30m\x1b[48;2;15;25;35m▄"
        );
    }

    #[test]
    fn test_write_colored_char_no_color() {
        let mut buf = Ansi::new(vec![]);
        let c = ColorSpec::new();

        write_colored_character(&mut buf, &c, false).unwrap();
        // expect to print nothing, just move cursor to the right
        assert_eq!(std::str::from_utf8(buf.get_ref()).unwrap(), "\x1b[1C");
    }

    #[test]
    fn test_write_colored_char_last_row_bg() {
        let mut buf = Ansi::new(vec![]);
        let mut c = ColorSpec::new();

        c.set_bg(Some(Color::Rgb(10, 20, 30)));

        write_colored_character(&mut buf, &c, true).unwrap();
        assert_eq!(
            std::str::from_utf8(buf.get_ref()).unwrap(),
            "\x1b[0m\x1b[38;2;10;20;30m▀"
        );
    }

    #[test]
    fn test_write_colored_char_last_row_no_bg() {
        let mut buf = Ansi::new(vec![]);
        let mut c = ColorSpec::new();

        // test with no color
        write_colored_character(&mut buf, &c, true).unwrap();
        assert_eq!(std::str::from_utf8(buf.get_ref()).unwrap(), "\x1b[1C");

        c.set_fg(Some(Color::Rgb(10, 20, 30)));

        // test with fg (unusual case)
        let mut buf = Ansi::new(vec![]);
        write_colored_character(&mut buf, &c, true).unwrap();
        assert_eq!(std::str::from_utf8(buf.get_ref()).unwrap(), "\x1b[1C");
    }

    #[test]
    fn test_sub_block_render_height_matches_output() {
        let (width, height) = (6, 3);
        let config = Config {
            width: Some(width),
            height: Some(height),
            ..Default::default()
        };
        for image_height in [8, 9] {
            let img = DynamicImage::new_rgb8(8, image_height);
            let mut stream = Ansi::new(Vec::new());
            assert_eq!(
                print_sub_blocks(&mut stream, &img, &config).unwrap(),
                (width, height)
            );
            let output = std::str::from_utf8(stream.get_ref()).unwrap();
            assert_eq!(output.lines().count(), height as usize);
            assert_eq!(output.contains(UPPER_HALF_BLOCK), image_height % 2 == 1);
        }
    }
}
