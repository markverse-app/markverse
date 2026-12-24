use super::commands::{clipboard_tiff, transcode_bmp_to_png};
use super::*;

#[::core::prelude::v1::test]
fn clipboard_tiff_is_only_a_fallback_for_single_image_entries() {
    let tiff = Image::from_bytes(ImageFormat::Tiff, b"II*\0".to_vec());
    let png = Image::from_bytes(ImageFormat::Png, b"\x89PNG\r\n\x1a\n".to_vec());
    assert_eq!(
        clipboard_tiff(ClipboardItem::new_image(&tiff)),
        Some(tiff.bytes.clone())
    );
    let mixed = ClipboardItem {
        entries: vec![tiff.into(), png.into()],
    };
    assert!(clipboard_tiff(mixed).is_none());
}

#[::core::prelude::v1::test]
fn transcodes_windows_32bit_zero_alpha_bmp_screenshot_to_opaque_png() {
    // Minimal 2x1 32-bit bottom-up BMP with alpha=0 (typical Windows CF_DIB screenshot)
    let mut bmp = Vec::new();
    let pixel_offset: u32 = 54;
    let file_size: u32 = pixel_offset + 8;
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 4]);
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes)
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&2i32.to_le_bytes()); // width = 2
    bmp.extend_from_slice(&1i32.to_le_bytes()); // height = 1
    bmp.extend_from_slice(&1u16.to_le_bytes()); // planes = 1
    bmp.extend_from_slice(&32u16.to_le_bytes()); // bpp = 32
    bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    bmp.extend_from_slice(&[0u8; 20]);
    // Pixels: BGRA (red pixel, blue pixel, both with alpha=0)
    bmp.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);

    let png = transcode_bmp_to_png(&bmp).expect("BMP should transcode to PNG");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (2, 1));
    assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 0, 255]);
    assert_eq!(decoded.get_pixel(1, 0).0, [0, 0, 255, 255]);
}

#[::core::prelude::v1::test]
fn column_layout_tiers_stay_distinct_on_compact_and_wide_screens() {
    // 13" MacBook (1280 DIP minus 216 DIP TOC = 1064 DIP available)
    let avail_13 = 1064.0;
    let narrow = effective_prose_column(640.0, avail_13);
    let standard = effective_prose_column(720.0, avail_13);
    let wide = effective_prose_column(840.0, avail_13);
    let full = effective_prose_column(COLUMN_FULL_SENTINEL, avail_13);
    assert!(narrow >= 640.0 && narrow < standard);
    assert!(standard < wide);
    assert!(
        full > wide + 60.0,
        "full ({full}) must exceed wide ({wide})"
    );

    // 27" desktop (1920 DIP minus 216 DIP TOC = 1704 DIP available)
    let avail_27 = 1704.0;
    let narrow_27 = effective_prose_column(640.0, avail_27);
    let standard_27 = effective_prose_column(720.0, avail_27);
    let wide_27 = effective_prose_column(840.0, avail_27);
    assert_eq!(
        resolve_column_layout(COLUMN_FULL_SENTINEL, true, avail_27).0,
        None
    );
    assert_eq!(narrow_27, 780.0);
    assert_eq!(standard_27, 940.0);
    assert_eq!(wide_27, 1120.0);
    assert!(effective_prose_column(COLUMN_FULL_SENTINEL, avail_27) > 1500.0);

    // Source mode honors all 4 adaptive tiers cleanly.
    let s_narrow = resolve_column_layout(640.0, false, avail_27).0.unwrap();
    let s_std = resolve_column_layout(720.0, false, avail_27).0.unwrap();
    let s_wide = resolve_column_layout(840.0, false, avail_27).0.unwrap();
    assert!(s_narrow < s_std && s_std < s_wide);
    assert_eq!(
        resolve_column_layout(COLUMN_FULL_SENTINEL, false, avail_27).0,
        None
    );
}
