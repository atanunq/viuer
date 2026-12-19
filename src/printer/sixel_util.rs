use crate::printer::read_key::{terminal_text, RawModeGuard};
use crate::printer::ReadKey;
use crate::ViuResult;
use console::{Key, Term};
use std::io::Write;
use std::sync::LazyLock;

static SIXEL_SUPPORT: LazyLock<bool> = LazyLock::new(check_sixel_support);

/// Returns the terminal's support for Sixel.
pub fn is_sixel_supported() -> bool {
    *SIXEL_SUPPORT
}

/// Check if Sixel is within the terminal's attributes.
///
/// see https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h2-Sixel-Graphics
/// and https://vt100.net/docs/vt510-rm/DA1.html
fn check_device_attrs(stdin: &impl ReadKey, stdout: &mut impl Write) -> ViuResult<bool> {
    write!(stdout, "\x1b[c")?;
    stdout.flush()?;

    let mut keys = Vec::new();

    while let Ok(key) = stdin.read_key() {
        let should_break = key == Key::Unknown;
        keys.push(key);
        let response = terminal_text(&keys);
        if should_break || (response.starts_with("\x1b[") && response.ends_with('c')) {
            break;
        }
    }

    let response = terminal_text(&keys);
    Ok(response.contains(";4;") || response.contains(";4c"))
}

/// Check if Sixel protocol can be used
fn check_sixel_support() -> bool {
    // Prevent the DA1 capability reply from being echoed while the probe is read.
    let Ok(_raw_mode) = RawModeGuard::new() else {
        return false;
    };

    let mut stdout = std::io::stdout();
    let stdin = Term::stdout();
    check_device_attrs(&stdin, &mut stdout).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use console::Key;

    use crate::printer::{sixel_util::check_device_attrs, TestKeys};

    #[test]
    fn should_detect_device_attrs() {
        // test kitty protocol support
        let mut stdout = Vec::new();

        // data returned by the terminal from the query
        // Captured from Konsole 25.08.1
        let test_stdin_data = [
            // CSI ? DEVCLASS
            Key::UnknownEscSeq(['[', '?', '6'].into()),
            // DEVCLASS-2
            // in this case this corresponds to "?62;", or "VT220"
            Key::Char('2'),
            Key::Char(';'),
            // 132 columns
            Key::Char('1'),
            Key::Char(';'),
            // sixel support
            Key::Char('4'),
            // response end
            Key::Char('c'),
        ];
        let test_stdin = TestKeys::new(&test_stdin_data);

        check_device_attrs(&test_stdin, &mut stdout).unwrap();
        let result = std::str::from_utf8(&stdout).unwrap();

        assert_eq!(result, "\x1b[c");
        assert!(test_stdin.reached_end());
    }
}
