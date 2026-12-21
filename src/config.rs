#[cfg(feature = "icy_sixel")]
use crate::printer::is_sixel_supported;
use crate::printer::{get_kitty_support, is_iterm_supported, KittySupport, Protocol};
use crate::utils;

/// Configuration struct to customize printing behaviour.
#[derive(Debug, Clone)]
pub struct Config {
    /// Leave sufficiently transparent regions unpainted instead of blending them over a checkerboard.
    /// Available only for the block protocols. Terminal glyphs do not support partial opacity.
    /// Defaults to false.
    pub transparent: bool,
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
    /// Treat explicit width and height as bounds and preserve the image's aspect ratio.
    /// Defaults to false, which uses both dimensions exactly when they are supplied.
    pub preserve_aspect_ratio: bool,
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
    /// `None` (the default) auto-detects among the enabled protocols and falls back to sub-blocks.
    pub protocol: Option<Protocol>,
    /// Use Kitty protocol if the terminal supports it. Defaults to true.
    pub use_kitty: bool,
    /// Use iTerm protocol if the terminal supports it. Defaults to true.
    pub use_iterm: bool,
    /// Use Sixel protocol if the terminal supports it. Defaults to true.
    #[cfg(feature = "icy_sixel")]
    pub use_sixel: bool,
    /// Horizontal pixels per terminal cell for SVG rasterization. Defaults to 16.
    ///
    /// Vertical resolution follows the terminal's reported cell proportions, or a 2:1
    /// height-to-width ratio when pixel dimensions are unavailable.
    #[cfg(feature = "print-file-svg")]
    pub svg_pixels_per_cell: u8,
}

impl Config {
    /// Returns the protocol that printing will use.
    ///
    /// With no forced protocol, tries enabled backends in order: Sixel, iTerm, then Kitty.
    /// Detection may query the terminal. If none are available, returns [`Protocol::SubBlocks`].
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
            Protocol::SubBlocks
        }
    }
}

impl std::default::Default for Config {
    fn default() -> Self {
        Self {
            transparent: false,
            premultiplied_alpha: false,
            absolute_offset: true,
            x: 0,
            y: 0,
            preserve_aspect_ratio: false,
            restore_cursor: false,
            width: None,
            height: None,
            truecolor: utils::truecolor_available(),
            protocol: None,
            use_kitty: true,
            use_iterm: true,
            #[cfg(feature = "icy_sixel")]
            use_sixel: true,
            #[cfg(feature = "print-file-svg")]
            svg_pixels_per_cell: 16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_selection_falls_back_to_sub_blocks() {
        let mut config = Config {
            use_kitty: false,
            use_iterm: false,
            #[cfg(feature = "icy_sixel")]
            use_sixel: false,
            ..Default::default()
        };
        assert_eq!(config.resolved_protocol(), Protocol::SubBlocks);

        config.protocol = Some(Protocol::Blocks);
        assert_eq!(config.resolved_protocol(), Protocol::Blocks);
    }
}
