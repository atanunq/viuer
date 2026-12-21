use crate::error::ViuResult;
use crate::printer::read_key::{read_through_dsr, RawModeGuard, DSR_QUERY, DSR_REPLY};
use crate::printer::{adjust_offset, find_best_fit, Printer, ReadKey};
use crate::Config;
use base64::{engine::general_purpose, Engine};
use console::Term;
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

fn query_iterm(
    stdin: &impl ReadKey,
    stdout: &mut impl Write,
    query: &str,
) -> ViuResult<Option<String>> {
    // The DSR marks the end of the reply even if the terminal ignores the OSC query.
    // Reading still depends on the terminal answering the DSR.
    write!(stdout, "\x1b]1337;{query}\x1b\\{DSR_QUERY}")?;
    stdout.flush()?;

    let (response, _) = read_through_dsr(stdin);
    let prefix = format!("\x1b]1337;{query}=");
    let payload = response
        .strip_suffix(DSR_REPLY)
        .and_then(|reply| reply.strip_prefix(&prefix))
        .and_then(|reply| {
            reply
                .strip_suffix("\x1b\\")
                .or_else(|| reply.strip_suffix('\x07'))
        });
    Ok(payload.map(str::to_owned))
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

    if std::env::var("TERM_FEATURES").is_ok_and(|features| term_features_support_iterm(&features)) {
        return true;
    }

    probe_iterm_support()
}

fn term_features_support_iterm(features: &str) -> bool {
    // The feature string ends at the first non-alphanumeric character.
    let codes = features
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or_default();

    // The spec uses F for both FOCUS_REPORTING and FILE. iTerm2 emits one F for
    // each, so a single F is ambiguous and should leave detection to the probes.
    codes
        .match_indices('F')
        .filter(|(index, _)| matches!(codes.as_bytes().get(index + 1), None | Some(b'A'..=b'Z')))
        .nth(1)
        .is_some()
}

/// Probe terminals that aren't recognized by their environment variables.
///
/// [Terminal Feature Reporting](https://iterm2.com/feature-reporting/) defines
/// both `TERM_FEATURES`, checked before probing, and the `OSC 1337;Capabilities` query.
/// See [Report Cell Size](https://iterm2.com/documentation-escape-codes.html#report-cell-size)
/// for the fallback query.
fn probe_iterm_support() -> bool {
    let term = Term::stdout();
    if !term.is_term() {
        return false;
    }

    // Keep terminal replies from being echoed while the probes are read.
    let Ok(_raw_mode) = RawModeGuard::new() else {
        return false;
    };

    let mut stdout = std::io::stdout();
    // ReportCellSize is a fallback heuristic for terminals without Capabilities.
    query_iterm(&term, &mut stdout, "Capabilities")
        .is_ok_and(|reply| reply.is_some_and(|features| features.contains('F')))
        || query_iterm(&term, &mut stdout, "ReportCellSize")
            .is_ok_and(|reply| reply.is_some_and(|size| !size.is_empty()))
}

#[cfg(test)]
mod tests {
    use crate::printer::TestKeys;

    use super::*;
    use console::Key;
    use image::GenericImage;

    #[test]
    fn term_features_detects_file_and_focus_codes() {
        assert!(term_features_support_iterm("T3LrFBGsSxFP"));
        assert!(term_features_support_iterm("FF"));
        assert!(term_features_support_iterm("FF;future extension"));
    }

    #[test]
    fn term_features_ignores_ambiguous_or_unrelated_codes() {
        for features in ["", "T3LrSx", "T3FSx", "FFo", "FF12", "F;F"] {
            assert!(!term_features_support_iterm(features), "{features:?}");
        }
    }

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

    #[test]
    fn capabilities_iterm2_should_reply() {
        let mut vec = Vec::new();
        let mut test_data = vec![Key::UnknownEscSeq(vec![']'])];
        test_data.extend("1337;Capabilities=T3LrFSx".chars().map(Key::Char));
        test_data.extend([
            Key::UnknownEscSeq(vec!['\\']),
            Key::UnknownEscSeq(vec!['[']),
            Key::Char('0'),
            Key::Char('n'),
        ]);
        let test_response = TestKeys::new(&test_data);

        assert_eq!(
            query_iterm(&test_response, &mut vec, "Capabilities")
                .unwrap()
                .as_deref(),
            Some("T3LrFSx")
        );
        let stdout = std::str::from_utf8(&vec).unwrap();

        assert_eq!(stdout, "\x1b]1337;Capabilities\x1b\\\x1b[5n");
        assert!(test_response.reached_end());
    }

    #[test]
    fn capabilities_should_handle_no_reply() {
        let mut vec = Vec::new();

        let test_data = [
            // DSR
            Key::UnknownEscSeq(['[', '0', 'n'].into()),
        ];
        let test_response = TestKeys::new(&test_data);

        assert_eq!(
            query_iterm(&test_response, &mut vec, "Capabilities").unwrap(),
            None
        );
        let stdout = std::str::from_utf8(&vec).unwrap();

        assert_eq!(stdout, "\x1b]1337;Capabilities\x1b\\\x1b[5n");
        assert!(test_response.reached_end());
    }

    #[test]
    fn reportcellsize_iterm2_should_reply() {
        // output captured on konsole 25.08.1
        let mut vec = Vec::new();

        let mut test_data = vec![Key::UnknownEscSeq(vec![']'])];
        test_data.extend("1337;ReportCellSize=15.0;1.0\x07".chars().map(Key::Char));
        test_data.push(Key::UnknownEscSeq(vec!['[', '0', 'n']));
        let test_response = TestKeys::new(&test_data);

        assert_eq!(
            query_iterm(&test_response, &mut vec, "ReportCellSize")
                .unwrap()
                .as_deref(),
            Some("15.0;1.0")
        );
        let stdout = std::str::from_utf8(&vec).unwrap();

        assert_eq!(stdout, "\x1b]1337;ReportCellSize\x1b\\\x1b[5n");
        assert!(test_response.reached_end());
    }

    #[test]
    fn reportcellsize_should_handle_no_reply() {
        let mut vec = Vec::new();

        let test_data = [
            // DSR
            Key::UnknownEscSeq(['[', '0', 'n'].into()),
        ];
        let test_response = TestKeys::new(&test_data);

        assert_eq!(
            query_iterm(&test_response, &mut vec, "ReportCellSize").unwrap(),
            None
        );
        let stdout = std::str::from_utf8(&vec).unwrap();

        assert_eq!(stdout, "\x1b]1337;ReportCellSize\x1b\\\x1b[5n");
        assert!(test_response.reached_end());
    }
}
