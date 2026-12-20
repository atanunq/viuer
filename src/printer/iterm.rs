use crate::error::ViuResult;
use crate::printer::{adjust_offset, find_best_fit, Printer, ReadKey};
use crate::Config;
use base64::{engine::general_purpose, Engine};
use image::{DynamicImage, GenericImageView, ImageEncoder};
use std::io::Write;
use std::sync::LazyLock;

#[cfg(feature = "print-file")]
use std::{
    io::{BufReader, Read},
    path::Path,
};

#[allow(non_camel_case_types)]
#[derive(Debug)]
pub struct iTermPrinter;

static ITERM_SUPPORT: LazyLock<bool> = LazyLock::new(check_iterm_support);

/// Returns the terminal's support for the iTerm graphics protocol.
pub fn is_iterm_supported() -> bool {
    *ITERM_SUPPORT
}

// The Kitty cursor workaround is specific to iTerm2. LC_TERMINAL can identify
// it over SSH even when TERM_PROGRAM isn't forwarded.
pub(super) fn is_iterm_terminal() -> bool {
    ["TERM_PROGRAM", "LC_TERMINAL"]
        .into_iter()
        .any(|name| std::env::var(name).is_ok_and(|value| value.contains("iTerm")))
}

impl Printer for iTermPrinter {
    fn print(
        &self,
        _stdin: &impl ReadKey,
        stdout: &mut impl Write,
        img: &DynamicImage,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        let (width, height) = img.dimensions();

        // Transform the dynamic image to a PNG which can be given directly to iTerm
        let mut png_bytes: Vec<u8> = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png_bytes).write_image(
            img.as_bytes(),
            width,
            height,
            img.color().into(),
        )?;

        print_buffer(stdout, img, &png_bytes[..], config)
    }

    #[cfg(feature = "print-file")]
    fn print_from_file<P: AsRef<Path>>(
        &self,
        _stdin: &impl ReadKey,
        stdout: &mut impl Write,
        filename: P,
        config: &Config,
    ) -> ViuResult<(u32, u32)> {
        let file = std::fs::File::open(filename)?;

        // load the file content
        let mut buf_reader = BufReader::new(file);
        let mut file_content = Vec::new();
        buf_reader.read_to_end(&mut file_content)?;

        let img = image::load_from_memory(&file_content[..])?;
        print_buffer(stdout, &img, &file_content[..], config)
    }
}

/// This function requires both a DynamicImage, which is used to calculate dimensions,
/// and it's raw representation as a file, because that's the data iTerm needs to display it.
fn print_buffer(
    stdout: &mut impl Write,
    img: &DynamicImage,
    img_content: &[u8],
    config: &Config,
) -> ViuResult<(u32, u32)> {
    adjust_offset(stdout, config)?;

    let (w, h) = find_best_fit(
        img.dimensions(),
        config.width,
        config.height,
        config.preserve_aspect_ratio,
    );
    // When both dimensions are explicit, fill the requested rectangle even if it stretches the image.
    let preserve_aspect_ratio =
        u8::from(config.preserve_aspect_ratio || config.width.is_none() || config.height.is_none());

    writeln!(
        stdout,
        "\x1b]1337;File=inline=1;preserveAspectRatio={};size={};width={};height={}:{}\x07",
        preserve_aspect_ratio,
        img_content.len(),
        w,
        h,
        general_purpose::STANDARD.encode(img_content)
    )?;
    stdout.flush()?;

    Ok((w, h))
}

/// Check if the iTerm protocol can be used
fn check_iterm_support() -> bool {
    if is_iterm_terminal() {
        return true;
    }

    if let Ok(term) = std::env::var("TERM_PROGRAM") {
        if term.contains("WezTerm")
            || term.contains("mintty")
            || term.contains("rio")
            || term.contains("WarpTerminal")
        {
            return true;
        }
    }
    if let Ok(lc_term) = std::env::var("LC_TERMINAL") {
        if lc_term.contains("WezTerm") || lc_term.contains("mintty") || lc_term.contains("rio") {
            return true;
        }
    }

    // Konsole does not have "TERM_PROGRAM" and only has "TERM=xterm-256color", which is too generic
    // but in exchange, there is the following Konsole-only environment variable with which we can detect it
    if let Ok(version) = std::env::var("KONSOLE_VERSION") {
        if !version.is_empty() {
            return true;
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use crate::printer::TestKeys;

    use super::*;
    use image::GenericImage;

    #[test]
    fn test_print_with_explicit_width_and_height() {
        let img = DynamicImage::new_rgba8(2, 2);
        let config = Config {
            width: Some(12),
            height: Some(4),
            ..Default::default()
        };
        let mut output = Vec::new();

        assert_eq!(
            iTermPrinter
                .print(&TestKeys::new(&[]), &mut output, &img, &config)
                .unwrap(),
            (12, 4)
        );
        let output = std::str::from_utf8(&output).unwrap();
        assert!(output.contains(";preserveAspectRatio=0;"));
        assert!(output.contains(";width=12;height=4:"));
    }

    #[test]
    fn test_print_with_aspect_ratio_bounds() {
        let img = DynamicImage::new_rgba8(20, 20);
        let config = Config {
            width: Some(12),
            height: Some(4),
            preserve_aspect_ratio: true,
            ..Default::default()
        };
        let mut output = Vec::new();

        assert_eq!(
            iTermPrinter
                .print(&TestKeys::new(&[]), &mut output, &img, &config)
                .unwrap(),
            (8, 4)
        );
        let output = std::str::from_utf8(&output).unwrap();
        assert!(output.contains(";preserveAspectRatio=1;"));
        assert!(output.contains(";width=8;height=4:"));
    }

    #[test]
    fn test_print_e2e() {
        let mut img = DynamicImage::ImageRgba8(image::RgbaImage::new(2, 3));
        img.put_pixel(1, 2, image::Rgba([2, 4, 6, 8]));

        let config = Config {
            x: 4,
            y: 3,
            ..Default::default()
        };
        let mut vec = Vec::new();

        let stdin = TestKeys::new(&[]);

        assert_eq!(
            iTermPrinter.print(&stdin, &mut vec, &img, &config).unwrap(),
            (2, 2)
        );
        assert_eq!(std::str::from_utf8(&vec).unwrap(), "\x1b[4;5H\x1b]1337;File=inline=1;preserveAspectRatio=1;size=95;width=2;height=2:iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAJklEQVR4AQEbAOT/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAACBAYIAEMAFdTlTsEAAAAASUVORK5CYII=\x07\n");
    }
}
