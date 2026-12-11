use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{ColorType, ImageEncoder, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

fn u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn extract_channel(px: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let bits = (mask >> shift).count_ones();
    let val = (px & mask) >> shift;
    if bits >= 8 {
        (val >> (bits - 8)) as u8
    } else if bits == 0 {
        0
    } else {
        ((val * 255) / ((1 << bits) - 1)) as u8
    }
}

fn decode_padded_dxt_dds(dds_bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let padded_width = width.checked_add(3).ok_or("DDS width overflow")? & !3;
    let padded_height = height.checked_add(3).ok_or("DDS height overflow")? & !3;
    let mut padded = dds_bytes.to_vec();
    padded[12..16].copy_from_slice(&padded_height.to_le_bytes());
    padded[16..20].copy_from_slice(&padded_width.to_le_bytes());
    let decoded = image::load_from_memory_with_format(&padded, ImageFormat::Dds)
        .map_err(|e| format!("DDS decode failed: {}", e))?
        .to_rgba8();
    let cropped = image::imageops::crop_imm(&decoded, 0, 0, width, height).to_image();
    encode_rgba_png(width, height, cropped.as_raw())
}

fn decode_uncompressed_rgb_dds(
    dds_bytes: &[u8],
    width: u32,
    height: u32,
    pf_flags: u32,
    bpp: u32,
) -> Result<Vec<u8>, String> {
    let r_mask = u32_le(dds_bytes, 92);
    let g_mask = u32_le(dds_bytes, 96);
    let b_mask = u32_le(dds_bytes, 100);
    let a_mask = u32_le(dds_bytes, 104);

    let bytes_per_pixel = (bpp / 8) as usize;
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "DDS dimensions overflow".to_string())?;
    let expected = pixel_count
        .checked_mul(bytes_per_pixel)
        .ok_or_else(|| "DDS dimensions overflow".to_string())?;
    let rgba_len = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "DDS dimensions overflow".to_string())?;

    let pixels = &dds_bytes[128..];
    if pixels.len() < expected {
        return Err(format!(
            "Truncated {}-bit DDS ({}x{}, need {} bytes, got {})",
            bpp,
            width,
            height,
            expected,
            pixels.len()
        ));
    }

    let has_alpha =
        (pf_flags & 0x01) != 0 && a_mask != 0 && (bpp == 32 || (a_mask & 0xFF00_0000) == 0);
    let mut rgba = Vec::with_capacity(rgba_len);
    for chunk in pixels[..expected].chunks_exact(bytes_per_pixel) {
        let b3 = if bytes_per_pixel == 4 { chunk[3] } else { 0 };
        let px = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], b3]);
        rgba.push(extract_channel(px, r_mask));
        rgba.push(extract_channel(px, g_mask));
        rgba.push(extract_channel(px, b_mask));
        rgba.push(if has_alpha { extract_channel(px, a_mask) } else { 255 });
    }
    encode_rgba_png(width, height, &rgba)
}

/// Converts a .dds image (including uncompressed 24/32-bit RGB/BGRA which
/// crashes Thief1Remastered.exe at 0x1409cc629) into lossless RGBA8 PNG bytes.
pub fn dds_to_png(dds_bytes: &[u8]) -> Result<Vec<u8>, String> {
    if dds_bytes.len() >= 128 && &dds_bytes[0..4] == b"DDS " && u32_le(dds_bytes, 4) == 124 {
        let height = u32_le(dds_bytes, 12);
        let width = u32_le(dds_bytes, 16);
        let pf_flags = u32_le(dds_bytes, 80);
        let bpp = u32_le(dds_bytes, 88);

        if (pf_flags & 0x04) != 0
            && matches!(&dds_bytes[84..88], b"DXT1" | b"DXT3" | b"DXT5")
            && width > 0
            && height > 0
            && (!width.is_multiple_of(4) || !height.is_multiple_of(4))
        {
            return decode_padded_dxt_dds(dds_bytes, width, height);
        }

        let is_uncompressed_rgb = (pf_flags & 0x40) != 0 && (pf_flags & 0x04) == 0;
        if is_uncompressed_rgb && (bpp == 24 || bpp == 32) && width > 0 && height > 0 {
            return decode_uncompressed_rgb_dds(dds_bytes, width, height, pf_flags, bpp);
        }
    }

    let img = image::load_from_memory_with_format(dds_bytes, ImageFormat::Dds)
        .map_err(|e| format!("DDS decode failed: {}", e))?
        .to_rgba8();
    encode_rgba_png(img.width(), img.height(), img.as_raw())
}

pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = PngEncoder::new(Cursor::new(&mut out));
    enc.write_image(rgba, width, height, ColorType::Rgba8.into())
        .map_err(|e| format!("PNG encode failed: {}", e))?;
    Ok(out)
}

/// Decodes ZSoft PCX (version 5: 8-bit 256-color paletted or 24-bit planar RGB) to RGBA8.
pub fn decode_pcx_to_rgba(pcx: &[u8]) -> Result<RgbaImage, String> {
    if pcx.len() < 128 || pcx[0] != 0x0A {
        return Err("Not a valid PCX file".into());
    }
    let encoding = pcx[2];
    let bpp = pcx[3] as usize;
    let xmin = u16_le(pcx, 4) as i32;
    let ymin = u16_le(pcx, 6) as i32;
    let xmax = u16_le(pcx, 8) as i32;
    let ymax = u16_le(pcx, 10) as i32;
    let nplanes = pcx[65] as usize;
    let bytes_per_line = u16_le(pcx, 66) as usize;

    let width = (xmax - xmin + 1).max(0) as usize;
    let height = (ymax - ymin + 1).max(0) as usize;
    if width == 0 || height == 0 || bytes_per_line == 0 {
        return Err("Invalid PCX dimensions".into());
    }

    let scanline_bytes = nplanes
        .checked_mul(bytes_per_line)
        .ok_or_else(|| "PCX dimensions overflow".to_string())?;
    let total_decoded = scanline_bytes
        .checked_mul(height)
        .ok_or_else(|| "PCX dimensions overflow".to_string())?;
    let mut decoded = Vec::with_capacity(total_decoded);
    let mut pos = 128usize;

    if encoding == 1 {
        while decoded.len() < total_decoded && pos < pcx.len() {
            let b = pcx[pos];
            pos += 1;
            if (b & 0xC0) == 0xC0 {
                let count = (b & 0x3F) as usize;
                let val = *pcx.get(pos).ok_or("Unexpected EOF in PCX RLE")?;
                pos += 1;
                let rem = total_decoded - decoded.len();
                decoded.resize(decoded.len() + count.min(rem), val);
            } else {
                decoded.push(b);
            }
        }
    } else {
        let avail = (pcx.len() - 128).min(total_decoded);
        decoded.extend_from_slice(&pcx[128..128 + avail]);
    }

    if decoded.len() < total_decoded {
        decoded.resize(total_decoded, 0);
    }

    let mut img = RgbaImage::new(width as u32, height as u32);
    if bpp == 8 && nplanes == 1 {
        if pcx.len() < 769 || pcx[pcx.len() - 769] != 0x0C {
            return Err("Missing 256-color VGA palette marker in 8-bit PCX".into());
        }
        let pal = &pcx[pcx.len() - 768..];
        for y in 0..height {
            let row = &decoded[y * scanline_bytes..];
            for (x, &pix) in row.iter().enumerate().take(width) {
                let idx = pix as usize * 3;
                img.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([pal[idx], pal[idx + 1], pal[idx + 2], 255]),
                );
            }
        }
        Ok(img)
    } else if bpp == 8 && nplanes == 3 {
        for y in 0..height {
            let row = &decoded[y * scanline_bytes..];
            for x in 0..width {
                img.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([
                        row[x],
                        row[bytes_per_line + x],
                        row[bytes_per_line * 2 + x],
                        255,
                    ]),
                );
            }
        }
        Ok(img)
    } else {
        Err(format!("Unsupported PCX format (bpp={}, planes={})", bpp, nplanes))
    }
}

pub fn make_campaign_image_png(pcx_opt: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut canvas = RgbaImage::from_pixel(347, 187, Rgba([0, 0, 0, 255]));
    if let Some(img) = pcx_opt.and_then(|b| decode_pcx_to_rgba(b).ok()) {
        if img.width() > 0 && img.height() > 0 {
            let scale = (347.0_f64 / img.width() as f64).min(187.0_f64 / img.height() as f64);
            let nw = ((img.width() as f64 * scale).round() as u32).clamp(1, 347);
            let nh = ((img.height() as f64 * scale).round() as u32).clamp(1, 187);
            let resized = image::imageops::resize(&img, nw, nh, FilterType::Lanczos3);
            let x = ((347 - nw) / 2) as i64;
            let y = ((187 - nh) / 2) as i64;
            image::imageops::overlay(&mut canvas, &resized, x, y);
        }
    }
    encode_rgba_png(347, 187, canvas.as_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unusual_byte_groupings)]
    fn test_dxt_partial_edge_blocks() {
        let mut dds = vec![0u8; 128];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[4..8].copy_from_slice(&124u32.to_le_bytes());
        dds[8..12].copy_from_slice(&0x1007u32.to_le_bytes());
        dds[12..16].copy_from_slice(&5u32.to_le_bytes());
        dds[16..20].copy_from_slice(&5u32.to_le_bytes());
        dds[76..80].copy_from_slice(&32u32.to_le_bytes());
        dds[80..84].copy_from_slice(&4u32.to_le_bytes());
        dds[84..88].copy_from_slice(b"DXT1");

        for color in [
            0b11111_000000_00000u16,
            0b00000_111111_00000,
            0b00000_000000_11111,
            0b11111_111111_11111,
        ] {
            dds.extend_from_slice(&color.to_le_bytes());
            dds.extend_from_slice(&0u16.to_le_bytes());
            dds.extend_from_slice(&[0; 4]);
        }

        let png = dds_to_png(&dds).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (5, 5));
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(4, 0).0, [0, 255, 0, 255]);
        assert_eq!(img.get_pixel(0, 4).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(4, 4).0, [255, 255, 255, 255]);
    }

    #[test]
    fn test_uncompressed_bgra_dds_to_png() {
        let mut dds = vec![0u8; 128 + 16];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[4..8].copy_from_slice(&124u32.to_le_bytes());
        dds[12..16].copy_from_slice(&2u32.to_le_bytes());
        dds[16..20].copy_from_slice(&2u32.to_le_bytes());
        dds[80..84].copy_from_slice(&0x41u32.to_le_bytes());
        dds[88..92].copy_from_slice(&32u32.to_le_bytes());
        dds[92..96].copy_from_slice(&0x00FF0000u32.to_le_bytes());
        dds[96..100].copy_from_slice(&0x0000FF00u32.to_le_bytes());
        dds[100..104].copy_from_slice(&0x000000FFu32.to_le_bytes());
        dds[104..108].copy_from_slice(&0xFF000000u32.to_le_bytes());
        dds[128..132].copy_from_slice(&[10, 20, 200, 128]);
        let png = dds_to_png(&dds).expect("dds_to_png");
        let dec = image::load_from_memory(&png).expect("png decode").to_rgba8();
        assert_eq!(dec.dimensions(), (2, 2));
        assert_eq!(dec.get_pixel(0, 0).0, [200, 20, 10, 128]);
    }

    #[test]
    fn test_uncompressed_24bit_bgr_dds_to_png() {
        let mut dds = vec![0u8; 128 + 12];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[4..8].copy_from_slice(&124u32.to_le_bytes());
        dds[12..16].copy_from_slice(&2u32.to_le_bytes());
        dds[16..20].copy_from_slice(&2u32.to_le_bytes());
        dds[80..84].copy_from_slice(&0x41u32.to_le_bytes());
        dds[88..92].copy_from_slice(&24u32.to_le_bytes());
        dds[92..96].copy_from_slice(&0x00FF0000u32.to_le_bytes());
        dds[96..100].copy_from_slice(&0x0000FF00u32.to_le_bytes());
        dds[100..104].copy_from_slice(&0x000000FFu32.to_le_bytes());
        dds[104..108].copy_from_slice(&0xFF000000u32.to_le_bytes());
        dds[128..131].copy_from_slice(&[15, 90, 210]);
        dds[137..140].copy_from_slice(&[250, 12, 34]);

        let png = dds_to_png(&dds).expect("dds_to_png 24-bit");
        let dec = image::load_from_memory(&png).expect("png decode").to_rgba8();
        assert_eq!(dec.dimensions(), (2, 2));
        assert_eq!(dec.get_pixel(0, 0).0, [210, 90, 15, 255]);
        assert_eq!(dec.get_pixel(1, 1).0, [34, 12, 250, 255]);
    }

    #[test]
    fn test_campaign_image_aspect_fit() {
        let empty_png = make_campaign_image_png(None).expect("empty campaign image");
        let empty_dec = image::load_from_memory(&empty_png).unwrap().to_rgba8();
        assert_eq!(empty_dec.dimensions(), (347, 187));
        assert_eq!(empty_dec.get_pixel(0, 0).0, [0, 0, 0, 255]);

        let mut pcx = vec![0u8; 128];
        pcx[0] = 0x0A;
        pcx[1] = 5;
        pcx[2] = 0;
        pcx[3] = 8;
        pcx[8..10].copy_from_slice(&299u16.to_le_bytes());
        pcx[10..12].copy_from_slice(&167u16.to_le_bytes());
        pcx[65] = 1;
        pcx[66..68].copy_from_slice(&300u16.to_le_bytes());
        pcx.resize(128 + 300 * 168, 1);
        pcx.push(0x0C);
        let mut pal = vec![0u8; 768];
        pal[3..6].copy_from_slice(&[220, 180, 90]);
        pcx.extend_from_slice(&pal);

        let png = make_campaign_image_png(Some(&pcx)).expect("logo campaign image");
        let dec = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(dec.dimensions(), (347, 187));
        assert_eq!(dec.get_pixel(0, 93).0, [0, 0, 0, 255]);
        assert_eq!(dec.get_pixel(346, 93).0, [0, 0, 0, 255]);
        assert_eq!(dec.get_pixel(173, 93).0, [220, 180, 90, 255]);
    }

    #[test]
    fn test_dds_and_pcx_reject_overflowing_headers() {
        let mut dds = vec![0u8; 128];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[4..8].copy_from_slice(&124u32.to_le_bytes());
        dds[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        dds[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        dds[80..84].copy_from_slice(&0x40u32.to_le_bytes());
        dds[88..92].copy_from_slice(&32u32.to_le_bytes());
        assert!(dds_to_png(&dds).is_err());

        let mut pcx = vec![0u8; 128];
        pcx[0] = 0x0A;
        pcx[2] = 0;
        pcx[3] = 8;
        pcx[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
        pcx[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
        pcx[65] = 1;
        assert!(decode_pcx_to_rgba(&pcx).is_err());
    }
}
