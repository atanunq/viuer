use super::maskers::GLYPHS;
use super::{pixel_rgb, terminal_color};
use crate::Config;
use image::{Rgba, RgbaImage};
use std::sync::OnceLock;
use termcolor::Color;

// All palette boundaries fall on eighths of the cell, so eight samples per axis
// represent every mask exactly.
pub(super) const SUBPIXEL_ROWS: u32 = 8;
pub(super) const SUBPIXEL_COLUMNS: u32 = 8;
const SAMPLE_COUNT: usize = (SUBPIXEL_ROWS * SUBPIXEL_COLUMNS) as usize;

/// A glyph's foreground and background positions in the cell's row-major sample array.
struct Mask {
    character: char,
    foreground: Vec<usize>,
    background: Vec<usize>,
}

/// Build the glyph masks once. The sample positions depend only on the glyph shape,
/// so they can be reused across cells, images, and animation frames.
fn all_masks() -> &'static [Mask] {
    static MASKS: OnceLock<Vec<Mask>> = OnceLock::new();
    MASKS.get_or_init(|| {
        GLYPHS
            .iter()
            .filter_map(|(character, shape)| {
                let (foreground, background): (Vec<_>, Vec<_>) =
                    (0..SAMPLE_COUNT).partition(|&index| {
                        let columns = SUBPIXEL_COLUMNS as usize;
                        shape.covers(index / columns, index % columns)
                    });
                // Fitting two colors requires at least one sample in each group.
                if foreground.is_empty() || background.is_empty() {
                    return None;
                }
                Some(Mask {
                    character: *character,
                    foreground,
                    background,
                })
            })
            .collect()
    })
}

/// Find the glyph and two colors that best approximate one complete 8×8 cell.
/// The offsets locate the cell's top-left sample in the resized image. If no mask
/// can be drawn with two opaque colors, the caller falls back to half blocks.
pub(super) fn choose_mask_and_colors(
    img: &RgbaImage,
    x_offset: u32,
    y_offset: u32,
    config: &Config,
) -> Option<(char, Color, Color)> {
    // Read the cell once so every candidate can reuse the same samples.
    let samples: [Rgba<u8>; SAMPLE_COUNT] = std::array::from_fn(|index| {
        let x = x_offset + index as u32 % SUBPIXEL_COLUMNS;
        let y = y_offset + index as u32 / SUBPIXEL_COLUMNS;
        let pixel = img.get_pixel(x, y);
        if config.transparent {
            *pixel
        } else {
            // Use the same checkerboard coordinates as the half-block renderer.
            let (r, g, b) = pixel_rgb(y / (SUBPIXEL_ROWS / 2), x / SUBPIXEL_COLUMNS, pixel, config);
            Rgba([r, g, b, 255])
        }
    });

    let mut best = None;
    let mut best_score = f64::INFINITY;
    for mask in all_masks() {
        let foreground = color_avg(&samples, &mask.foreground);
        let background = color_avg(&samples, &mask.background);
        // Half blocks handle cells that need a transparent foreground or background.
        if foreground[3] < 128 || background[3] < 128 {
            continue;
        }
        let score = color_error(&samples, &mask.foreground, &foreground)
            + color_error(&samples, &mask.background, &background);
        if score < best_score {
            best = Some((mask.character, foreground, background));
            best_score = score;
            // No later glyph can improve on a perfect match.
            if score == 0. {
                break;
            }
        }
    }

    let (character, foreground, background) = best?;
    let color = |pixel: Rgba<u8>| terminal_color((pixel[0], pixel[1], pixel[2]), config.truecolor);
    Some((character, color(foreground), color(background)))
}

/// Measure the difference between a sample and its group's average.
/// RGB matters less when either color is transparent, but differences in opacity
/// still count toward the error.
fn color_dist(c1: &Rgba<u8>, c2: &Rgba<u8>) -> f64 {
    let r = c1[0] as f64 - c2[0] as f64;
    let g = c1[1] as f64 - c2[1] as f64;
    let b = c1[2] as f64 - c2[2] as f64;
    let a = c1[3] as f64 - c2[3] as f64;
    let aa = std::cmp::min(c1[3], c2[3]) as f64 / 2. / 255.;
    (r * r / 255. + g * g / 255. + b * b / 255.) * aa + a * a * 3.
}

/// Find the single color that represents one side of the glyph. The cached indices
/// let us average just that group's samples without copying them into another list.
fn color_avg(samples: &[Rgba<u8>], indices: &[usize]) -> Rgba<u8> {
    let mut r = 0;
    let mut g = 0;
    let mut b = 0;
    let mut a = 0;
    for &index in indices {
        let c = samples[index];
        r += c[0] as u32;
        g += c[1] as u32;
        b += c[2] as u32;
        a += c[3] as u32;
    }
    let len = indices.len() as u32;
    Rgba([
        (r / len) as u8,
        (g / len) as u8,
        (b / len) as u8,
        (a / len) as u8,
    ])
}

/// Score how much detail is lost when one color replaces a glyph's foreground or
/// background samples. Taking the mean lets small and large groups contribute on
/// the same scale; squaring it penalizes groups that fit especially poorly.
fn color_error(samples: &[Rgba<u8>], indices: &[usize], average: &Rgba<u8>) -> f64 {
    let mean_distance = indices
        .iter()
        .map(|&index| color_dist(&samples[index], average))
        .sum::<f64>()
        / indices.len() as f64;
    mean_distance * mean_distance
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_single_sample_row_as_a_lower_eighth_block() {
        let foreground = Rgba([255, 0, 0, 255]);
        let background = Rgba([0, 0, 255, 255]);
        let img = RgbaImage::from_fn(8, 8, |_, y| if y == 7 { foreground } else { background });
        let config = Config {
            truecolor: true,
            ..Default::default()
        };
        assert_eq!(
            choose_mask_and_colors(&img, 0, 0, &config),
            Some(('▁', Color::Rgb(255, 0, 0), Color::Rgb(0, 0, 255)))
        );
    }

    #[test]
    fn chooses_quadrants_and_respects_the_terminal_palette() {
        let img = RgbaImage::from_fn(SUBPIXEL_COLUMNS, SUBPIXEL_ROWS, |x, y| {
            if (x < SUBPIXEL_COLUMNS / 2) == (y < SUBPIXEL_ROWS / 2) {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        let config = Config {
            truecolor: false,
            ..Default::default()
        };
        let (character, foreground, background) =
            choose_mask_and_colors(&img, 0, 0, &config).unwrap();
        assert_eq!(character, '▚');
        assert!(matches!(foreground, Color::Ansi256(_)));
        assert!(matches!(background, Color::Ansi256(_)));
    }
}
