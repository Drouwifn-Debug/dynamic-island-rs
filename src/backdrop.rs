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
        small = box_blur_1(&small, ow, oh);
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

fn box_blur_1(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut tmp = vec![0f32; src.len()];
    for y in 0..h {
        for x in 0..w {
            let xl = x.saturating_sub(1);
            let xr = (x + 1).min(w - 1);
            for c in 0..3 {
                tmp[(y * w + x) * 3 + c] = (src[(y * w + xl) * 3 + c] + src[(y * w + x) * 3 + c] + src[(y * w + xr) * 3 + c]) / 3.0;
            }
        }
    }
    let mut out = vec![0f32; src.len()];
    for y in 0..h {
        let yu = y.saturating_sub(1);
        let yd = (y + 1).min(h - 1);
        for x in 0..w {
            for c in 0..3 {
                out[(y * w + x) * 3 + c] = (tmp[(yu * w + x) * 3 + c] + tmp[(y * w + x) * 3 + c] + tmp[(yd * w + x) * 3 + c]) / 3.0;
            }
        }
    }
    out
}
