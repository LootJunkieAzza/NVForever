//! The brightest texels a texture shows over a rectangle of texture coordinates
//! ([`texel_max`]): the most a shape whose coordinates all fall there can draw (the openings
//! of seamless doors, fnv-world `opening`, #5771).

use crate::{decode_blocks_rect, to_rgba8_rect, Dds, Format};

/// Texels read at most ([`texel_max`]): a rectangle holding more on a level is read on a
/// coarser one [design].
pub const MAX_TEXELS: u32 = 4096;

/// The largest red, green, blue and alpha (0..1, each its own) of the texels that bilinear taps
/// between texture coordinates `lo` and `hi` (each `[u, v]`) reach, the texture repeating past
/// 0..1 (a span of 1 or more takes the whole axis). Read on the finest mip level on which they
/// hold no more than [`MAX_TEXELS`] texels (the coarsest else), decoding only those: on a
/// coarser level a texel is the mean of finer ones, so a speck may not show there [design].
/// `None` when the file does not parse, a coordinate is not finite, or the format is not read
/// here (BC4, BC5, BC7).
pub fn texel_max(bytes: &[u8], lo: [f32; 2], hi: [f32; 2]) -> Option<[f32; 4]> {
    if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
        return None;
    }
    let dds = Dds::parse(bytes).ok()?;
    let face = dds.levels.first()?;
    let spans = |level: usize| {
        let (w, h) = dds.header.level_dims(level as u32);
        (axis(lo[0], hi[0], w), axis(lo[1], hi[1], h), w, h)
    };
    let count = |r: &[(u32, u32)]| r.iter().map(|(a, b)| b - a).sum::<u32>();
    let level = (0..face.len()).find(|&l| {
        let (x, y, ..) = spans(l);
        count(&x).saturating_mul(count(&y)) <= MAX_TEXELS
    });
    let level = level.unwrap_or(face.len().checked_sub(1)?);
    let (xs, ys, w, h) = spans(level);
    let mut best = [0u8; 4];
    for &(x0, x1) in &xs {
        for &(y0, y1) in &ys {
            let rect = [x0, y0, x1 - x0, y1 - y0];
            let rgba = match dds.format {
                Format::Dxt1 | Format::Dxt3 | Format::Dxt5 => decode_blocks_rect(dds.format, w, h, face[level], rect)?,
                f if f.bytes_per_pixel().is_some() => to_rgba8_rect(f, w, h, face[level], rect)?,
                _ => return None,
            };
            for p in rgba.as_chunks::<4>().0 {
                best = std::array::from_fn(|k| best[k].max(p[k]));
            }
        }
    }
    Some(best.map(|c| f32::from(c) / 255.0))
}

/// The texel ranges (start, end; at most two, the second wrapped round from the first texel)
/// that bilinear taps between coordinates `lo` and `hi` read along one axis of `size` texels:
/// from the texel left of `lo`'s tap to the one right of `hi`'s.
fn axis(lo: f32, hi: f32, size: u32) -> Vec<(u32, u32)> {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let n = i64::from(size);
    let first = (lo * size as f32 - 0.5).floor() as i64;
    let last = (hi * size as f32 - 0.5).floor() as i64 + 1;
    if last - first + 1 >= n {
        return vec![(0, size)];
    }
    let a = first.rem_euclid(n);
    let b = a + (last - first);
    if b < n {
        vec![(a as u32, (b + 1) as u32)]
    } else {
        vec![(a as u32, size), (0, (b - n + 1) as u32)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DXT1 file of `w` by `h` texels with `mips` levels, its blocks `blocks` (8 bytes each,
    /// level after level).
    fn dxt1(w: u32, h: u32, mips: u32, blocks: &[[u8; 8]]) -> Vec<u8> {
        let mut bytes = vec![0; crate::HEADER_LEN];
        bytes[..4].copy_from_slice(b"DDS ");
        for (offset, value) in [(4, 124u32), (8, 0x21007), (12, h), (16, w), (28, mips), (76, 32), (80, 4)] {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes[84..88].copy_from_slice(b"DXT1");
        bytes.extend(blocks.iter().flatten());
        bytes
    }

    const BLACK: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 0];
    const WHITE: [u8; 8] = [0xFF, 0xFF, 0, 0, 0, 0, 0, 0];

    /// #5771: an 8 by 8 texture of four blocks, black, white, transparent and black: a tap
    /// reads its neighbours (across a block's edge, and round the texture's edge), a span of
    /// 1 or more reads it all.
    #[test]
    fn the_brightest_texels_where_coordinates_reach() {
        let clear = [0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        let tex = dxt1(8, 8, 1, &[BLACK, WHITE, clear, BLACK]);
        let at = |u: f32, v: f32| texel_max(&tex, [u, v], [u, v]);
        assert_eq!(at(1.5 / 8.0, 1.5 / 8.0), Some([0.0, 0.0, 0.0, 1.0]), "inside the black block");
        assert_eq!(at(3.9 / 8.0, 1.5 / 8.0), Some([1.0, 1.0, 1.0, 1.0]), "its tap reaches the white block");
        assert_eq!(at(0.01 / 8.0, 1.5 / 8.0), Some([1.0, 1.0, 1.0, 1.0]), "round the edge to the white block");
        assert_eq!(at(1.5 / 8.0, 5.5 / 8.0), Some([0.0, 0.0, 0.0, 0.0]), "inside the transparent block");
        assert_eq!(texel_max(&tex, [0.0, 0.0], [1.0, 1.0]), Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(texel_max(&tex, [0.0, f32::NAN], [1.0, 1.0]), None);
        assert_eq!(texel_max(b"not a texture", [0.0; 2], [1.0; 2]), None);
    }

    /// #5771: the taps' texels along an axis: the neighbours of a coordinate, and round the
    /// texture's edge; a span of 1 the whole axis.
    #[test]
    fn taps_reach_their_neighbours_and_wrap() {
        assert_eq!(axis(0.0, 1.0, 128), vec![(0, 128)]);
        assert_eq!(axis(0.25, 0.25, 8), vec![(1, 3)]);
        assert_eq!(axis(-0.01, -0.01, 8), vec![(7, 8), (0, 1)]);
        assert_eq!(axis(0.99, 1.01, 8), vec![(7, 8), (0, 1)]);
    }

    /// #5771: a rectangle holding more than [`MAX_TEXELS`] texels on the top level is read on
    /// the first level where it holds no more: a 128 by 128 texture black on its top level and
    /// white on its second reads white whole, black at a point.
    #[test]
    fn a_wide_rectangle_is_read_on_a_coarser_level() {
        let blocks: Vec<[u8; 8]> = std::iter::repeat_n(BLACK, 32 * 32).chain(std::iter::repeat_n(WHITE, 16 * 16)).collect();
        let tex = dxt1(128, 128, 2, &blocks);
        assert_eq!(texel_max(&tex, [0.0, 0.0], [1.0, 1.0]), Some([1.0, 1.0, 1.0, 1.0]), "64 by 64 texels on the second level");
        assert_eq!(texel_max(&tex, [0.5, 0.5], [0.5, 0.5]), Some([0.0, 0.0, 0.0, 1.0]), "four on the first");
    }
}
