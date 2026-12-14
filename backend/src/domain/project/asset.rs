// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

pub(crate) const MAX_IMAGE_BYTES: usize = 10_000_000;

/// Inspect the encoded bytes before they become an attachment. Limit both the
/// compressed input and the decoded image so a small file cannot exhaust RAM.
pub(crate) fn validate_image(bytes: &[u8], extension: &str) -> Result<(), &'static str> {
    use image::{ImageFormat, ImageReader, Limits};
    use std::io::Cursor;

    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("Image upload is larger than 10 MB.");
    }
    let format = match extension {
        "jpg" => ImageFormat::Jpeg,
        "png" => ImageFormat::Png,
        _ => return Err("Unsupported image type. Use JPEG or PNG."),
    };
    if image::guess_format(bytes).ok() != Some(format) {
        return Err("The image bytes do not match the file type.");
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    if format == ImageFormat::Png {
        let png = image::codecs::png::PngDecoder::with_limits(Cursor::new(bytes), limits.clone())
            .map_err(|_| "The image is malformed or too large to decode.")?;
        if png.is_apng().map_err(|_| "The image is malformed.")? {
            return Err("Animated images are not supported. Use a still JPEG or PNG.");
        }
    }
    reader.limits(limits);
    reader
        .decode()
        .map_err(|_| "The image is malformed or too large to decode.")?;
    Ok(())
}

/// Keep the original if lossless recoding fails or does not save any bytes.
pub(crate) fn optimize_image<'a>(
    bytes: &'a [u8],
    extension: &str,
) -> Result<std::borrow::Cow<'a, [u8]>, &'static str> {
    use std::borrow::Cow;
    validate_image(bytes, extension)?;
    let optimized = if extension == "png" {
        let mut options = oxipng::Options::from_preset(2);
        options.timeout = Some(std::time::Duration::from_secs(1));
        oxipng::optimize_from_memory(bytes, &options).ok()
    } else {
        // Re-encoding buffers JPEG coefficients. Bound that work independently
        // of image validation so larger valid photos can keep their original.
        let mut limits = smallpeg::Limits::default();
        limits.max_pixels = 32 * 1024 * 1024;
        smallpeg::optimize_jpeg_baseline_with(bytes, &limits)
    };
    Ok(optimized
        .filter(|candidate| candidate.len() < bytes.len())
        .map_or(Cow::Borrowed(bytes), Cow::Owned))
}

pub(crate) fn valid_filename(filename: &str) -> bool {
    let stem = filename
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    let windows_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    !filename.is_empty()
        && filename.len() <= 255
        && filename != "."
        && filename != ".."
        && !windows_device
        && !filename.ends_with('.')
        && !filename.ends_with(' ')
        && !filename.chars().any(|character| {
            matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            ) || character.is_control()
        })
}

#[cfg(test)]
mod tests {

    use super::valid_filename;
    use crate::application::item_writes::write_asset;
    use crate::domain::project::config::create_project_config;

    #[test]
    fn jpeg_optimization_preserves_pixels_exif_and_icc() {
        use image::{
            ExtendedColorType, ImageDecoder, ImageEncoder,
            codecs::jpeg::{JpegDecoder, JpegEncoder},
            metadata::Orientation,
        };
        use std::io::Cursor;

        // Little-endian TIFF with one EXIF orientation entry (90° clockwise).
        let exif = vec![
            b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
        ];
        // Span two APP2 markers to verify that the full profile survives.
        let icc = vec![42; 70_000];
        let mut original = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut original, 90);
        encoder.set_exif_metadata(exif.clone()).unwrap();
        encoder.set_icc_profile(icc.clone()).unwrap();
        encoder
            .encode(&vec![96; 256 * 192 * 3], 256, 192, ExtendedColorType::Rgb8)
            .unwrap();
        let optimized = super::optimize_image(&original, "jpg").unwrap();
        assert!(optimized.len() < original.len());
        let decode = |bytes: &[u8]| image::load_from_memory(bytes).unwrap().into_rgb8();
        assert_eq!(decode(&original), decode(&optimized));
        let mut decoder = JpegDecoder::new(Cursor::new(optimized.as_ref())).unwrap();
        assert_eq!(decoder.exif_metadata().unwrap(), Some(exif));
        assert_eq!(decoder.orientation().unwrap(), Orientation::Rotate90);
        assert_eq!(decoder.icc_profile().unwrap(), Some(icc));
        let again = super::optimize_image(&optimized, "jpg").unwrap();
        assert_eq!(again.as_ref(), optimized.as_ref());
    }

    #[test]
    fn confines_assets_to_the_owning_item() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("project");
        let config = serde_json::json!({"format":"bluink-project","formatVersion":20,"id":uuid::Uuid::now_v7().to_string(),"startPage":{"kind":"dashboard","id":uuid::Uuid::now_v7().to_string()},"analytics":{"timezone":"UTC"}});
        create_project_config(&root, config).unwrap();
        let id = "01a0e2a0-0000-7000-8000-000000000001";
        crate::application::item_writes::write_item_input(&root,serde_json::json!({"id":id,"meta":{"type":"page","title":"Owner"},"content":{"document":{"type":"doc","content":[{"type":"paragraph"}]}}}),None,"2026-09-28").unwrap();
        let url = write_asset(&root, id, "cover.png", &[0, 1, 2]).unwrap();
        assert_eq!(url, format!("/assets/{id}/cover.png"));
        let portable = crate::store::assets::owner_path(id, "cover.png").unwrap();
        let store = crate::store::Store::shared(&root).unwrap();
        let mapping = store
            .read(|tx| crate::store::assets::mapping(tx, &portable))
            .unwrap()
            .unwrap();
        assert_eq!(
            std::fs::read(mapping.available(&root).unwrap()).unwrap(),
            vec![0, 1, 2]
        );
        assert!(!root.join(&portable).exists());
        assert!(write_asset(&root, id, "../escape.png", &[]).is_err());
        assert!(write_asset(&root, id, "..\\escape.png", &[]).is_err());
        drop(store);
        temporary.close().unwrap();
    }

    #[test]
    fn rejects_reserved_and_cross_platform_unsafe_filenames() {
        for filename in [
            "", ".", "..", "a/b", "a\\b", "a:b", "a?b", "a.", "a ", "CON.png", "LPT1.txt",
        ] {
            assert!(!valid_filename(filename), "{filename}");
        }
        assert!(valid_filename("cover image.png"));
    }
}
