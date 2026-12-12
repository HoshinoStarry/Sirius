use anyhow::{anyhow, Result};
use flate2::write::GzEncoder;
use flate2::Compression;
use image::imageops::FilterType;
use std::io::Write;

const ASTC_MAGIC: [u8; 4] = [0x13, 0xAB, 0xA1, 0x5C];

#[inline]
fn set_bits(dst: &mut u128, pos: u32, len: u32, val: u128) {
    if len == 0 {
        return;
    }
    let mask = if len >= 128 {
        u128::MAX
    } else {
        (1u128 << len) - 1
    };
    *dst |= (val & mask) << pos;
}

#[inline]
fn set_weight_bit(dst: &mut u128, weight_bit_idx: u32, bit: u32) {
    if (bit & 1) != 0 {
        *dst |= 1u128 << (127 - weight_bit_idx);
    }
}

/// Evaluate bilinear weight infill matching ASTC Section C.2.18 / `astc-decode`.
#[inline]
fn sample_infill_weight(grid: &[u32], gw: u32, gh: u32, s: u32, t: u32) -> u32 {
    let ds = (1024 + 3) / 5; // 205 for block_width=6
    let dt = (1024 + 3) / 5; // 205 for block_height=6
    let gs = (ds * s * (gw - 1) + 32) >> 6;
    let gt = (dt * t * (gh - 1) + 32) >> 6;
    let js = gs >> 4;
    let fs = gs & 0x0F;
    let jt = gt >> 4;
    let ft = gt & 0x0F;
    let w11 = (fs * ft + 8) >> 4;
    let w10 = ft - w11;
    let w01 = fs - w11;
    let w00 = 16 + w11 - fs - ft;
    let v0 = js + jt * gw;
    let n = gw * gh;
    let p00 = if v0 < n { grid[v0 as usize] } else { 0 };
    let p01 = if v0 + 1 < n { grid[(v0 + 1) as usize] } else { 0 };
    let p10 = if v0 + gw < n { grid[(v0 + gw) as usize] } else { 0 };
    let p11 = if v0 + gw + 1 < n {
        grid[(v0 + gw + 1) as usize]
    } else {
        0
    };
    (p00 * w00 + p01 * w01 + p10 * w10 + p11 * w11 + 8) >> 4
}

fn unquantize_weight_1bit(q: u32) -> u32 {
    if q != 0 {
        64 // decoded weight 63 (> 32) becomes 64 after +1
    } else {
        0
    }
}

fn unquantize_weight_2bit(q: u32) -> u32 {
    let mut w = (q << 4) | (q << 2) | q; // replicate 2->6
    if w > 32 {
        w += 1;
    }
    w
}

fn unquantize_weight_3bit(q: u32) -> u32 {
    let mut w = (q << 3) | q; // replicate 3->6
    if w > 32 {
        w += 1;
    }
    w
}

fn encode_void_extent_ldr(rgba: [u8; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    // Bits 0..64: 0xFFFF_FFFF_FFFF_FDFC
    out[0] = 0xFC;
    out[1] = 0xFD;
    out[2..8].fill(0xFF);
    for (i, ch) in rgba.into_iter().enumerate() {
        let u16_val = (ch as u16) * 0x0101;
        out[8 + i * 2..10 + i * 2].copy_from_slice(&u16_val.to_le_bytes());
    }
    out
}

fn pca_endpoints(pixels: &[[u8; 4]; 36], use_alpha: bool) -> ([u8; 4], [u8; 4]) {
    let mut mean = [0.0f32; 4];
    for p in pixels {
        for c in 0..4 {
            mean[c] += p[c] as f32;
        }
    }
    for m in &mut mean {
        *m /= 36.0;
    }

    // Power iteration along covariance principal axis
    let dims = if use_alpha { 4 } else { 3 };
    let mut axis = [1.0f32, 1.0, 1.0, if use_alpha { 0.5 } else { 0.0 }];
    for _ in 0..4 {
        let mut next = [0.0f32; 4];
        for p in pixels {
            let mut dot = 0.0f32;
            for c in 0..dims {
                dot += (p[c] as f32 - mean[c]) * axis[c];
            }
            for c in 0..dims {
                next[c] += (p[c] as f32 - mean[c]) * dot;
            }
        }
        let norm: f32 = next[..dims].iter().map(|v| v * v).sum::<f32>().sqrt();
        if norm > 1e-4 {
            for c in 0..dims {
                axis[c] = next[c] / norm;
            }
        } else {
            break;
        }
    }

    // Ensure RGB endpoint sum >= so CEM 8/12 does not trigger blue_contract
    let rgb_dot = axis[0] + axis[1] + axis[2];
    if rgb_dot < 0.0 {
        for c in 0..dims {
            axis[c] = -axis[c];
        }
    }

    let mut min_t = f32::INFINITY;
    let mut max_t = f32::NEG_INFINITY;
    let mut min_p = pixels[0];
    let mut max_p = pixels[0];
    for p in pixels {
        let mut t = 0.0f32;
        for c in 0..dims {
            t += (p[c] as f32 - mean[c]) * axis[c];
        }
        if t < min_t {
            min_t = t;
            min_p = *p;
        }
        if t > max_t {
            max_t = t;
            max_p = *p;
        }
    }

    let mut ep0 = min_p;
    let mut ep1 = max_p;
    if !use_alpha {
        ep0[3] = 255;
        ep1[3] = 255;
    }
    if (ep1[0] as u32 + ep1[1] as u32 + ep1[2] as u32)
        < (ep0[0] as u32 + ep0[1] as u32 + ep0[2] as u32)
    {
        std::mem::swap(&mut ep0, &mut ep1);
    }
    (ep0, ep1)
}

fn fit_weight_grid_and_sse(
    pixels: &[[u8; 4]; 36],
    ep0: [u8; 4],
    ep1: [u8; 4],
    gw: u32,
    gh: u32,
    n_bits: u32,
    use_alpha: bool,
) -> (Vec<u32>, u64) {
    let dims = if use_alpha { 4 } else { 3 };
    let mut diff = [0.0f32; 4];
    let mut len_sq = 0.0f32;
    for c in 0..dims {
        diff[c] = ep1[c] as f32 - ep0[c] as f32;
        len_sq += diff[c] * diff[c];
    }

    // Ideal 0..64 weight for each of the 36 texels
    let mut ideal = [0.0f32; 36];
    for (idx, p) in pixels.iter().enumerate() {
        if len_sq <= 1e-3 {
            ideal[idx] = 0.0;
        } else {
            let mut proj = 0.0f32;
            for c in 0..dims {
                proj += (p[c] as f32 - ep0[c] as f32) * diff[c];
            }
            ideal[idx] = (proj / len_sq).clamp(0.0, 1.0) * 64.0;
        }
    }

    let max_q = (1u32 << n_bits) - 1;
    let mut grid = vec![0u32; (gw * gh) as usize];
    for gy in 0..gh {
        for gx in 0..gw {
            // Map grid vertex to block pixel neighborhood
            let fx = (gx as f32) * 5.0 / ((gw - 1) as f32);
            let fy = (gy as f32) * 5.0 / ((gh - 1) as f32);
            let sx = fx.round().clamp(0.0, 5.0) as usize;
            let sy = fy.round().clamp(0.0, 5.0) as usize;
            let w64 = ideal[sy * 6 + sx];
            let q = ((w64 / 64.0) * (max_q as f32)).round() as u32;
            grid[(gy * gw + gx) as usize] = q.min(max_q);
        }
    }

    // Compute actual decoded SSE using bilinear infill
    let mut unq = vec![0u32; grid.len()];
    for (i, &q) in grid.iter().enumerate() {
        unq[i] = match n_bits {
            1 => unquantize_weight_1bit(q),
            3 => unquantize_weight_3bit(q),
            _ => unquantize_weight_2bit(q),
        };
    }

    let mut sse = 0u64;
    for t in 0..6u32 {
        for s in 0..6u32 {
            let w = if gw == 6 && gh == 6 {
                unq[(t * 6 + s) as usize]
            } else {
                sample_infill_weight(&unq, gw, gh, s, t)
            };
            let p = pixels[(t * 6 + s) as usize];
            for c in 0..dims {
                let c0 = ep0[c] as u32 * 0x101;
                let c1 = ep1[c] as u32 * 0x101;
                let col = (c0 * (64 - w) + c1 * w + 32) / 64;
                let rec = ((col * 255) + 32767) / 65536;
                let d = rec as i64 - p[c] as i64;
                sse += (d * d) as u64;
            }
        }
    }
    (grid, sse)
}

fn pack_single_part_block(
    mode_bits: u32,
    cem: u32,
    endpoint_bytes: &[u8],
    weight_grid: &[u32],
    weight_bits: u32,
) -> [u8; 16] {
    let mut val = 0u128;
    // Block mode: bits [0..11]
    set_bits(&mut val, 0, 11, mode_bits as u128);
    // Partition count - 1 = 0: bits [11..13]
    set_bits(&mut val, 11, 2, 0);
    // Single-partition CEM: bits [13..17]
    set_bits(&mut val, 13, 4, cem as u128);
    // Endpoints packed as 8-bit JustBits starting at bit 17
    let mut pos = 17u32;
    for &b in endpoint_bytes {
        set_bits(&mut val, pos, 8, b as u128);
        pos += 8;
    }
    // Weight stream placed bit-reversed from bit 127 downwards
    let mut wpos = 0u32;
    for &q in weight_grid {
        for b in 0..weight_bits {
            set_weight_bit(&mut val, wpos, (q >> b) & 1);
            wpos += 1;
        }
    }
    val.to_le_bytes()
}

fn encode_block_6x6(pixels: &[[u8; 4]; 36]) -> [u8; 16] {
    let first = pixels[0];
    if pixels.iter().all(|&p| p == first) {
        return encode_void_extent_ldr(first);
    }

    let has_alpha = pixels.iter().any(|p| p[3] != 255);
    let (ep0, ep1) = pca_endpoints(pixels, has_alpha);

    if has_alpha {
        // CEM = 12 (LDR RGBA Direct, 8 endpoint bytes = 64 bits + 17 hdr = 81 bits => <= 47 weight bits):
        // Try both 4x4 @ 2-bit (32 weight bits, mode 0x51) and 6x6 @ 1-bit (36 weight bits, mode 0x104).
        let (grid_4x4, sse_4x4) = fit_weight_grid_and_sse(pixels, ep0, ep1, 4, 4, 2, true);
        let (grid_6x6, sse_6x6) = fit_weight_grid_and_sse(pixels, ep0, ep1, 6, 6, 1, true);
        let ep_bytes = [
            ep0[0], ep1[0], ep0[1], ep1[1], ep0[2], ep1[2], ep0[3], ep1[3],
        ];
        if sse_6x6 < sse_4x4 {
            return pack_single_part_block(0x104, 12, &ep_bytes, &grid_6x6, 1);
        }
        return pack_single_part_block(0x51, 12, &ep_bytes, &grid_4x4, 2);
    }

    // Opaque: try 4x4 @ 3-bit (0x53), 6x5 @ 2-bit (0x171), and 6x6 @ 1-bit (0x104)
    let ep_bytes = [ep0[0], ep1[0], ep0[1], ep1[1], ep0[2], ep1[2]];
    let (grid_4x4, sse_4x4) = fit_weight_grid_and_sse(pixels, ep0, ep1, 4, 4, 3, false);
    let (grid_6x5, sse_6x5) = fit_weight_grid_and_sse(pixels, ep0, ep1, 6, 5, 2, false);
    let (grid_6x6, sse_6x6) = fit_weight_grid_and_sse(pixels, ep0, ep1, 6, 6, 1, false);
    if sse_6x6 <= sse_6x5 && sse_6x6 <= sse_4x4 {
        pack_single_part_block(0x104, 8, &ep_bytes, &grid_6x6, 1)
    } else if sse_6x5 < sse_4x4 {
        pack_single_part_block(0x171, 8, &ep_bytes, &grid_6x5, 2)
    } else {
        pack_single_part_block(0x53, 8, &ep_bytes, &grid_4x4, 3)
    }
}

/// Encode top-down RGBA8 image into ASTC 6x6 file bytes (with 16-byte ASTC header),
/// flipped bottom-up to match Unity `Texture2D` / Sirius `.astc.gz` convention.
pub fn encode_rgba_to_astc_6x6(width: u32, height: u32, top_down_rgba: &[u8]) -> Result<Vec<u8>> {
    if width == 0 || height == 0 {
        return Err(anyhow!("invalid dimensions {width}x{height}"));
    }
    let expected = (width as usize) * (height as usize) * 4;
    if top_down_rgba.len() < expected {
        return Err(anyhow!(
            "RGBA buffer too short: {} < {}",
            top_down_rgba.len(),
            expected
        ));
    }

    let blocks_w = width.div_ceil(6);
    let blocks_h = height.div_ceil(6);
    let mut out = Vec::with_capacity(16 + (blocks_w * blocks_h * 16) as usize);

    // 16-byte ASTC file header
    out.extend_from_slice(&ASTC_MAGIC);
    out.push(6);
    out.push(6);
    out.push(1);
    out.push((width & 0xFF) as u8);
    out.push(((width >> 8) & 0xFF) as u8);
    out.push(((width >> 16) & 0xFF) as u8);
    out.push((height & 0xFF) as u8);
    out.push(((height >> 8) & 0xFF) as u8);
    out.push(((height >> 16) & 0xFF) as u8);
    out.push(1);
    out.push(0);
    out.push(0);

    for by in 0..blocks_h {
        for bx in 0..blocks_w {
            let mut block_px = [[0u8; 4]; 36];
            for ly in 0..6u32 {
                // Unity ASTC row 0 is at the bottom of the visual image
                let astc_y = (by * 6 + ly).min(height - 1);
                let top_y = (height - 1 - astc_y) as usize;
                for lx in 0..6u32 {
                    let x = (bx * 6 + lx).min(width - 1) as usize;
                    let idx = (top_y * (width as usize) + x) * 4;
                    block_px[(ly * 6 + lx) as usize]
                        .copy_from_slice(&top_down_rgba[idx..idx + 4]);
                }
            }
            out.extend_from_slice(&encode_block_6x6(&block_px));
        }
    }

    Ok(out)
}

/// Decode PNG/JPEG/WebP bytes, optionally downscale preserving aspect ratio if exceeding `max_dim`,
/// and encode into raw ASTC 6x6 bytes (with 16-byte header).
pub fn encode_image_bytes_to_astc(img_bytes: &[u8], max_dim: u32) -> Result<Vec<u8>> {
    let mut dyn_img =
        image::load_from_memory(img_bytes).map_err(|e| anyhow!("decode image failed: {e}"))?;
    if max_dim > 0 && (dyn_img.width() > max_dim || dyn_img.height() > max_dim) {
        dyn_img = dyn_img.resize(max_dim, max_dim, FilterType::Triangle);
    }
    let rgba = dyn_img.to_rgba8();
    encode_rgba_to_astc_6x6(rgba.width(), rgba.height(), rgba.as_raw())
}

/// Decode PNG/JPEG/WebP bytes and produce gzipped `.astc.gz` bytes matching `CreateASTCTexture`.
pub fn encode_image_bytes_to_astc_gz(img_bytes: &[u8], max_dim: u32) -> Result<Vec<u8>> {
    let raw_astc = encode_image_bytes_to_astc(img_bytes, max_dim)?;
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&raw_astc)?;
    Ok(gz.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use astc_decode::{astc_decode, Footprint};

    fn decode_astc_file_top_down(astc: &[u8]) -> (u32, u32, Vec<u8>) {
        assert_eq!(&astc[..7], &[0x13, 0xAB, 0xA1, 0x5C, 6, 6, 1]);
        let w = astc[7] as u32 | ((astc[8] as u32) << 8) | ((astc[9] as u32) << 16);
        let h = astc[10] as u32 | ((astc[11] as u32) << 8) | ((astc[12] as u32) << 16);
        let mut decoded = vec![0u8; (w * h * 4) as usize];
        astc_decode(&astc[16..], w, h, Footprint::ASTC_6X6, |x, y, px| {
            // Flip back from Unity bottom-up to top-down
            let top_y = h - 1 - y;
            let idx = ((top_y * w + x) * 4) as usize;
            decoded[idx..idx + 4].copy_from_slice(&px);
        })
        .expect("astc_decode must succeed");
        (w, h, decoded)
    }

    fn compute_psnr(a: &[u8], b: &[u8]) -> f64 {
        let mse: f64 = a
            .iter()
            .zip(b.iter())
            .map(|(&x, &y)| {
                let d = x as f64 - y as f64;
                d * d
            })
            .sum::<f64>()
            / (a.len() as f64);
        if mse == 0.0 {
            100.0
        } else {
            10.0 * (255.0 * 255.0 / mse).log10()
        }
    }

    #[test]
    fn roundtrip_solid_void_extent() {
        let w = 13u32;
        let h = 11u32;
        let rgba: Vec<u8> = [42u8, 128, 211, 255].repeat((w * h) as usize);
        let astc = encode_rgba_to_astc_6x6(w, h, &rgba).unwrap();
        let (dw, dh, dec) = decode_astc_file_top_down(&astc);
        assert_eq!((dw, dh), (w, h));
        for px in dec.chunks_exact(4) {
            assert!((px[0] as i32 - 42).abs() <= 1);
            assert!((px[1] as i32 - 128).abs() <= 1);
            assert!((px[2] as i32 - 211).abs() <= 1);
            assert_eq!(px[3], 255);
        }
    }

    #[test]
    fn roundtrip_gradient_orientation_and_psnr() {
        let w = 24u32;
        let h = 18u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = ((x * 255) / (w - 1)) as u8;
                let g = ((y * 255) / (h - 1)) as u8;
                let b = (((x + y) * 255) / (w + h - 2)) as u8;
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let astc = encode_rgba_to_astc_6x6(w, h, &rgba).unwrap();
        let (dw, dh, dec) = decode_astc_file_top_down(&astc);
        assert_eq!((dw, dh), (w, h));
        let psnr = compute_psnr(&rgba, &dec);
        assert!(psnr > 26.5, "expected 2D gradient PSNR > 26.5 dB, got {psnr:.2}");
        // Verify top-left is dark & bottom-right is bright (no vertical flip)
        assert!(dec[1] < 40, "top-left green should be small: {}", dec[1]);
        let br_idx = (((h - 1) * w + (w - 1)) * 4) as usize;
        assert!(dec[br_idx + 1] > 215, "bottom-right green should be large: {}", dec[br_idx + 1]);

        // Smooth 1D luminance/color gradient should exceed 35 dB
        let mut grad1d = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let t = ((x + y) * 255) / (w + h - 2);
                grad1d.extend_from_slice(&[t as u8, (t / 2) as u8, (255 - t) as u8, 255]);
            }
        }
        let astc1d = encode_rgba_to_astc_6x6(w, h, &grad1d).unwrap();
        let (_, _, dec1d) = decode_astc_file_top_down(&astc1d);
        let psnr1d = compute_psnr(&grad1d, &dec1d);
        assert!(psnr1d > 35.0, "expected 1D gradient PSNR > 35 dB, got {psnr1d:.2}");
    }

    #[test]
    fn roundtrip_checkerboard_and_alpha_to_gz() {
        let w = 18u32;
        let h = 12u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let is_hi = ((x / 3) + (y / 3)) % 2 == 0;
                let a = if y < h / 2 { 255 } else { 120 };
                if is_hi {
                    rgba.extend_from_slice(&[240, 200, 60, a]);
                } else {
                    rgba.extend_from_slice(&[30, 50, 140, a]);
                }
            }
        }
        let img = image::RgbaImage::from_raw(w, h, rgba.clone()).unwrap();
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();

        let gz = encode_image_bytes_to_astc_gz(&png_bytes, 1024).unwrap();
        assert_eq!(&gz[..2], &[0x1F, 0x8B]);
        let mut dec_gz = flate2::read::GzDecoder::new(&gz[..]);
        let mut astc = Vec::new();
        std::io::Read::read_to_end(&mut dec_gz, &mut astc).unwrap();
        let (dw, dh, dec) = decode_astc_file_top_down(&astc);
        assert_eq!((dw, dh), (w, h));
        let psnr = compute_psnr(&rgba, &dec);
        assert!(psnr > 26.0, "expected checkerboard/alpha PSNR > 26 dB, got {psnr:.2}");
    }
}
