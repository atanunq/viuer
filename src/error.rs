/// Custom result type for error-prone operations
pub type ViuResult<T = ()> = std::result::Result<T, ViuError>;

/// Custom error enum for `viu`ing operations
#[derive(Debug)]
pub enum ViuError {
    /// Error while doing transformations with the [`image`] crate
    Image(image::ImageError),
    /// Error while doing IO operations
    Io(std::io::Error),
    /// Invalid configuration provided
    InvalidConfiguration(String),
    /// Error while creating temp files
    Tempfile(tempfile::PersistError),
    /// Errenous response received from Kitty
    KittyResponse(Vec<console::Key>),
    /// Kitty protocol not supported
    KittyNotSupported,
    /// Unexpected response to an iTerm2 capability query
    ItermResponse(Vec<console::Key>),
    /// Error while printing with Sixel
    #[cfg(feature = "icy_sixel")]
    IcySixelError(String),
    /// Error with SVG processing
    #[cfg(feature = "print-file-svg")]
    SVGProcessingError(String),
}

impl std::error::Error for ViuError {}

impl From<std::io::Error> for ViuError {
    fn from(err: std::io::Error) -> Self {
        ViuError::Io(err)
    }
}
impl From<image::ImageError> for ViuError {
    fn from(err: image::ImageError) -> Self {
        ViuError::Image(err)
    }
}

impl From<tempfile::PersistError> for ViuError {
    fn from(err: tempfile::PersistError) -> Self {
        ViuError::Tempfile(err)
    }
}

#[cfg(feature = "print-file-svg")]
impl From<resvg::usvg::Error> for ViuError {
    fn from(err: resvg::usvg::Error) -> Self {
        ViuError::SVGProcessingError(format!("SVG parsing error: {}", err))
    }
}

impl std::fmt::Display for ViuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ViuError::Image(e) => write!(f, "Image error: {}", e),
            ViuError::Io(e) => write!(f, "IO error: {}", e),
            ViuError::InvalidConfiguration(s) => write!(f, "Invalid Configuration: {}", s),
            ViuError::Tempfile(e) => write!(f, "Tempfile error: {}", e),
            ViuError::KittyResponse(keys) => write!(f, "Kitty response: {:?}", keys),
            ViuError::KittyNotSupported => write!(f, "Kitty graphics protocol not supported"),
            ViuError::ItermResponse(keys) => write!(f, "iTerm response: {:?}", keys),
            #[cfg(feature = "icy_sixel")]
            ViuError::IcySixelError(e) => write!(f, "Sixel error: {:?}", e),
            #[cfg(feature = "print-file-svg")]
            ViuError::SVGProcessingError(s) => write!(f, "{}", s),
        }
    }
}
