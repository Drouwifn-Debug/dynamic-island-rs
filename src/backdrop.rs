//! Turns the raw grab of the screen behind the panel into the small, slightly blurred snapshot the lens looks through.

use crate::lens::Snapshot;

/// A rectangle in raw grab pixels: x, y, width, height.
pub type Hole = (usize, usize, usize, usize);

/// `raw` is BGRA (what GDI gives), `w * h` pixels. `hole` is the place of the island itself: Windows puts it into the grab,
/// so it is painted over with the neighbouring pixels (a horizontal gradient). `down` is the reduction factor.
pub fn prepare(raw: &[u8], w: usize, h: usize, hole: Option<Hole>, down: usize) -> Option<Snapshot> {
    // a light blur, so the lens does not show single pixels, and a little more colour, like the glass of the phone
    prepare_with(raw, w, h, hole, down, 3, 1.3)
}

/// The same with a chosen blur (`passes` box passes of radius 1 each way) and saturation: plain frosted glass wants more.
pub fn prepare_with(raw: &[u8], w: usize, h: usize, hole: Option<Hole>, down: usize, passes: usize, sat: f32) -> Option<Snapshot> {
    if w < 16 || h < 16 || raw.len() < w * h * 4 {
        return None;
    }
    let down = down.max(1);
    // BGRA -> RGBA, alpha forced to 255
    let mut px = vec![0u8; w * h * 4];
    for (d, s) in px.chunks_exact_mut(4).zip(raw.chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = 255;
    }
    if let Some((hx, hy, hw, hh)) = hole {
        let x0 = hx.min(w);
        let x1 = (hx + hw).min(w);
        for y in hy.min(h)..(hy + hh).min(h) {
            let l = if x0 > 0 { x0 - 1 } else { x1.min(w - 1) };
            let r = if x1 < w { x1 } else { x0.saturating_sub(1) };
            let lp = [px[(y * w + l) * 4], px[(y * w + l) * 4 + 1], px[(y * w + l) * 4 + 2]];
            let rp = [px[(y * w + r) * 4], px[(y * w + r) * 4 + 1], px[(y * w + r) * 4 + 2]];
            let span = (x1 - x0).max(1) as f32;
            for x in x0..x1 {
                let t = (x - x0) as f32 / span;
                for c in 0..3 {
                    px[(y * w + x) * 4 + c] = (lp[c] as f32 + (rp[c] as f32 - lp[c] as f32) * t) as u8;
                }
            }
        }
    }

    // reduce (box average)
    let ow = w / down;
    let oh = h / down;
    if ow < 8 || oh < 8 {
        return None;
    }
    let mut small = vec![0f32; ow * oh * 3];
    let area = (down * down) as f32;
    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0f32; 3];
            for dy in 0..down {
                let row = ((oy * down + dy) * w + ox * down) * 4;
                for dx in 0..down {
                    let i = row + dx * 4;
                    acc[0] += px[i] as f32;
                    acc[1] += px[i + 1] as f32;
                    acc[2] += px[i + 2] as f32;
                }
            }
            let o = (oy * ow + ox) * 3;
            small[o] = acc[0] / area;
            small[o + 1] = acc[1] / area;
            small[o + 2] = acc[2] / area;
        }
    }
    for _ in 0..passes {
        small = box_blur::<3>(&small, ow, oh, 1);
    }

    // the colour, and the mean brightness for the tint
    let mut out = vec![255u8; ow * oh * 4];
    let mut sum = 0f64;
    for i in 0..ow * oh {
        let (r, g, b) = (small[i * 3], small[i * 3 + 1], small[i * 3 + 2]);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        let (r, g, b) = (l + (r - l) * sat, l + (g - l) * sat, l + (b - l) * sat);
        out[i * 4] = r.clamp(0.0, 255.0) as u8;
        out[i * 4 + 1] = g.clamp(0.0, 255.0) as u8;
        out[i * 4 + 2] = b.clamp(0.0, 255.0) as u8;
        sum += l as f64;
    }
    Some(Snapshot { w: ow, h: oh, rgba: out, luma: (sum / (ow * oh) as f64 / 255.0) as f32 })
}

/// A box blur of radius `r` over `CH` interleaved channels with the edge pixels repeated. Running sums: a pass costs the
/// same whatever the radius.
fn box_blur<const CH: usize>(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let n = (2 * r + 1) as f32;
    let clamp = |v: isize, len: usize| v.clamp(0, len as isize - 1) as usize;
    let r = r as isize;
    let mut tmp = vec![0f32; src.len()];
    for y in 0..h {
        let row = &src[y * w * CH..(y + 1) * w * CH];
        let mut sum = [0f32; CH];
        for i in -r..=r {
            let x = clamp(i, w);
            for c in 0..CH {
                sum[c] += row[x * CH + c];
            }
        }
        for x in 0..w {
            let (add, sub) = (clamp(x as isize + r + 1, w), clamp(x as isize - r, w));
            for c in 0..CH {
                tmp[(y * w + x) * CH + c] = sum[c] / n;
                sum[c] += row[add * CH + c] - row[sub * CH + c];
            }
        }
    }
    // down the columns, a whole row of sums at a time
    let mut out = vec![0f32; src.len()];
    let len = w * CH;
    let mut sums = vec![0f32; len];
    for i in -r..=r {
        let y = clamp(i, h);
        for (s, v) in sums.iter_mut().zip(&tmp[y * len..(y + 1) * len]) {
            *s += v;
        }
    }
    for y in 0..h {
        for (o, s) in out[y * len..(y + 1) * len].iter_mut().zip(&sums) {
            *o = s / n;
        }
        let (add, sub) = (clamp(y as isize + r + 1, h), clamp(y as isize - r, h));
        for x in 0..len {
            sums[x] += tmp[add * len + x] - tmp[sub * len + x];
        }
    }
    out
}

/// A softer copy of a snapshot: `passes` box blurs of radius `r`.
pub fn soften(s: &Snapshot, r: usize, passes: usize) -> Snapshot {
    let mut v: Vec<f32> = s.rgba.iter().map(|&b| b as f32).collect();
    for _ in 0..passes {
        v = box_blur::<4>(&v, s.w, s.h, r);
    }
    Snapshot { w: s.w, h: s.h, rgba: v.iter().map(|&f| (f + 0.5).min(255.0) as u8).collect(), luma: s.luma }
}

// ---- the fast way, for pictures that keep coming: whole numbers in four lanes a pixel, so that the loops vectorize

/// The snapshot of a part of a live picture: `raw` is BGRA with `stride` pixels a row, the part starts at (`x0`, `y0`) and is
/// `w` x `h`. It is reduced `down` times, blurred `passes` times with 1-2-1 and given `sat` times the colour.
#[allow(clippy::too_many_arguments)]
pub fn live(raw: &[u8], stride: usize, x0: usize, y0: usize, w: usize, h: usize, down: usize, passes: usize, sat: f32) -> Option<Snapshot> {
    let down = down.max(1);
    let (ow, oh) = (w / down, h / down);
    if ow < 8 || oh < 8 || x0 + w > stride || raw.len() < (y0 + h) * stride * 4 {
        return None;
    }
    let mut v = reduce(raw, stride, x0, y0, ow, oh, down);
    smooth(&mut v, ow, oh, passes);
    // the colour, and the mean brightness
    let q = (sat * 256.0) as i32;
    let mut rgba = vec![255u8; ow * oh * 4];
    let mut sum = 0u64;
    for (d, p) in rgba.chunks_exact_mut(4).zip(v.chunks_exact(4)) {
        let (r, g, b) = (p[0] as i32, p[1] as i32, p[2] as i32);
        let l = (77 * r + 150 * g + 29 * b) >> 8;
        d[0] = ((l + (((r - l) * q) >> 8) + 32) >> 6).clamp(0, 255) as u8;
        d[1] = ((l + (((g - l) * q) >> 8) + 32) >> 6).clamp(0, 255) as u8;
        d[2] = ((l + (((b - l) * q) >> 8) + 32) >> 6).clamp(0, 255) as u8;
        sum += l as u64;
    }
    Some(Snapshot { w: ow, h: oh, rgba, luma: (sum as f64 / (ow * oh) as f64 / (64.0 * 255.0)) as f32 })
}

/// `soften` for live pictures: `passes` box blurs of radius `r`, in whole numbers.
pub fn soften_fast(s: &Snapshot, r: usize, passes: usize) -> Snapshot {
    let mut v: Vec<u16> = s.rgba.iter().map(|&b| (b as u16) << 6).collect();
    for _ in 0..passes {
        boxed(&mut v, s.w, s.h, r);
    }
    Snapshot { w: s.w, h: s.h, rgba: v.iter().map(|&x| ((x + 32) >> 6).min(255) as u8).collect(), luma: s.luma }
}

/// `down` x `down` pixels of a part of a BGRA picture become one: RGBX in 1/64 steps.
fn reduce(raw: &[u8], stride: usize, x0: usize, y0: usize, ow: usize, oh: usize, down: usize) -> Vec<u16> {
    let mut out = vec![0u16; ow * oh * 4];
    let mut sums = vec![0u32; ow * 4];
    // 64 / (down * down) in 1/65536
    let k = (64u32 << 16) / (down * down) as u32;
    for (oy, row) in out.chunks_exact_mut(ow * 4).enumerate() {
        sums.fill(0);
        for dy in 0..down {
            let src = &raw[((y0 + oy * down + dy) * stride + x0) * 4..][..ow * down * 4];
            for (s, block) in sums.chunks_exact_mut(4).zip(src.chunks_exact(down * 4)) {
                for p in block.chunks_exact(4) {
                    s[0] += p[2] as u32;
                    s[1] += p[1] as u32;
                    s[2] += p[0] as u32;
                }
            }
        }
        for (o, s) in row.iter_mut().zip(&sums) {
            *o = ((*s * k + 32768) >> 16) as u16;
        }
    }
    out
}

/// `passes` times the blur 1-2-1 across and down, the edge pixels repeated. `v` is `w` x `h` pixels of four lanes, each at
/// most 255 * 64 (so that the sums stay within 16 bits).
fn smooth(v: &mut [u16], w: usize, h: usize, passes: usize) {
    let len = w * 4;
    if w < 2 || h < 2 {
        return;
    }
    let mut tmp = vec![0u16; v.len()];
    for _ in 0..passes {
        for (src, dst) in v.chunks_exact(len).zip(tmp.chunks_exact_mut(len)) {
            for c in 0..4 {
                dst[c] = (3 * src[c] + src[c + 4] + 2) >> 2;
                dst[len - 4 + c] = (src[len - 8 + c] + 3 * src[len - 4 + c] + 2) >> 2;
            }
            for (((o, &a), &b), &c) in dst[4..len - 4].iter_mut().zip(&src[..len - 8]).zip(&src[4..len - 4]).zip(&src[8..]) {
                *o = (a + 2 * b + c + 2) >> 2;
            }
        }
        for (y, row) in v.chunks_exact_mut(len).enumerate() {
            let (a, b, c) = (&tmp[y.saturating_sub(1) * len..][..len], &tmp[y * len..][..len], &tmp[(y + 1).min(h - 1) * len..][..len]);
            for (((o, &a), &b), &c) in row.iter_mut().zip(a).zip(b).zip(c) {
                *o = (a + 2 * b + c + 2) >> 2;
            }
        }
    }
}

/// A box blur of radius `r` across and down over four lanes, the edge pixels repeated; running sums.
fn boxed(v: &mut [u16], w: usize, h: usize, r: usize) {
    if w == 0 || h == 0 || r == 0 {
        return;
    }
    let len = w * 4;
    let r = r as isize;
    let k = (1u32 << 16) / (2 * r as u32 + 1);
    let mean = |s: u32| ((s * k + 32768) >> 16) as u16;
    let mut tmp = vec![0u16; v.len()];
    for (src, dst) in v.chunks_exact(len).zip(tmp.chunks_exact_mut(len)) {
        let at = |i: isize| i.clamp(0, w as isize - 1) as usize * 4;
        let mut sum = [0u32; 4];
        for i in -r..=r {
            for c in 0..4 {
                sum[c] += src[at(i) + c] as u32;
            }
        }
        for x in 0..w {
            let (add, sub) = (at(x as isize + r + 1), at(x as isize - r));
            for c in 0..4 {
                dst[x * 4 + c] = mean(sum[c]);
                sum[c] = sum[c] + src[add + c] as u32 - src[sub + c] as u32;
            }
        }
    }
    let at = |i: isize| i.clamp(0, h as isize - 1) as usize * len;
    let mut sums = vec![0u32; len];
    for i in -r..=r {
        for (s, &a) in sums.iter_mut().zip(&tmp[at(i)..][..len]) {
            *s += a as u32;
        }
    }
    for (y, row) in v.chunks_exact_mut(len).enumerate() {
        for (o, &s) in row.iter_mut().zip(&sums) {
            *o = mean(s);
        }
        let (add, sub) = (&tmp[at(y as isize + r + 1)..][..len], &tmp[at(y as isize - r)..][..len]);
        for ((s, &a), &b) in sums.iter_mut().zip(add).zip(sub) {
            *s = *s + a as u32 - b as u32;
        }
    }
}

/// Frosts a premultiplied RGBA picture in place: `passes` box blurs of radius `r`, and `sat` times the colour.
pub fn frost_rgba(rgba: &mut [u8], w: usize, h: usize, r: usize, passes: usize, sat: f32) {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let mut v: Vec<f32> = rgba[..w * h * 4].iter().map(|&b| b as f32).collect();
    for _ in 0..passes {
        v = box_blur::<4>(&v, w, h, r);
    }
    for (d, p) in rgba.chunks_exact_mut(4).zip(v.chunks_exact(4)) {
        let l = 0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2];
        for c in 0..3 {
            // premultiplied: a colour stays within its alpha (the running sums may leave it a hair below zero)
            d[c] = (l + (p[c] - l) * sat).min(p[3]).max(0.0).round() as u8;
        }
        d[3] = (p[3] + 0.5).min(255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_snapshot_keeps_flat_colours_and_blurs_like_the_slow_one() {
        // a flat BGRA picture stays flat: no drift from the rounding, whatever the reduction
        let flat: Vec<u8> = [30u8, 140, 250, 255].iter().copied().cycle().take(64 * 48 * 4).collect();
        for down in [1, 2, 4] {
            let s = live(&flat, 64, 0, 0, 64, 48, down, 4, 1.0).unwrap();
            assert!(s.rgba.chunks_exact(4).all(|p| p == [250, 140, 30, 255]), "{down}");
            let soft = soften_fast(&s, 3, 3);
            assert!(soft.rgba.chunks_exact(4).all(|p| p == [250, 140, 30, 255]), "{down}");
        }
        // a dot: 1-2-1 across and down
        let mut dot = vec![0u16; 9 * 9 * 4];
        dot[(4 * 9 + 4) * 4] = 1600;
        smooth(&mut dot, 9, 9, 1);
        assert_eq!([dot[(4 * 9 + 4) * 4], dot[(4 * 9 + 3) * 4], dot[(3 * 9 + 3) * 4], dot[(4 * 9 + 2) * 4]], [400, 200, 100, 0]);
        // the running box blur gives what the float one gives
        let noise: Vec<u8> = (0..40 * 30 * 4).map(|i: u32| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
        let s = Snapshot { w: 40, h: 30, rgba: noise, luma: 0.5 };
        let (a, b) = (soften_fast(&s, 4, 3), soften(&s, 4, 3));
        assert!(a.rgba.iter().zip(&b.rgba).all(|(x, y)| x.abs_diff(*y) <= 1));
        // a part of a wider picture: only its own pixels
        let mut wide = vec![0u8; 100 * 20 * 4];
        for y in 0..20 {
            for x in 40..90 {
                wide[(y * 100 + x) * 4..][..4].copy_from_slice(&[10, 20, 200, 255]);
            }
        }
        let s = live(&wide, 100, 40, 2, 50, 16, 1, 2, 1.0).unwrap();
        assert!((s.w, s.h) == (50, 16) && s.rgba.chunks_exact(4).all(|p| p == [200, 20, 10, 255]));
        assert!(live(&wide, 100, 60, 0, 50, 16, 1, 0, 1.0).is_none() && live(&wide, 100, 0, 10, 50, 16, 1, 0, 1.0).is_none());
    }

    #[test]
    fn blur_keeps_a_flat_picture_and_spreads_a_dot() {
        let flat = vec![7f32; 10 * 6 * 3];
        assert!(box_blur::<3>(&flat, 10, 6, 4).iter().all(|v| (v - 7.0).abs() < 1e-3));
        let mut dot = vec![0f32; 9 * 9];
        dot[4 * 9 + 4] = 9.0;
        let out = box_blur::<1>(&dot, 9, 9, 1);
        assert!((out[4 * 9 + 4] - 1.0).abs() < 1e-4 && (out[3 * 9 + 3] - 1.0).abs() < 1e-4 && out[2 * 9 + 4].abs() < 1e-4);
    }
}
