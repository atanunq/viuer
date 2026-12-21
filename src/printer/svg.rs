use super::{cell_dimensions, find_best_fit_with_window, window_with_cell_dimensions};
use crate::config::Config;
use crate::error::{ViuError, ViuResult};
use crossterm::terminal::WindowSize;
use image::DynamicImage;
use std::path::Path;

/// Load an SVG image from a file and convert it to a DynamicImage.
///
/// Fit the SVG to the configured dimensions or available terminal space in cells,
/// then use `config.svg_pixels_per_cell` to set the rasterization bounds.
pub(super) fn try_load_svg_image<P: AsRef<Path>>(
    filename: P,
    config: &Config,
) -> ViuResult<DynamicImage> {
    let tree = {
        let mut opt = resvg::usvg::Options::default();
        opt.fontdb_mut().load_system_fonts();

        let svg_data = std::fs::read(&filename)?;

        resvg::usvg::Tree::from_data(&svg_data, &opt)?
    };

    rasterize_svg(&tree, config, window_with_cell_dimensions().as_ref())
}

fn rasterize_svg(
    tree: &resvg::usvg::Tree,
    config: &Config,
    window: Option<&WindowSize>,
) -> ViuResult<DynamicImage> {
    // The `resvg` crate guesses the SVG size based on `height`, `width` and `viewBox`
    // attributes. If none of them are present (or if just the percentages are present),
    // the SVG size defaults to 100x100.
    // This resolution can be too low, so we use `config.svg_pixels_per_cell` to determine
    // the target size in pixels based on the desired resolution in pixels per cell as well as
    // the desired size in cells (`config.width` and/or `config.height`) or the terminal size.
    let svg_size = tree.size().to_int_size();
    let (target_width_cells, target_height_cells) = find_best_fit_with_window(
        (svg_size.width(), svg_size.height()),
        config.width,
        config.height,
        config.preserve_aspect_ratio,
        window,
    );

    // Use the same cell shape for both fitting and raster bounds, including the 2:1 fallback.
    let cell_height_per_width = window.map_or(2.0, |window| {
        let (width, height) = cell_dimensions(window);
        height / width
    });
    let pixels_per_cell = f64::from(config.svg_pixels_per_cell);
    let target_width_px = f64::from(target_width_cells) * pixels_per_cell;
    let target_height_px = f64::from(target_height_cells) * pixels_per_cell * cell_height_per_width;

    // Cell rounding or explicit dimensions can still produce bounds that don't match the SVG.
    // Use one scale to fit within those bounds without stretching.
    let svg_width = f64::from(svg_size.width());
    let svg_height = f64::from(svg_size.height());
    let scale = (target_width_px / svg_width).min(target_height_px / svg_height);
    let target_width_px = (svg_width * scale) as u32;
    let target_height_px = (svg_height * scale) as u32;

    // Create pixmap with the calculated dimensions
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(target_width_px, target_height_px).ok_or_else(|| {
            ViuError::SVGProcessingError("Failed to create pixmap for SVG".to_owned())
        })?;

    // Render the SVG into the pixmap
    let scale = scale as f32;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    // Convert the pixmap data to a DynamicImage
    let rgba = pixmap.data().to_vec();
    let img = DynamicImage::ImageRgba8(
        image::RgbaImage::from_raw(target_width_px, target_height_px, rgba).ok_or_else(|| {
            ViuError::SVGProcessingError(format!(
                "Failed to convert SVG to image (dimensions: {}x{})",
                target_width_px, target_height_px
            ))
        })?,
    );

    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn svg_file_rasterizes_at_configured_resolution() {
        let mut svg = tempfile::Builder::new().suffix(".svg").tempfile().unwrap();
        svg.write_all(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4">
                  <rect width="4" height="4" fill="red"/>
                </svg>"#,
        )
        .unwrap();
        let config = Config {
            width: Some(4),
            height: Some(1),
            svg_pixels_per_cell: 3,
            ..Default::default()
        };

        let pixels = try_load_svg_image(svg.path(), &config)
            .unwrap()
            .into_rgba8();

        assert_eq!(pixels.dimensions(), (12, 6));
        assert_eq!(pixels.get_pixel(3, 3).0, [255, 0, 0, 255]);
        assert_eq!(pixels.get_pixel(9, 3).0, [0, 0, 0, 0]);
    }

    #[test]
    fn svg_rasterization_uses_measured_cell_proportions() {
        let tree = resvg::usvg::Tree::from_data(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 320">
                  <rect width="320" height="320" fill="red"/>
                </svg>"#,
            &resvg::usvg::Options::default(),
        )
        .unwrap();
        let window = WindowSize {
            columns: 80,
            rows: 25,
            width: 800,
            height: 1000,
        };
        let config = Config {
            svg_pixels_per_cell: 4,
            ..Default::default()
        };

        let pixels = rasterize_svg(&tree, &config, Some(&window))
            .unwrap()
            .into_rgba8();

        // An 80×20-cell fit is physically square when cells are 10×40 pixels.
        assert_eq!(pixels.dimensions(), (320, 320));
        assert_eq!(pixels.get_pixel(319, 319).0, [255, 0, 0, 255]);
    }

    #[test]
    fn malformed_svg_returns_processing_error() {
        let mut svg = tempfile::Builder::new().suffix(".svg").tempfile().unwrap();
        svg.write_all(b"<svg").unwrap();

        let error = try_load_svg_image(svg.path(), &Config::default()).unwrap_err();

        assert!(matches!(error, ViuError::SVGProcessingError(_)));
    }
}
