use super::{adjust_offset, find_best_fit, Printer, ReadKey};
use icy_sixel::SixelImage;
use image::GenericImageView;

#[derive(Debug)]
pub struct IcySixelPrinter;

impl Printer for IcySixelPrinter {
    fn print(
        &self,
        _stdin: &impl ReadKey,
        stdout: &mut impl std::io::Write,
        img: &image::DynamicImage,
        config: &crate::Config,
    ) -> crate::ViuResult<(u32, u32)> {
        let (w, h) = find_best_fit(img, config.width, config.height);

        let (width, height) = img.dimensions();

        let rgba = img.to_rgba8();
        let raw = rgba.as_raw();

        adjust_offset(stdout, config)?;

        let sixel_img = SixelImage::from_rgba(raw.to_vec(), width as usize, height as usize);

        let sixel_img = sixel_img
            .encode()
            .map_err(|e| crate::ViuError::IcySixelError(format!("{e}")))?;

        write!(stdout, "{sixel_img}")?;
        stdout.flush()?;

        Ok((w, h))
    }
}
