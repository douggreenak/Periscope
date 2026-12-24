//! Work on whole RGBA pictures, spread over the processor's cores: these run
//! after decoding and would otherwise take as long again.

use image::metadata::Orientation;
use rayon::prelude::*;

/// Rows handled together: large enough to be worth a thread.
const BAND: usize = 64;

/// Turns or mirrors a picture. Returns the pixels, width and height.
pub(crate) fn orient(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    orientation: Orientation,
) -> (Vec<u8>, u32, u32) {
    use Orientation::*;
    if orientation == NoTransforms {
        return (pixels, width, height);
    }
    let (w, h) = (width as usize, height as usize);
    let turned = matches!(
        orientation,
        Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH
    );
    let (out_w, out_h) = if turned { (h, w) } else { (w, h) };
    let (source, _) = pixels.as_chunks::<4>();
    // Where the pixel shown at (x, y) comes from.
    let from = move |x: usize, y: usize| match orientation {
        NoTransforms => y * w + x,
        FlipHorizontal => y * w + (w - 1 - x),
        FlipVertical => (h - 1 - y) * w + x,
        Rotate180 => (h - 1 - y) * w + (w - 1 - x),
        Rotate90 => (h - 1 - x) * w + y,
        Rotate270 => x * w + (w - 1 - y),
        Rotate90FlipH => x * w + y,
        Rotate270FlipH => (h - 1 - x) * w + (w - 1 - y),
    };
    let mut out = vec![0u8; pixels.len()];
    out.par_chunks_mut((out_w * 4 * BAND).max(1))
        .enumerate()
        .for_each(|(band, rows)| {
            let (rows, _) = rows.as_chunks_mut::<4>();
            let height = rows.len() / out_w;
            // Square tiles keep both pictures' memory close together.
            for left in (0..out_w).step_by(BAND) {
                for dy in 0..height {
                    let y = band * BAND + dy;
                    let right = (left + BAND).min(out_w);
                    for x in left..right {
                        rows[dy * out_w + x] = source[from(x, y)];
                    }
                }
            }
        });
    (out, out_w as u32, out_h as u32)
}

/// Adds an opaque alpha channel.
pub(crate) fn rgb_to_rgba(rgb: &[u8], width: u32) -> Vec<u8> {
    let w = (width as usize).max(1);
    let mut out = vec![0u8; rgb.len() / 3 * 4];
    out.par_chunks_mut(w * 4 * BAND)
        .zip(rgb.par_chunks(w * 3 * BAND))
        .for_each(|(out, rgb)| {
            for (to, from) in out.chunks_exact_mut(4).zip(rgb.chunks_exact(3)) {
                to.copy_from_slice(&[from[0], from[1], from[2], 255]);
            }
        });
    out
}

pub(crate) fn premultiply(pixels: &mut [u8]) {
    pixels.par_chunks_mut(64 * 1024).for_each(|chunk| {
        for p in chunk.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a != 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * a + 127) / 255) as u8;
                }
            }
        }
    });
}

/// Swaps red and blue, between RGBA and BGRA.
pub(crate) fn swap_red_blue(pixels: &mut [u8]) {
    pixels.par_chunks_mut(64 * 1024).for_each(|chunk| {
        for p in chunk.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
    });
}

/// Shrinks by averaging every source pixel that falls in each new one.
pub(crate) fn shrink(pixels: &[u8], width: u32, height: u32, to_w: u32, to_h: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let (tw, th) = (to_w as usize, to_h as usize);
    // The source span each output column covers.
    let span = |i: usize, from: usize, to: usize| {
        let start = i * from / to;
        start..((i + 1) * from / to).max(start + 1)
    };
    let columns: Vec<_> = (0..tw).map(|x| span(x, w, tw)).collect();
    let mut out = vec![0u8; tw * th * 4];
    out.par_chunks_mut((tw * 4).max(1))
        .enumerate()
        .for_each(|(y, row)| {
            let mut sums = vec![[0u32; 4]; tw];
            let rows = span(y, h, th);
            let count = rows.len();
            for sy in rows {
                let line = &pixels[sy * w * 4..(sy + 1) * w * 4];
                for (sum, column) in sums.iter_mut().zip(&columns) {
                    for p in line[column.start * 4..column.end * 4].chunks_exact(4) {
                        for c in 0..4 {
                            sum[c] += p[c] as u32;
                        }
                    }
                }
            }
            for ((out, sum), column) in row.chunks_exact_mut(4).zip(sums).zip(&columns) {
                let n = (count * column.len()) as u32;
                for c in 0..4 {
                    out[c] = ((sum[c] + n / 2) / n) as u8;
                }
            }
        });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, RgbaImage};

    #[test]
    fn turning_matches_the_image_library() {
        // Larger than a tile, and not a multiple of one.
        let (w, h) = (131, 70);
        let pixels: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
        for exif in 1..=8 {
            let orientation = Orientation::from_exif(exif).unwrap();
            let mut expected =
                DynamicImage::ImageRgba8(RgbaImage::from_raw(w, h, pixels.clone()).unwrap());
            expected.apply_orientation(orientation);
            let (got, gw, gh) = orient(pixels.clone(), w, h, orientation);
            assert_eq!((gw, gh), (expected.width(), expected.height()), "{exif}");
            assert_eq!(got, expected.into_rgba8().into_raw(), "{exif}");
        }
    }

    #[test]
    fn shrinking_averages_every_pixel() {
        // Four solid quarters of a 4x4 picture become four pixels.
        let mut pixels = Vec::new();
        for y in 0..4u8 {
            for x in 0..4u8 {
                pixels.extend([x / 2 * 100, y / 2 * 100, 10, 255]);
            }
        }
        let small = shrink(&pixels, 4, 4, 2, 2);
        assert_eq!(
            small,
            [0, 0, 10, 255, 100, 0, 10, 255, 0, 100, 10, 255, 100, 100, 10, 255]
        );
        // Sizes that do not divide evenly stay in bounds.
        assert_eq!(shrink(&pixels, 4, 4, 3, 1).len(), 12);
        assert_eq!(
            rgb_to_rgba(&[1, 2, 3, 4, 5, 6], 2),
            [1, 2, 3, 255, 4, 5, 6, 255]
        );
    }
}
