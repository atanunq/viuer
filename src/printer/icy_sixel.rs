use super::{adjust_offset, find_best_fit, Printer, ReadKey};
use icy_sixel::SixelImage;
use image::{imageops::FilterType, GenericImageView};

const FALLBACK_CELL_WIDTH: u32 = 10;
const FALLBACK_CELL_HEIGHT: u32 = 20;

/// Get cell dimensions in pixels, falling back if the terminal cannot report them.
fn terminal_cell_size() -> (u32, u32) {
    crossterm::terminal::window_size()
        .map(|size| cell_pixel_size(size.columns, size.rows, size.width, size.height))
        .unwrap_or((FALLBACK_CELL_WIDTH, FALLBACK_CELL_HEIGHT))
}

/// Derive pixels per cell; incomplete or zero-sized reports use the fallback dimensions.
fn cell_pixel_size(columns: u16, rows: u16, width: u16, height: u16) -> (u32, u32) {
    if columns == 0 || rows == 0 || width == 0 || height == 0 {
        return (FALLBACK_CELL_WIDTH, FALLBACK_CELL_HEIGHT);
    }

    let cell_width = width / columns;
    let cell_height = height / rows;
    if cell_width == 0 || cell_height == 0 {
        return (FALLBACK_CELL_WIDTH, FALLBACK_CELL_HEIGHT);
    }

    (u32::from(cell_width), u32::from(cell_height))
}

#[derive(Debug)]
pub struct IcySixelPrinter;

impl Printer for IcySixelPrinter {
    fn print(
        &self,
        _stdin: &impl ReadKey,
        stdout: &mut impl std::io::Write,
        img: &image::DynamicImage,
        config: &crate::Config,
    ) -> crate::ViuResult<(u32, u32)> {
        let (w, h) = find_best_fit(
            img.dimensions(),
            config.width,
            config.height,
            config.preserve_aspect_ratio,
        );
        let (cell_width, cell_height) = terminal_cell_size();
        let resized_img = img.resize_exact(w * cell_width, h * cell_height, FilterType::Triangle);

        let (width, height) = resized_img.dimensions();

        let rgba = resized_img.to_rgba8();
        let raw = rgba.as_raw();

        adjust_offset(stdout, config)?;

        let sixel_img = SixelImage::from_rgba(raw.to_vec(), width as usize, height as usize);
        let sixel_img = sixel_img
            .encode()
            .map_err(|e| crate::ViuError::IcySixelError(format!("{e}")))?;

        writeln!(stdout, "{sixel_img}")?;
        stdout.flush()?;

        Ok((w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        cell_pixel_size, terminal_cell_size, IcySixelPrinter, FALLBACK_CELL_HEIGHT,
        FALLBACK_CELL_WIDTH,
    };
    use crate::printer::{Printer, TestKeys};
    use crate::Config;
    use image::DynamicImage;

    #[test]
    fn test_derive_cell_size_from_terminal_pixels() {
        assert_eq!(cell_pixel_size(80, 24, 640, 480), (8, 20));
    }

    #[test]
    fn test_fall_back_when_terminal_dimensions_are_missing() {
        assert_eq!(
            cell_pixel_size(80, 24, 0, 0),
            (FALLBACK_CELL_WIDTH, FALLBACK_CELL_HEIGHT)
        );
        assert_eq!(
            cell_pixel_size(0, 24, 640, 480),
            (FALLBACK_CELL_WIDTH, FALLBACK_CELL_HEIGHT)
        );
    }

    #[test]
    fn test_print_sixel() {
        let stdin = TestKeys::new(&[]);
        let mut stdout = Vec::new();
        let img = DynamicImage::new_rgba8(2, 2);
        let config = Config {
            width: Some(2),
            height: Some(2),
            absolute_offset: false,
            ..Default::default()
        };

        IcySixelPrinter
            .print(&stdin, &mut stdout, &img, &config)
            .unwrap();

        let output = String::from_utf8(stdout).unwrap();

        let (cell_width, _) = terminal_cell_size();
        let expected_prefix = format!("\u{1b}P9;1;0q\"1;1;{};", 2 * cell_width);

        // The raster height depends on the terminal's reported cell size.
        assert!(output.starts_with(&expected_prefix));
        assert!(output.ends_with("-----\u{1b}\\\n"));
    }
}
