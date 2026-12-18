#[cfg(feature = "icy_sixel")]
use crate::printer::is_sixel_supported;
use crate::printer::{get_kitty_support, is_iterm_supported, KittySupport, Protocol};
use crate::utils;

/// Configuration struct to customize printing behaviour.
#[derive(Debug, Clone)]
pub struct Config {
    /// Enable true transparency instead of checkerboard background.
    /// Available only for the block printer. Defaults to false.
    pub transparent: bool,
    /// Enable using additional unicode characters to mildly improve image quality.
    /// Available only for the block printer. Defaults to true.
    pub sub_blocks: bool,
    /// If we assume the alpha channel is premultiplied for blending with the
    /// checkerboard background.
    /// Defaults to false.
    pub premultiplied_alpha: bool,
    /// Make the x and y offset be relative to the top left terminal corner.
    /// If false, the y offset is relative to the cursor's position.
    /// Defaults to true.
    pub absolute_offset: bool,
    /// X offset. Defaults to 0.
    pub x: u16,
    /// Y offset. Can be negative only when `absolute_offset` is `false`.
    /// Defaults to 0.
    pub y: i16,
    /// Take a note of cursor position before printing and restore it when finished.
    /// Defaults to false.
    pub restore_cursor: bool,
    /// Optional image width. Defaults to None.
    pub width: Option<u32>,
    /// Optional image height. Defaults to None.
    pub height: Option<u32>,
    /// Use truecolor if the terminal supports it. Defaults to true.
    pub truecolor: bool,
    /// Force a protocol without detecting terminal support or consulting the `use_*` settings.
    /// `None` (the default) auto-detects among the enabled protocols and falls back to half blocks.
    pub protocol: Option<Protocol>,
    /// Use Kitty protocol if the terminal supports it. Defaults to true.
    pub use_kitty: bool,
    /// Use iTerm protocol if the terminal supports it. Defaults to true.
    pub use_iterm: bool,
    /// Use Sixel protocol if the terminal supports it. Defaults to true.
    #[cfg(feature = "icy_sixel")]
    pub use_sixel: bool,
}

impl Config {
    /// Returns the protocol that printing will use.
    ///
    /// With no forced protocol, tries enabled backends in order: Sixel, iTerm, then Kitty.
    /// Detection may query the terminal. If none are available, returns half blocks.
    pub fn resolved_protocol(&self) -> Protocol {
        if let Some(protocol) = self.protocol {
            return protocol;
        }

        #[cfg(feature = "icy_sixel")]
        if self.use_sixel && is_sixel_supported() {
            return Protocol::Sixel;
        }

        if self.use_iterm && is_iterm_supported() {
            Protocol::ITerm
        } else if self.use_kitty && get_kitty_support() != KittySupport::None {
            Protocol::Kitty
        } else {
            Protocol::Blocks
        }
    }
}

impl std::default::Default for Config {
    fn default() -> Self {
        Self {
            transparent: false,
            sub_blocks: true,
            premultiplied_alpha: false,
            absolute_offset: true,
            x: 0,
            y: 0,
            restore_cursor: false,
            width: None,
            height: None,
            truecolor: utils::truecolor_available(),
            protocol: None,
            use_kitty: true,
            use_iterm: true,
            #[cfg(feature = "icy_sixel")]
            use_sixel: true,
        }
    }
}
