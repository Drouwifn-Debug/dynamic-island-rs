//! Colours: the accent of the island follows the cover of the playing track.

pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let d = mx - mn;
    let h = if d < 1e-6 {
        0.0
    } else if mx == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    let s = if mx < 1e-6 { 0.0 } else { d / mx };
    (h, s, mx)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let i = h6.floor();
    let f = h6 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// The colour that dominates the cover (saturated and not too dark pixels count more), as a bright accent.
pub fn accent_from_rgba(rgba: &[u8], w: usize, h: usize) -> [u8; 3] {
    let mut acc = [0f64; 3];
    let mut wsum = 0f64;
    let step = ((w * h) / 4000).max(1);
    let mut i = 0;
    while i < w * h {
        let (r, g, b) = (rgba[i * 4] as f32 / 255.0, rgba[i * 4 + 1] as f32 / 255.0, rgba[i * 4 + 2] as f32 / 255.0);
        let (_, s, v) = rgb_to_hsv(r, g, b);
        let wt = (s * s * (0.25 + v)) as f64 + 0.002;
        acc[0] += r as f64 * wt;
        acc[1] += g as f64 * wt;
        acc[2] += b as f64 * wt;
        wsum += wt;
        i += step;
    }
    if wsum <= 0.0 {
        return [120, 130, 160];
    }
    let (r, g, b) = ((acc[0] / wsum) as f32, (acc[1] / wsum) as f32, (acc[2] / wsum) as f32);
    let (h, s, v) = rgb_to_hsv(r, g, b);
    let (r, g, b) = hsv_to_rgb(h, s.max(0.35).min(0.9), v.max(0.78));
    [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
}

pub fn mix3(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// The colour that tints the glass (the old "Get-Tint"): the cover is shrunk to 8x8, saturated mid-bright pixels count more,
/// very dark covers are lifted a little so the glass still gets some colour.
pub fn tint_from_rgba(rgba: &[u8], w: usize, h: usize) -> Option<[u8; 3]> {
    if w < 2 || h < 2 || rgba.len() < w * h * 4 {
        return None;
    }
    let (mut sr, mut sg, mut sb, mut sw) = (0f64, 0f64, 0f64, 0f64);
    for cy in 0..8 {
        for cx in 0..8 {
            let (x0, x1) = (cx * w / 8, ((cx + 1) * w / 8).max(cx * w / 8 + 1).min(w));
            let (y0, y1) = (cy * h / 8, ((cy + 1) * h / 8).max(cy * h / 8 + 1).min(h));
            let (mut r, mut g, mut b, mut n) = (0f64, 0f64, 0f64, 0f64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 4;
                    r += rgba[i] as f64;
                    g += rgba[i + 1] as f64;
                    b += rgba[i + 2] as f64;
                    n += 1.0;
                }
            }
            let (r, g, b) = (r / n, g / n, b / n);
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let wt = (0.08 + ((mx - mn) / 255.0) * (1.0 - (mx - 150.0).abs() / 220.0)).max(0.02);
            sr += r * wt;
            sg += g * wt;
            sb += b * wt;
            sw += wt;
        }
    }
    if sw <= 0.0 {
        return None;
    }
    let (mut r, mut g, mut b) = (sr / sw, sg / sw, sb / sw);
    let m = r.max(g).max(b);
    if m < 90.0 && m > 0.0 {
        let k = 90.0 / m;
        r *= k;
        g *= k;
        b *= k;
    }
    Some([r.min(255.0) as u8, g.min(255.0) as u8, b.min(255.0) as u8])
}
