use crate::ScanError;
use image::codecs::jpeg::JpegEncoder;
use image::ImageReader;
use std::io::Cursor;

/// Decodes any supported image (BMP/PNG/TIFF/JPEG) and re-encodes it as JPEG.
pub fn to_jpeg(bytes: &[u8], quality: u8) -> Result<Vec<u8>, ScanError> {
    let img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| ScanError::BadImage(e.to_string()))?
        .decode()
        .map_err(|e| ScanError::BadImage(e.to_string()))?;
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality.clamp(10, 100))
        .encode_image(&rgb)
        .map_err(|e| ScanError::BadImage(e.to_string()))?;
    Ok(out)
}
