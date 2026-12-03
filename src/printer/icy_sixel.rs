use super::{adjust_offset, find_best_fit, Printer, ReadKey};
use icy_sixel::SixelImage;
use image::{imageops::FilterType, GenericImageView};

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

        //TODO: the max 1000 width is an xterm bug workaround, other terminals may not be affected
        let resized_img =
            img.resize_exact(std::cmp::min(6 * w, 1000), 12 * h, FilterType::Triangle);

        let (width, height) = resized_img.dimensions();

        let rgba = resized_img.to_rgba8();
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
