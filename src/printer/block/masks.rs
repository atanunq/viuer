use super::maskers::GLYPHS;
use super::{pixel_rgb, terminal_color, MIN_VISIBLE_ALPHA};
use crate::Config;
use image::{Rgba, RgbaImage};
use std::sync::OnceLock;
use termcolor::Color;

// All palette boundaries fall on eighths of the cell, so eight samples per axis
// represent every mask exactly.
pub(super) const SUBPIXEL_ROWS: u32 = 8;
pub(super) const SUBPIXEL_COLUMNS: u32 = 8;
pub(super) const HALF_BLOCK_ROWS: u32 = SUBPIXEL_ROWS / 2;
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
            let (r, g, b) = pixel_rgb(y / HALF_BLOCK_ROWS, x / SUBPIXEL_COLUMNS, pixel, config);
            Rgba([r, g, b, 255])
        }
    });

    // Checkerboard blending makes every sample opaque. Only inspect alpha when
    // the caller wants transparency preserved.
    let opaque_totals = (!config.transparent || samples.iter().all(|pixel| pixel[3] == 255))
        .then(|| RgbTotals::from_samples(samples.iter()));

    // Fit colors in RGB and map only the winning pair to the terminal palette.
    let mut best = None;
    let mut best_score = f64::INFINITY;
    for mask in all_masks() {
        let (foreground, background, score) = if let Some(totals) = &opaque_totals {
            let foreground_totals =
                RgbTotals::from_samples(mask.foreground.iter().map(|&index| &samples[index]));
            // The mask partitions the cell, so the background needs no sample reads.
            let background_totals = totals.without(&foreground_totals);
            let (foreground, foreground_error) =
                foreground_totals.average_and_error(mask.foreground.len());
            let (background, background_error) =
                background_totals.average_and_error(mask.background.len());
            (foreground, background, foreground_error + background_error)
        } else {
            let foreground = color_avg(mask.foreground.iter().map(|&index| &samples[index]), true);
            let background = color_avg(mask.background.iter().map(|&index| &samples[index]), true);
            // Half blocks handle cells that need a transparent foreground or background.
            if foreground[3] < MIN_VISIBLE_ALPHA || background[3] < MIN_VISIBLE_ALPHA {
                continue;
            }
            let score = color_error(&samples, &mask.foreground, &foreground)
                + color_error(&samples, &mask.background, &background);
            (foreground, background, score)
        };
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

/// Average an 8×4 patch of the sub-block sample grid into one half-cell color.
/// `row` is measured in half cells.
pub(super) fn half_block_sample(
    samples: &RgbaImage,
    column: u32,
    row: u32,
    transparent: bool,
) -> Rgba<u8> {
    let x = column * SUBPIXEL_COLUMNS;
    let y = row * HALF_BLOCK_ROWS;
    color_avg(
        (0..SUBPIXEL_COLUMNS * HALF_BLOCK_ROWS).map(|index| {
            samples.get_pixel(x + index % SUBPIXEL_COLUMNS, y + index / SUBPIXEL_COLUMNS)
        }),
        transparent,
    )
}

/// Per-channel totals for scoring a group of opaque samples in one pass.
struct RgbTotals {
    sums: [u32; 3],
    squared_sums: [u32; 3],
}

impl RgbTotals {
    fn from_samples<'a>(samples: impl Iterator<Item = &'a Rgba<u8>>) -> Self {
        let mut totals = Self {
            sums: [0; 3],
            squared_sums: [0; 3],
        };
        for &Rgba([r, g, b, _]) in samples {
            for (channel, value) in [r, g, b].into_iter().map(u32::from).enumerate() {
                totals.sums[channel] += value;
                totals.squared_sums[channel] += value * value;
            }
        }
        totals
    }

    fn without(&self, subset: &Self) -> Self {
        Self {
            sums: std::array::from_fn(|channel| self.sums[channel] - subset.sums[channel]),
            squared_sums: std::array::from_fn(|channel| {
                self.squared_sums[channel] - subset.squared_sums[channel]
            }),
        }
    }

    /// Compute the same group error as `color_error` when every sample has alpha 255.
    fn average_and_error(&self, count: usize) -> (Rgba<u8>, f64) {
        let count = count as u32;
        let mut average = Rgba([0, 0, 0, 255]);
        let mut squared_error = 0;
        for channel in 0..3 {
            let sum = self.sums[channel];
            let mean = sum / count;
            average[channel] = mean as u8;
            // Expand sum((sample - mean)^2) to avoid a second pass over the samples.
            squared_error += self.squared_sums[channel] + count * mean * mean - 2 * mean * sum;
        }
        // For opaque samples, color_dist divides the RGB squared distance by 255 × 2.
        let mean_distance = f64::from(squared_error) / (f64::from(count) * 510.);
        (average, mean_distance * mean_distance)
    }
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

/// Average the samples assigned to one color. With a transparent background,
/// give RGB from nearly invisible samples less influence on the visible color.
fn color_avg<'a>(
    pixels: impl ExactSizeIterator<Item = &'a Rgba<u8>>,
    weight_by_alpha: bool,
) -> Rgba<u8> {
    let len = pixels.len() as u32;
    let mut r = 0;
    let mut g = 0;
    let mut b = 0;
    let mut a = 0;
    let mut total_weight = 0;
    for c in pixels {
        let alpha = u32::from(c[3]);
        let weight = if weight_by_alpha { alpha } else { 1 };
        r += u32::from(c[0]) * weight;
        g += u32::from(c[1]) * weight;
        b += u32::from(c[2]) * weight;
        a += alpha;
        total_weight += weight;
    }
    let divisor = total_weight.max(1);
    Rgba([
        (r / divisor) as u8,
        (g / divisor) as u8,
        (b / divisor) as u8,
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
    fn opaque_scores_match_the_sample_by_sample_scorer() {
        let samples: [Rgba<u8>; SAMPLE_COUNT] = std::array::from_fn(|index| {
            Rgba([
                (index * 17 + 3) as u8,
                (index * 37 + 5) as u8,
                (index * 63 + 11) as u8,
                255,
            ])
        });
        let totals = RgbTotals::from_samples(samples.iter());

        for mask in all_masks() {
            let foreground =
                RgbTotals::from_samples(mask.foreground.iter().map(|&index| &samples[index]));
            let background = totals.without(&foreground);
            for (group, indices) in [
                (&foreground, &mask.foreground),
                (&background, &mask.background),
            ] {
                let (average, error) = group.average_and_error(indices.len());
                assert_eq!(
                    average,
                    color_avg(indices.iter().map(|&index| &samples[index]), true)
                );
                let expected = color_error(&samples, indices, &average);
                assert!(
                    (error - expected).abs() <= expected.max(1.) * 1e-12,
                    "mask {}: {error} differs from {expected}",
                    mask.character
                );
            }
        }
    }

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
