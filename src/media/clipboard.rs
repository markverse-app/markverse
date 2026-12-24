//! Clipboard-only formats are normalized before reaching any media backend.
use super::{ImagePayload, MediaFormat, msg_zh_en};
use image::{ImageDecoder, codecs::png::PngEncoder, codecs::tiff::TiffDecoder};
use std::{io::Cursor, sync::Arc};

#[derive(Clone, Debug)]
pub enum PastedImage {
    Ready(ImagePayload),
    // The writer event is borrowed. Share the original buffer with the storage worker.
    Tiff(Arc<Vec<u8>>),
}

impl PastedImage {
    pub(crate) fn into_payload(self) -> Result<ImagePayload, String> {
        match self {
            Self::Ready(payload) => Ok(payload),
            Self::Tiff(bytes) => Ok(ImagePayload {
                bytes: tiff_to_png(&bytes)?,
                format: MediaFormat::Png,
                alt: String::new(),
                original_name: None,
            }),
        }
    }
}

fn tiff_decode_limits(width: u32, height: u32, output_bytes: u64) -> Option<image::Limits> {
    const MAX_PIXELS: u64 = 32 * 1024 * 1024;
    if width == 0
        || height == 0
        || width > 16_384
        || height > 16_384
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return None;
    }
    // Budget for both DynamicImage's output and the TIFF decoder's own buffers.
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.reserve(output_bytes).ok()?;
    Some(limits)
}

fn tiff_to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    // Uncompressed screenshots can be much larger than the final 20 MiB media payload.
    let too_large = || msg_zh_en("剪贴板 TIFF 图片过大", "Clipboard TIFF is too large").to_owned();
    if bytes.len() > 128 * 1024 * 1024 {
        return Err(too_large());
    }
    let mut decoder = TiffDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    let limits = tiff_decode_limits(width, height, decoder.total_bytes()).ok_or_else(too_large)?;
    decoder.set_limits(limits).map_err(|_| too_large())?;
    let image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    // PNG only encodes 8-bit/16-bit integer pixels; downsample 32-bit float HDR TIFFs cleanly.
    let encodable = match image {
        image::DynamicImage::ImageRgb32F(_) => image::DynamicImage::ImageRgb8(image.to_rgb8()),
        image::DynamicImage::ImageRgba32F(_) => image::DynamicImage::ImageRgba8(image.to_rgba8()),
        other => other,
    };
    let mut png = Vec::new();
    encodable
        .write_with_encoder(PngEncoder::new(&mut png))
        .map_err(|e| e.to_string())?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::tiff::TiffEncoder};

    fn tiff(width: u32, pixels: &[u8]) -> PastedImage {
        let mut buf = Cursor::new(Vec::new());
        TiffEncoder::new(&mut buf)
            .write_image(pixels, width, 1, ExtendedColorType::Rgba8)
            .unwrap();
        PastedImage::Tiff(buf.into_inner().into())
    }

    #[test]
    fn clipboard_tiff_becomes_png_preserving_alpha() {
        let pixels = [255, 0, 0, 255, 0, 0, 255, 96];
        let payload = tiff(2, &pixels).into_payload().unwrap();
        assert_eq!(payload.format, MediaFormat::Png);
        assert_eq!(
            MediaFormat::sniff(&payload.bytes, None),
            Some(MediaFormat::Png)
        );
        let decoded = image::load_from_memory(&payload.bytes)
            .unwrap()
            .into_rgba8();
        assert_eq!(decoded.dimensions(), (2, 1));
        assert_eq!(decoded.as_raw(), &pixels);
    }

    #[test]
    fn rejects_broken_and_oversized_clipboard_tiff() {
        let broken = PastedImage::Tiff(Arc::new(b"II*\0".to_vec()));
        assert!(broken.into_payload().is_err());
        let wide = tiff(16_385, &[0; 16_385 * 4]);
        assert!(wide.into_payload().is_err());
    }

    #[test]
    fn clipboard_tiff_checks_pixel_count_and_reserves_output_before_decoding() {
        let pixels = 8192 * 4096;
        let limits = tiff_decode_limits(8192, 4096, pixels * 4).unwrap();
        assert_eq!(limits.max_alloc, Some(128 * 1024 * 1024));
        assert!(tiff_decode_limits(0, 10, 0).is_none());
        assert!(tiff_decode_limits(10, 0, 0).is_none());
        assert!(tiff_decode_limits(8192, 4097, 8192 * 4097).is_none());
        assert!(tiff_decode_limits(8192, 4096, pixels * 16).is_none());
    }

    #[test]
    fn clipboard_float_hdr_tiff_downsamples_cleanly_to_png() {
        let mut buf = Cursor::new(Vec::new());
        let floats: [f32; 8] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.5];
        let raw_bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_ne_bytes()).collect();
        TiffEncoder::new(&mut buf)
            .write_image(&raw_bytes, 2, 1, ExtendedColorType::Rgba32F)
            .unwrap();
        let payload = PastedImage::Tiff(buf.into_inner().into())
            .into_payload()
            .unwrap();
        assert_eq!(payload.format, MediaFormat::Png);
        let decoded = image::load_from_memory(&payload.bytes)
            .unwrap()
            .into_rgba8();
        assert_eq!(decoded.dimensions(), (2, 1));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(decoded.get_pixel(1, 0).0[2], 255);
    }
}
