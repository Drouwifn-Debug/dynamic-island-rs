//! Liquid glass in the shape of a capsule (a rectangle with round ends): the tab bar, the round close button beside it
//! and the droplet that glides from tab to tab. The glass of the panel itself is in `lens`; this one is small and can be
//! drawn again on every frame while it moves.
//!
//! What lies beneath shows through it: bent at the curved edge (the thick rim pulls in what is around), split into colours
//! at the rim, magnified in the droplet, frosted white in the bar. A bright edge catches the light from above and a soft
//! shadow lies under it.

use tiny_skia::Pixmap;

/// The shape and the looks of one piece of glass, in pixels of the picture it is drawn into.
#[derive(Clone, Copy, Debug)]
pub struct Capsule {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    /// magnification of what lies beneath (1 = none)
    pub mag: f32,
    /// width of the curved edge
    pub bevel: f32,
    /// how far the edge pulls in what is around it, as a part of `bevel`
    pub bend: f32,
    /// colour dispersion at the edge
    pub chroma: f32,
    /// the colour `tint` laid over the picture (the frosting), 0..1
    pub frost: f32,
    /// the colour of the frosting, red green blue
    pub tint: [u8; 3],
    /// brightness of the rim, 0..1
    pub rim: f32,
    /// the soft light just inside the rim, 0..1
    pub glow: f32,
    /// darkness of what bulges out above and below the band of half height `core` (the bar), 0..1
    pub shade: f32,
    pub core: f32,
    /// the rainbow of the edge, 0..1
    pub prism: f32,
    /// darkness of the soft shadow under it, 0..1
    pub shadow: f32,
    /// opacity of the whole piece, 0..1
    pub alpha: f32,
}

/// What lies beneath: premultiplied RGBA. Its pixel (0, 0) is at (`x`, `y`) of the picture that is drawn into, and it has
/// `k` pixels for each pixel of that picture.
pub struct Source<'a> {
    pub pix: &'a Pixmap,
    pub x: f32,
    pub y: f32,
    pub k: f32,
}

/// Draws the glass over `dst` (premultiplied; `bgra` = its channels are in the order of Windows, else RGBA).
pub fn draw(dst: &mut Pixmap, src: &Source, c: &Capsule, bgra: bool) {
    if c.alpha <= 0.003 || c.w < 2.0 || c.h < 2.0 || src.pix.width() < 2 || src.pix.height() < 2 {
        return;
    }
    let r = c.w.min(c.h) * 0.5;
    let (ix, iy) = (c.w * 0.5 - r, c.h * 0.5 - r);
    // the shadow: how soft, how far down
    let (soft, drop) = ((c.h * 0.24).max(2.0), c.h * 0.09);
    let pad = if c.shadow > 0.0 { soft + drop } else { 1.0 };
    let (dw, dh) = (dst.width() as i64, dst.height() as i64);
    let x0 = ((c.cx - c.w * 0.5 - pad).floor() as i64).clamp(0, dw);
    let x1 = ((c.cx + c.w * 0.5 + pad).ceil() as i64).clamp(0, dw);
    let y0 = ((c.cy - c.h * 0.5 - pad).floor() as i64).clamp(0, dh);
    let y1 = ((c.cy + c.h * 0.5 + pad).ceil() as i64).clamp(0, dh);
    let bevel = c.bevel.clamp(1.0, r.max(1.0));
    let glow_w = (bevel * 0.30).max(1.0);
    let (red, blue) = if bgra { (2usize, 0usize) } else { (0, 2) };
    let data = dst.data_mut();
    for y in y0..y1 {
        let py = y as f32 + 0.5 - c.cy;
        for x in x0..x1 {
            let px = x as f32 + 0.5 - c.cx;
            let (qx, qy) = (px.abs() - ix, py.abs() - iy);
            let (ox, oy) = (qx.max(0.0), qy.max(0.0));
            let out = if ox > 0.0 && oy > 0.0 { (ox * ox + oy * oy).sqrt() } else { ox + oy };
            // depth inside the shape (negative outside)
            let d = r - out - qx.max(qy).min(0.0);
            let cover = (d + 0.5).clamp(0.0, 1.0);
            let o = ((y * dw + x) * 4) as usize;
            if c.shadow > 0.0 && cover < 1.0 {
                let a = shadow_at(px, py - drop, ix, iy, r, soft) * c.shadow * c.alpha * (1.0 - cover);
                if a > 0.004 {
                    darken(&mut data[o..o + 4], a);
                }
            }
            if cover <= 0.0 {
                continue;
            }
            // the outward normal
            let (nx, ny) = if out > 1e-4 {
                (ox / out * px.signum(), oy / out * py.signum())
            } else if qx > qy {
                (px.signum(), 0.0)
            } else {
                (0.0, py.signum())
            };
            // the bend grows towards the very edge
            let t = (1.0 - d / bevel).clamp(0.0, 1.0);
            let m = c.bend * bevel * t * t;
            let (bx, by) = (c.cx + px / c.mag, c.cy + py / c.mag);
            let mut col = sample(src, bx + nx * m, by + ny * m);
            if c.chroma > 0.0 && m > 0.05 {
                let (hi, lo) = (m * (1.0 + c.chroma), m * (1.0 - c.chroma));
                col[0] = sample(src, bx + nx * hi, by + ny * hi)[0];
                col[2] = sample(src, bx + nx * lo, by + ny * lo)[2];
            }
            if c.frost > 0.0 {
                let [r, g, b] = c.tint;
                for (v, t) in col.iter_mut().zip([r as f32, g as f32, b as f32, 255.0]) {
                    *v += (t - *v) * c.frost;
                }
            }
            if c.shade > 0.0 {
                // what bulges out of the bar shows the dark around it: an arc above and one below
                let beyond = ((py.abs() - c.core + 1.0) * 0.5).clamp(0.0, 1.0) * ((d - 0.8) * 0.6).clamp(0.0, 1.0);
                let k = 1.0 - c.shade * beyond;
                for v in col.iter_mut().take(3) {
                    *v *= k;
                }
            }
            if c.prism > 0.0 && d < 5.0 {
                // the rim splits the light: warm on two corners, cold on the other two
                let band = (1.0 - (d - 1.8).abs() / 2.4).max(0.0);
                let corner = 0.25 + 1.5 * (nx * ny).abs();
                let k = (c.prism * band * corner).min(0.7);
                let tint = if nx * ny > 0.0 { [60.0, 190.0, 255.0] } else { [255.0, 150.0, 60.0] };
                for (v, t) in col.iter_mut().zip(tint) {
                    *v += (t - *v) * k;
                }
            }
            if c.rim > 0.0 {
                // the light comes from above, a little from the left
                let lit = (0.30 + 0.70 * ny * ny) * if ny > 0.0 { 0.8 } else { 1.0 } + 0.12 * (-nx).max(0.0);
                let line = (1.5 - d).clamp(0.0, 1.0);
                let glow = (-d.max(0.0) / glow_w).exp() * c.glow;
                let hl = (c.rim * lit * line.max(glow)).min(1.0);
                for v in col.iter_mut() {
                    *v += (255.0 - *v) * hl;
                }
            }
            let a = cover * c.alpha;
            let p = &mut data[o..o + 4];
            let mix = |d: u8, s: f32| (s * a + d as f32 * (1.0 - a) + 0.5).min(255.0) as u8;
            p[red] = mix(p[red], col[0]);
            p[1] = mix(p[1], col[1]);
            p[blue] = mix(p[blue], col[2]);
            p[3] = mix(p[3], col[3]);
        }
    }
}

/// How dark the soft shadow is at (px, py) from the middle of the (moved down) shape: 1 well inside, 0 `soft` outside.
#[inline]
fn shadow_at(px: f32, py: f32, ix: f32, iy: f32, r: f32, soft: f32) -> f32 {
    let (qx, qy) = (px.abs() - ix, py.abs() - iy);
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    let s = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r;
    let f = ((soft - s) / (2.0 * soft)).clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

/// Black of opacity `a` over a premultiplied pixel.
#[inline]
fn darken(p: &mut [u8], a: f32) {
    let k = 1.0 - a;
    for v in p.iter_mut().take(3) {
        *v = (*v as f32 * k + 0.5) as u8;
    }
    p[3] = (255.0 * a + p[3] as f32 * k + 0.5).min(255.0) as u8;
}

/// What lies beneath the point (x, y) of the picture that is drawn into: bilinear, premultiplied RGBA.
#[inline]
fn sample(s: &Source, x: f32, y: f32) -> [f32; 4] {
    let (w, h) = (s.pix.width() as usize, s.pix.height() as usize);
    let u = ((x - s.x) * s.k - 0.5).clamp(0.0, (w - 1) as f32 - 0.001);
    let v = ((y - s.y) * s.k - 0.5).clamp(0.0, (h - 1) as f32 - 0.001);
    let (x0, y0) = (u as usize, v as usize);
    let (fx, fy) = (u - x0 as f32, v - y0 as f32);
    let i = (y0 * w + x0) * 4;
    let d = s.pix.data();
    let (a, b) = (&d[i..i + 8], &d[i + w * 4..i + w * 4 + 8]);
    let mut out = [0f32; 4];
    for (k, o) in out.iter_mut().enumerate() {
        let top = a[k] as f32 + (a[k + 4] as f32 - a[k] as f32) * fx;
        let bottom = b[k] as f32 + (b[k + 4] as f32 - b[k] as f32) * fx;
        *o = top + (bottom - top) * fy;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                p.data_mut()[i..i + 4].copy_from_slice(&f(x, y));
            }
        }
        p
    }

    fn at(p: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width() + x) * 4) as usize;
        p.data()[i..i + 4].try_into().unwrap()
    }

    fn plain(cx: f32, cy: f32, w: f32, h: f32) -> Capsule {
        Capsule { cx, cy, w, h, mag: 1.0, bevel: 6.0, bend: 0.0, chroma: 0.0, frost: 0.0, tint: [255; 3], rim: 0.0, glow: 0.0, shade: 0.0, core: 0.0, prism: 0.0, shadow: 0.0, alpha: 1.0 }
    }

    #[test]
    fn only_the_shape_is_drawn_and_the_frost_whitens_it() {
        let src = filled(100, 40, |_, _| [100, 0, 0, 255]);
        let mut out = Pixmap::new(100, 40).unwrap();
        let c = Capsule { frost: 0.5, ..plain(50.0, 20.0, 60.0, 20.0) };
        draw(&mut out, &Source { pix: &src, x: 0.0, y: 0.0, k: 1.0 }, &c, false);
        assert_eq!(at(&out, 50, 20), [178, 128, 128, 255]);
        // outside the capsule, and in the corner of its box, nothing
        assert_eq!(at(&out, 5, 20), [0, 0, 0, 0]);
        assert_eq!(at(&out, 21, 11), [0, 0, 0, 0]);
    }

    #[test]
    fn the_frost_takes_the_colour_of_the_tint() {
        let src = filled(100, 40, |_, _| [100, 0, 0, 255]);
        let mut out = Pixmap::new(100, 40).unwrap();
        let c = Capsule { frost: 0.5, tint: [0, 200, 40], ..plain(50.0, 20.0, 60.0, 20.0) };
        draw(&mut out, &Source { pix: &src, x: 0.0, y: 0.0, k: 1.0 }, &c, false);
        assert_eq!(at(&out, 50, 20), [50, 100, 20, 255]);
    }

    #[test]
    fn windows_order_swaps_red_and_blue() {
        let src = filled(40, 40, |_, _| [200, 10, 30, 255]);
        let mut out = Pixmap::new(40, 40).unwrap();
        draw(&mut out, &Source { pix: &src, x: 0.0, y: 0.0, k: 1.0 }, &plain(20.0, 20.0, 30.0, 30.0), true);
        assert_eq!(at(&out, 20, 20), [30, 10, 200, 255]);
    }

    #[test]
    fn the_droplet_magnifies_around_its_middle() {
        // a white line 6 px right of the middle is seen 12 px right of it, twice as large
        let src = filled(80, 80, |x, _| if (45..47).contains(&x) { [255, 255, 255, 255] } else { [0, 0, 0, 255] });
        let mut out = Pixmap::new(80, 80).unwrap();
        let c = Capsule { mag: 2.0, ..plain(40.0, 40.0, 60.0, 60.0) };
        draw(&mut out, &Source { pix: &src, x: 0.0, y: 0.0, k: 1.0 }, &c, false);
        assert!(at(&out, 51, 40)[0] > 200, "{:?}", at(&out, 51, 40));
        assert!(at(&out, 46, 40)[0] < 50, "{:?}", at(&out, 46, 40));
    }

    #[test]
    fn a_finer_source_and_a_shadow_around() {
        let src = filled(160, 80, |x, _| if x >= 80 { [0, 200, 0, 255] } else { [0, 0, 200, 255] });
        let mut out = filled(80, 40, |_, _| [255, 255, 255, 255]);
        let c = Capsule { shadow: 0.5, ..plain(40.0, 16.0, 40.0, 16.0) };
        // two source pixels per pixel, the source starting at the corner
        draw(&mut out, &Source { pix: &src, x: 0.0, y: 0.0, k: 2.0 }, &c, false);
        assert_eq!(at(&out, 30, 16), [0, 0, 200, 255]);
        assert_eq!(at(&out, 50, 16), [0, 200, 0, 255]);
        // the shadow below the shape darkens the white
        let below = at(&out, 40, 26);
        assert!(below[0] < 250 && below[3] == 255, "{below:?}");
        assert_eq!(at(&out, 2, 2), [255, 255, 255, 255]);
    }
}
