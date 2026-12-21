use console::{Key, Term};
use std::io::{self, Write};

pub(crate) const DSR_QUERY: &str = "\x1b[5n";
pub(crate) const DSR_REPLY: &str = "\x1b[0n";

pub(crate) fn query_primary_device_attributes(stdout: &mut impl Write) -> io::Result<()> {
    stdout.write_all(b"\x1b[c")?;
    stdout.flush()
}

// The status reply can be grouped into one key or split across several keys.
pub(crate) fn read_through_dsr(stdin: &impl ReadKey) -> (String, Vec<Key>) {
    let mut keys = Vec::new();
    let mut text = String::new();
    while let Ok(key) = stdin.read_key() {
        let unknown = key == Key::Unknown;
        keys.push(key);
        text = terminal_text(&keys);
        if unknown || text.ends_with(DSR_REPLY) {
            break;
        }
    }
    (text, keys)
}

// Keep terminal echo disabled across a whole query, not just one key read.
pub(crate) struct RawModeGuard;

impl RawModeGuard {
    pub(crate) fn new() -> io::Result<Self> {
        crossterm::terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

// Rebuild escape sequences before matching because read_key may group their characters differently.
pub(crate) fn terminal_text(keys: &[Key]) -> String {
    let mut text = String::new();
    for key in keys {
        match key {
            Key::Char(c) => text.push(*c),
            Key::UnknownEscSeq(sequence) => {
                text.push('\u{1b}');
                text.extend(sequence);
            }
            Key::Escape => text.push('\u{1b}'),
            _ => {}
        }
    }
    text
}

/// Trait to allow reading keys from multiple inputs like [`Term`] (via [`Term::read_key`]) or a custom Testing utility.
pub trait ReadKey {
    fn read_key(&self) -> std::io::Result<Key>;
}

impl ReadKey for Term {
    fn read_key(&self) -> std::io::Result<Key> {
        self.read_key()
    }
}

#[cfg(test)]
mod tests {
    use super::terminal_text;
    use console::Key;

    #[test]
    fn reconstructs_terminal_sequences_across_key_chunks() {
        let keys = [
            Key::UnknownEscSeq(vec!['_', 'G', 'i', '=']),
            Key::Char('3'),
            Key::Char('1'),
            Key::Char(';'),
            Key::Char('O'),
            Key::Char('K'),
            Key::UnknownEscSeq(vec!['\\']),
        ];

        assert_eq!(terminal_text(&keys), "\x1b_Gi=31;OK\x1b\\");
    }
}

#[cfg(test)]
pub mod test_utils {
    use std::{cell::RefCell, io};

    use console::Key;

    use super::ReadKey;

    /// Test Utility to replay key sequences like otherwise gotten from a normal console via [`console::Term`].
    ///
    /// Will returns a error if the sequence has reached the end, but a new one is requested.
    #[derive(Debug, Clone)]
    pub struct TestKeys<'a> {
        data: &'a [Key],
        /// The trait is &self as it is build around current Term, which only has Term::ready_key(&self) signature.
        /// Hence, cannot modify inner state unless we use inner mutability here, like RefCell.
        next_idx: RefCell<usize>,
    }

    impl<'a> TestKeys<'a> {
        pub fn new(data: &'a [Key]) -> Self {
            Self {
                data,
                next_idx: RefCell::new(0),
            }
        }

        /// Test if all the data in this instance has been replayed exactly.
        pub fn reached_end(&self) -> bool {
            *self.next_idx.borrow() == self.data.len()
        }
    }

    impl ReadKey for TestKeys<'_> {
        fn read_key(&self) -> io::Result<Key> {
            let idx = *self.next_idx.borrow();

            if idx >= self.data.len() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Reached the end of the data",
                ));
            }

            *self.next_idx.borrow_mut() += 1;
            Ok(self.data[idx].clone())
        }
    }
}
