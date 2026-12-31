//! The island, layer by layer, like the XAML of the PowerShell version:
//!
//!   glass (blurred backdrop, opacity) -> tint (colour + alpha) -> colour wash -> content layers -> shine -> sweep light
//!
//! then `shadow` is drawn under it and `rim` over it. All the "relative" layers (wash, shine, rim) are laid over the island as
//! it is right now, so they grow and shrink with it. The result is premultiplied BGRA (what a layered window wants).

use crate::draw::{blur_alpha, fill, rrect, stroke_shader};
use tiny_skia::*;

/// The island in frame pixels: top left corner, size and corner radius.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl Shape {
    fn radius(&self) -> f32 {
        self.r.min(self.w * 0.5).min(self.h * 0.5).max(0.0)
    }
}

/// The picture of the glass (opaque, premultiplied RGBA) placed with its top left corner at (left, top).
pub struct GlassRef<'a> {
    pub pix: &'a Pixmap,
    pub left: i32,
    pub top: i32,
    pub opacity: f32,
}

pub struct Material<'a> {
    pub glass: Option<GlassRef<'a>>,
    /// colour 0..255 and alpha 0..255 (not premultiplied)
    pub tint: [f32; 4],
    /// colour of the two glows and the opacity of both
    pub wash: Option<([f32; 3], f32)>,
    /// opacity of the vertical shine (1 with glass, half without)
    pub shine: f32,
}

/// A premultiplied RGBA picture over the glass. `top` may be fractional (the panel glides up while it opens).
pub struct LayerRef<'a> {
    pub pix: &'a Pixmap,
    pub left: i32,
    pub top: f32,
    pub alpha: f32,
}

/// The soft highlight that glides over the glass while the panel opens: `x` = place in DIP from the left edge of the island.
#[derive(Clone, Copy, Debug)]
pub struct Sweep {
    pub x: f32,
    pub alpha: f32,
    /// width of the band (DIP), its opacity in the middle and its colour
    pub width: f32,
    pub peak: f32,
    pub color: [u8; 3],
}

impl Sweep {
    /// The wide white light of the pill.
    pub fn white(x: f32, alpha: f32) -> Sweep {
        Sweep { x, alpha, width: 130.0, peak: 88.0 / 255.0, color: [255; 3] }
    }
}

/// Vertical white gradient over the whole island (position 0..1, opacity).
pub const SHINE: [(f32, f32); 4] = [(0.0, 52.0 / 255.0), (0.32, 12.0 / 255.0), (0.6, 0.0), (1.0, 16.0 / 255.0)];

#[inline(always)]
fn d255(v: u32) -> u32 {
    let t = v + 128;
    (t + (t >> 8)) >> 8
}

fn shine_at(t: f32) -> f32 {
    let mut a = SHINE[SHINE.len() - 1].1;
    for k in 1..SHINE.len() {
        if t <= SHINE[k].0 {
            let (p0, a0) = SHINE[k - 1];
            let (p1, a1) = SHINE[k];
            a = a0 + (a1 - a0) * ((t - p0) / (p1 - p0).max(1e-6)).clamp(0.0, 1.0);
            break;
        }
    }
    a
}

/// Source-over of premultiplied RGBA `src` (times `la8`, 0..255) onto `dst`, pixel by pixel.
#[inline]
fn blend_row(dst: &mut [u8], src: &[u8], la8: u32) {
    for (d, p) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        if p[3] == 0 {
            continue;
        }
        let sa = d255(p[3] as u32 * la8);
        let isa = 255 - sa;
        for c in 0..3 {
            d[c] = (d255(p[c] as u32 * la8) + d255(d[c] as u32 * isa)).min(255) as u8;
        }
        d[3] = (sa + d255(d[3] as u32 * isa)).min(255) as u8;
    }
}

struct Ctx<'a> {
    sh: Shape,
    s: f32,
    fw: i32,
    xa: i32,
    xb: i32,
    n: usize,
    y0: i32,
    r: f32,
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    tp: [u8; 3],
    glass: Option<&'a GlassRef<'a>>,
    glut: Vec<u8>,
    galpha: u8,
    tile: [u8; 4],
    wash: bool,
    nc: usize,
    cnx1: Vec<f32>,
    cnx2: Vec<f32>,
    wlut: [Vec<u8>; 3],
    wop: f32,
    shine: f32,
    layers: &'a [LayerRef<'a>],
    sweep: Option<Sweep>,
    sn: f32,
    cs: f32,
}

/// Draws the island into `out` (BGRA). Inside the shape the old content of `out` (the shadow) is replaced, the edge is smoothed.
/// A big island is drawn by several threads, each takes a band of rows.
pub fn compose(out: &mut Pixmap, sh: Shape, mat: &Material, layers: &[LayerRef], sweep: Option<Sweep>, s: f32) {
    let (fw, fh) = (out.width() as i32, out.height() as i32);
    let r = sh.radius();
    let (cx, cy) = (sh.x + sh.w * 0.5, sh.y + sh.h * 0.5);
    let (hx, hy) = (sh.w * 0.5 - r, sh.h * 0.5 - r);
    let y0 = (sh.y.floor() as i32 - 1).max(0);
    let y1 = ((sh.y + sh.h).ceil() as i32 + 1).min(fh);
    let xa = (sh.x.floor() as i32 - 1).max(0);
    let xb = ((sh.x + sh.w).ceil() as i32 + 1).min(fw);
    if xb <= xa || y1 <= y0 || sh.w < 1.0 || sh.h < 1.0 {
        return;
    }
    let n = (xb - xa) as usize;

    // tint, premultiplied
    let ta = mat.tint[3].round().clamp(0.0, 255.0) as u32;
    let ita = 255 - ta;
    let tp = [
        d255(mat.tint[0].round().clamp(0.0, 255.0) as u32 * ta) as u8,
        d255(mat.tint[1].round().clamp(0.0, 255.0) as u32 * ta) as u8,
        d255(mat.tint[2].round().clamp(0.0, 255.0) as u32 * ta) as u8,
    ];
    let glass = mat.glass.as_ref().filter(|g| g.opacity > 0.002);
    let bd8 = glass.map(|g| (g.opacity.clamp(0.0, 1.0) * 255.0).round() as u32).unwrap_or(0);
    // what a glass value adds under the tint
    let glut: Vec<u8> = (0..256u32).map(|g| d255(d255(g * bd8) * ita) as u8).collect();
    let galpha = (ta + d255(bd8 * ita)).min(255) as u8;
    let tile = [tp[0], tp[1], tp[2], ta as u8];

    // wash: the glows are laid over the island, their centres and radii are fractions of its size. The glows are very soft,
    // so they are measured every 4th pixel and every 4th row only, in between the values are interpolated.
    let wash = mat.wash.filter(|w| w.1 > 0.004);
    let nc = n / 4 + 2;
    let (cnx1, cnx2): (Vec<f32>, Vec<f32>) = if wash.is_some() {
        (
            (0..nc).map(|j| (((xa + 4 * j as i32) as f32 + 0.5 - (sh.x + 0.10 * sh.w)) / (1.05 * sh.w)).powi(2)).collect(),
            (0..nc).map(|j| (((xa + 4 * j as i32) as f32 + 0.5 - (sh.x + 0.92 * sh.w)) / (1.00 * sh.w)).powi(2)).collect(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let (wlut, wop): ([Vec<u8>; 3], f32) = match wash {
        Some((c, op)) => {
            let col = [c[0].clamp(0.0, 255.0) as u32, c[1].clamp(0.0, 255.0) as u32, c[2].clamp(0.0, 255.0) as u32];
            ([0, 1, 2].map(|k| (0..256u32).map(|a| d255(col[k] * a) as u8).collect()), op)
        }
        None => ([Vec::new(), Vec::new(), Vec::new()], 0.0),
    };
    let (sn, cs) = 16f32.to_radians().sin_cos();
    let ctx = Ctx { sh, s, fw, xa, xb, n, y0, r, cx, cy, hx, hy, tp, glass, glut, galpha, tile, wash: wash.is_some(), nc, cnx1, cnx2, wlut, wop, shine: mat.shine, layers, sweep, sn, cs };

    // bands of rows (a multiple of 4 each, the wash is measured every 4th row from the first one)
    let rows = (y1 - y0) as usize;
    let threads = if rows * n >= 120_000 { std::thread::available_parallelism().map(|v| v.get()).unwrap_or(1).min(4) } else { 1 };
    let data = out.data_mut();
    if threads <= 1 {
        compose_band(&ctx, &mut data[(y0 as usize * fw as usize) * 4..(y1 as usize * fw as usize) * 4], y0, y1);
        return;
    }
    let per = (rows.div_ceil(threads) + 3) / 4 * 4;
    let mut rest = &mut data[(y0 as usize * fw as usize) * 4..(y1 as usize * fw as usize) * 4];
    std::thread::scope(|sc| {
        let mut ya = y0;
        while ya < y1 {
            let yb = (ya + per as i32).min(y1);
            let (band, tail) = rest.split_at_mut(((yb - ya) as usize * fw as usize) * 4);
            rest = tail;
            let c = &ctx;
            sc.spawn(move || compose_band(c, band, ya, yb));
            ya = yb;
        }
    });
}

/// The rows `ya..yb` of the island; `dst` is the part of the frame that holds exactly these rows.
fn compose_band(c: &Ctx, dst: &mut [u8], ya: i32, yb: i32) {
    let Ctx { sh, s, fw, xa, xb, n, y0, r, cx, cy, hx, hy, tp, glass, ref glut, galpha, tile, nc, ref cnx1, ref cnx2, ref wlut, wop, shine, layers, sweep, sn, cs, .. } = *c;
    let wash = c.wash;
    let mut row = vec![0u8; n * 4];
    let mut tmp: Vec<u8> = Vec::new();
    let mut wc = vec![0f32; nc];
    let mut wrow = vec![0u8; n];
    let half_at = |y: f32| -> f32 {
        let dy = (y - cy).abs();
        if dy > sh.h * 0.5 {
            0.0
        } else if dy <= hy {
            sh.w * 0.5
        } else {
            let t = dy - hy;
            hx + (r * r - t * t).max(0.0).sqrt()
        }
    };
    for y in ya..yb {
        let fy = y as f32;

        // ---- glass + tint
        match glass {
            Some(g) => {
                let (pw, ph) = (g.pix.width() as i32, g.pix.height() as i32);
                let gy = (y - g.top).clamp(0, ph - 1);
                let grow = &g.pix.data()[(gy * pw * 4) as usize..((gy + 1) * pw * 4) as usize];
                // the part of the row that lies over the picture; the rest repeats its edge pixels
                let (i0, i1) = (((g.left - xa).clamp(0, n as i32)) as usize, ((g.left + pw - xa).clamp(0, n as i32)) as usize);
                let edge = |px: &mut [u8], g4: &[u8]| {
                    px[0] = tp[0] + glut[g4[0] as usize];
                    px[1] = tp[1] + glut[g4[1] as usize];
                    px[2] = tp[2] + glut[g4[2] as usize];
                    px[3] = galpha;
                };
                for (i, px) in row.chunks_exact_mut(4).enumerate().take(i0) {
                    let _ = i;
                    edge(px, &grow[0..4]);
                }
                if i1 > i0 {
                    let gx0 = ((xa + i0 as i32 - g.left) * 4) as usize;
                    for (px, g4) in row[i0 * 4..i1 * 4].chunks_exact_mut(4).zip(grow[gx0..gx0 + (i1 - i0) * 4].chunks_exact(4)) {
                        edge(px, g4);
                    }
                }
                for px in row[i1 * 4..].chunks_exact_mut(4) {
                    edge(px, &grow[(pw as usize - 1) * 4..pw as usize * 4]);
                }
            }
            None => {
                for px in row.chunks_exact_mut(4) {
                    px.copy_from_slice(&tile);
                }
            }
        }

        // ---- wash
        if wash {
            if (y - y0) % 4 == 0 {
                let ny1 = ((fy + 0.5 - (sh.y + 0.06 * sh.h)) / (1.15 * sh.h)).powi(2);
                let ny2 = ((fy + 0.5 - (sh.y + 1.00 * sh.h)) / (1.00 * sh.h)).powi(2);
                for j in 0..nc {
                    let a1 = (1.0 - (cnx1[j] + ny1).sqrt()).max(0.0) * (150.0 / 255.0);
                    let a2 = (1.0 - (cnx2[j] + ny2).sqrt()).max(0.0) * (125.0 / 255.0);
                    wc[j] = (a2 + a1 * (1.0 - a2)) * wop * 255.0;
                }
            }
            for (j, chunk) in wrow.chunks_mut(4).enumerate() {
                let (a, b) = (wc[j], wc[j + 1]);
                for (k, v) in chunk.iter_mut().enumerate() {
                    *v = (a + (b - a) * (k as f32 * 0.25) + 0.5) as u8;
                }
            }
            for (px, &wa) in row.chunks_exact_mut(4).zip(wrow.iter()) {
                let wa = wa as usize;
                let iw = 255 - wa as u32;
                px[0] = (wlut[0][wa] as u32 + d255(px[0] as u32 * iw)).min(255) as u8;
                px[1] = (wlut[1][wa] as u32 + d255(px[1] as u32 * iw)).min(255) as u8;
                px[2] = (wlut[2][wa] as u32 + d255(px[2] as u32 * iw)).min(255) as u8;
                px[3] = (wa as u32 + d255(px[3] as u32 * iw)).min(255) as u8;
            }
        }

        // ---- content layers
        for l in layers {
            let la8 = (l.alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            if la8 == 0 {
                continue;
            }
            let (lw, lh) = (l.pix.width() as i32, l.pix.height() as i32);
            let sy = fy - l.top;
            let i0 = sy.floor() as i32;
            let f8 = ((sy - i0 as f32) * 256.0) as u32;
            if i0 >= lh || i0 + 1 < 0 {
                continue;
            }
            let (xs, xe) = (l.left.max(xa), (l.left + lw).min(xb));
            if xe <= xs {
                continue;
            }
            let cnt = (xe - xs) as usize;
            let d = l.pix.data();
            let seg = |i: i32| -> Option<&[u8]> {
                if i < 0 || i >= lh {
                    None
                } else {
                    Some(&d[((i * lw + (xs - l.left)) * 4) as usize..][..cnt * 4])
                }
            };
            let dst_seg = &mut row[((xs - xa) * 4) as usize..][..cnt * 4];
            let (r0, r1) = (seg(i0), if f8 > 0 { seg(i0 + 1) } else { None });
            if f8 == 0 {
                if let Some(a) = r0 {
                    blend_row(dst_seg, a, la8);
                }
            } else {
                // between two rows: a vertical blend first
                tmp.clear();
                tmp.resize(cnt * 4, 0);
                for (i, v) in tmp.iter_mut().enumerate() {
                    let a = r0.map_or(0u32, |r| r[i] as u32);
                    let b = r1.map_or(0u32, |r| r[i] as u32);
                    *v = ((a * (256 - f8) + b * f8) >> 8) as u8;
                }
                blend_row(dst_seg, &tmp, la8);
            }
        }

        // ---- shine (above the contents)
        let sa = (shine_at((fy + 0.5 - sh.y) / sh.h) * shine * 255.0 + 0.5) as u32;
        if sa > 0 {
            let isa = 255 - sa;
            for v in row.iter_mut() {
                *v = (sa + d255(*v as u32 * isa)).min(255) as u8;
            }
        }

        // ---- sweep light: a tilted band, brightest in the middle
        if let Some(sw) = sweep.filter(|w| w.alpha > 0.004) {
            let yb = ((fy + 0.5 - sh.y) / s + 100.0) * sn;
            // the band covers x where 0 < u < 130, u = (x - sweep) * cos + yb: only that stretch of the row is touched
            let (u_lo, u_hi) = ((0.0 - yb) / cs, (sw.width - yb) / cs);
            let half = sw.width * 0.5;
            let to_i = |v: f32| (((v + sw.x) * s + sh.x - 0.5).floor() as i32 - xa).clamp(0, n as i32) as usize;
            let (i_lo, i_hi) = (to_i(u_lo) , (to_i(u_hi) + 1).min(n));
            for i in i_lo..i_hi {
                let xl = ((xa + i as i32) as f32 + 0.5 - sh.x) / s - sw.x;
                let u = xl * cs + yb;
                if u <= 0.0 || u >= sw.width {
                    continue;
                }
                let tri = 1.0 - (u / half - 1.0).abs();
                let sa = (sw.peak * tri * sw.alpha * 255.0 + 0.5) as u32;
                if sa == 0 {
                    continue;
                }
                let isa = 255 - sa;
                for (k, v) in row[i * 4..i * 4 + 4].iter_mut().enumerate() {
                    let src = if k == 3 { sa } else { d255(sw.color[k] as u32 * sa) };
                    *v = (src + d255(*v as u32 * isa)).min(255) as u8;
                }
            }
        }

        // ---- onto the frame: plain copy inside, smoothed edge
        let hw = half_at(fy).min(half_at(fy + 1.0)) - 1.5;
        let (sl, sr) = if hw > 0.0 { (((cx - hw).ceil() as i32).clamp(xa, xb), ((cx + hw).floor() as i32).clamp(xa, xb)) } else { (xb, xb) };
        let base = ((y - ya) * fw) as usize * 4;
        if sr > sl {
            let (o0, o1) = (((sl - xa) * 4) as usize, ((sr - xa) * 4) as usize);
            let d0 = base + sl as usize * 4;
            for (d, p) in dst[d0..d0 + (o1 - o0)].chunks_exact_mut(4).zip(row[o0..o1].chunks_exact(4)) {
                d[0] = p[2];
                d[1] = p[1];
                d[2] = p[0];
                d[3] = p[3];
            }
        }
        let mut edge = |x: i32| {
            let (px, py) = (x as f32 + 0.5, fy + 0.5);
            let qx = (px - cx).abs() - hx;
            let qy = (py - cy).abs() - hy;
            let sdf = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - sdf).clamp(0.0, 1.0);
            if cov <= 0.0 {
                return;
            }
            let cv = (cov * 256.0) as u32;
            let icv = 256 - cv;
            let o = ((x - xa) * 4) as usize;
            let d = base + x as usize * 4;
            let src = [row[o + 2], row[o + 1], row[o], row[o + 3]];
            for k in 0..4 {
                dst[d + k] = ((src[k] as u32 * cv + dst[d + k] as u32 * icv) >> 8).min(255) as u8;
            }
        };
        for x in xa..sl {
            edge(x);
        }
        for x in sr.max(sl)..xb {
            edge(x);
        }
    }
}

/// The soft shadow under the island: always the same (blur about 10 px, 9 px down, 42 %), whatever the size.
/// Drawn at a lower resolution, blurred, then enlarged by hand. The part under the body is skipped (the body replaces it).
pub fn shadow(out: &mut Pixmap, sh: Shape, s: f32) {
    shadow_with(out, sh, s, (0.0, 9.0 * s), 0.42);
}

/// As [`shadow`], thrown by `off` pixels and as dark as `opacity`.
pub fn shadow_with(out: &mut Pixmap, sh: Shape, s: f32, off: (f32, f32), opacity: f32) {
    let q = (2.0 * s).round().max(2.0);
    let (fw, fh) = (out.width() as usize, out.height() as usize);
    let (sw, shh) = (((fw as f32) / q).ceil() as usize + 2, ((fh as f32) / q).ceil() as usize + 2);
    let mut sp = match Pixmap::new(sw as u32, shh as u32) {
        Some(p) => p,
        None => return,
    };
    let r = sh.radius();
    let (dx, dy) = off;
    if let Some(p) = rrect((sh.x + dx) / q, (sh.y + dy) / q, sh.w / q, sh.h / q, r / q) {
        fill(&mut sp, &p, [0, 0, 0, 255], None);
    }
    let rb = 5usize;
    blur_alpha(&mut sp, rb);
    let a: Vec<f32> = sp.data().chunks_exact(4).map(|p| p[3] as f32 * opacity).collect();
    let cols: Vec<(usize, f32)> = (0..fw)
        .map(|x| {
            let sx = ((x as f32 + 0.5) / q - 0.5).clamp(0.0, (sw - 1) as f32 - 0.001);
            (sx as usize, sx.fract())
        })
        .collect();
    let (x0, x1) = ((sh.x + r).max(0.0) as usize, (sh.x + sh.w - r).max(0.0) as usize);
    // the shadow reaches only so far: the rest of the (possibly much bigger) frame is not touched
    let reach = 3.0 * rb as f32 * q + dy.abs() + dx.abs() + 2.0 * q + 4.0;
    let (ya, yb) = (((sh.y - reach).floor().max(0.0)) as usize, (((sh.y + sh.h + reach).ceil()).max(0.0) as usize).min(fh));
    let (xa, xb) = (((sh.x - reach).floor().max(0.0)) as usize, (((sh.x + sh.w + reach).ceil()).max(0.0) as usize).min(fw));
    let data = out.data_mut();
    let mut rowbuf = vec![0f32; sw];
    for y in ya..yb {
        let sy = ((y as f32 + 0.5) / q - 0.5).clamp(0.0, (shh - 1) as f32 - 0.001);
        let (r0, fy) = (sy as usize, sy.fract());
        let skip = (y as f32) >= sh.y + r && (y as f32) < sh.y + sh.h - r;
        // the two rows of the small picture blended once, then one step sideways per pixel
        let (ra, rb2) = (&a[r0 * sw..(r0 + 1) * sw], &a[(r0 + 1) * sw..(r0 + 2) * sw]);
        let (j0, j1) = (cols[xa].0, (cols[xb - 1].0 + 2).min(sw));
        for j in j0..j1 {
            rowbuf[j] = ra[j] * (1.0 - fy) + rb2[j] * fy;
        }
        let orow = &mut data[(y * fw) * 4..(y * fw + fw) * 4];
        for x in xa..xb {
            if skip && x >= x0 && x < x1 {
                continue;
            }
            let (c0, fx) = cols[x];
            let v = rowbuf[c0] * (1.0 - fx) + rowbuf[c0 + 1] * fx;
            if v >= 0.5 {
                orow[x * 4 + 3] = v as u8;
            }
        }
    }
}

const RIM_STOPS: [(f32, f32); 5] = [(0.0, 184.0 / 255.0), (0.28, 52.0 / 255.0), (0.55, 14.0 / 255.0), (0.82, 44.0 / 255.0), (1.0, 120.0 / 255.0)];
const GLOW_STOPS: [(f32, f32); 3] = [(0.0, 46.0 / 255.0), (0.45, 8.0 / 255.0), (1.0, 24.0 / 255.0)];

/// The rim: a thin bright line around the island (1.1 px) with a soft inner glow. Both gradients run from `(0,0)` to `(1,1)` of
/// the island's own box; `dir` turns them so that the bright end faces the pointer (default `(-0.7071, -0.7071)`).
pub fn rim(out: &mut Pixmap, sh: Shape, dir: (f32, f32), s: f32, glow: bool) {
    let (mut lx, mut ly) = dir;
    let mut nn = (lx * lx + ly * ly).sqrt();
    if nn < 1e-6 {
        lx = -0.7071;
        ly = -0.7071;
        nn = 1.0;
    }
    let kk = 0.7071 / nn;
    let p0 = Point::from_xy(0.5 + lx * kk, 0.5 + ly * kk);
    let p1 = Point::from_xy(0.5 - lx * kk, 0.5 - ly * kk);
    let tr = Transform::from_row(sh.w, 0.0, 0.0, sh.h, sh.x, sh.y);
    let grad = |stops: &[(f32, f32)], k: f32| -> Option<Shader<'static>> {
        let st: Vec<GradientStop> = stops.iter().map(|&(o, a)| GradientStop::new(o, Color::from_rgba(1.0, 1.0, 1.0, (a * k).clamp(0.0, 1.0)).unwrap_or(Color::WHITE))).collect();
        LinearGradient::new(p0, p1, st, SpreadMode::Pad, tr)
    };
    let r = sh.radius();
    // the inner glow (a blurred 3 px border): a few bands of different width that add up to a soft falloff
    let bands: &[(f32, f32)] = if glow { &[(3.0, 0.06), (2.5, 0.11), (2.0, 0.18), (1.5, 0.25)] } else { &[] };
    for &(inset, k) in bands {
        let g = inset * s;
        if sh.w - 2.0 * g < 2.0 || sh.h - 2.0 * g < 2.0 {
            continue;
        }
        if let (Some(path), Some(shader)) = (rrect(sh.x + g, sh.y + g, sh.w - 2.0 * g, sh.h - 2.0 * g, (r - g).max(1.0)), grad(&GLOW_STOPS, k)) {
            stroke_shader(out, &path, shader, 2.0 * g, None);
        }
    }
    let g = 0.55 * s;
    if let (Some(path), Some(shader)) = (rrect(sh.x + g, sh.y + g, sh.w - 2.0 * g, sh.h - 2.0 * g, (r - g).max(1.0)), grad(&RIM_STOPS, 1.0)) {
        stroke_shader(out, &path, shader, 1.1 * s, None);
    }
}

/// The rim of a shape that stays, drawn once: its pixels are laid over each new frame. Drawing the gradient strokes anew
/// costs a few milliseconds, laying over what they left costs next to nothing.
#[derive(Default)]
pub struct RimCache {
    key: Option<[u32; 11]>,
    /// the pixels the rim touches: where (in pixels from the start of the picture) and what (premultiplied)
    pixels: Option<Vec<(u32, [u8; 4])>>,
}

impl RimCache {
    /// The same as `rim`, but cheap from the third frame of an unchanged shape on.
    pub fn draw(&mut self, out: &mut Pixmap, sh: Shape, dir: (f32, f32), s: f32, glow: bool) {
        let key = [out.width(), out.height(), sh.x.to_bits(), sh.y.to_bits(), sh.w.to_bits(), sh.h.to_bits(), sh.r.to_bits(), dir.0.to_bits(), dir.1.to_bits(), s.to_bits(), glow as u32];
        if self.key != Some(key) {
            // seen for the first time (the island may be moving): drawn straight into the picture
            self.key = Some(key);
            self.pixels = None;
            rim(out, sh, dir, s, glow);
            return;
        }
        if self.pixels.is_none() {
            let Some(mut layer) = Pixmap::new(out.width(), out.height()) else {
                rim(out, sh, dir, s, glow);
                return;
            };
            rim(&mut layer, sh, dir, s, glow);
            self.pixels = Some(layer.data().chunks_exact(4).enumerate().filter(|(_, p)| p[3] != 0).map(|(i, p)| (i as u32, [p[0], p[1], p[2], p[3]])).collect());
        }
        let data = out.data_mut();
        for &(i, src) in self.pixels.iter().flatten() {
            let i = i as usize * 4;
            let inv = 255 - src[3] as u32;
            for (d, s) in data[i..i + 4].iter_mut().zip(src) {
                let t = *d as u32 * inv + 128;
                *d = (s as u32 + ((t + (t >> 8)) >> 8)).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cached_rim_looks_like_the_drawn_one() {
        let sh = Shape { x: 12.0, y: 9.0, w: 150.0, h: 70.0, r: 22.0 };
        let mut back = Pixmap::new(180, 100).unwrap();
        for p in back.data_mut().chunks_exact_mut(4) {
            p.copy_from_slice(&[40, 60, 90, 200]);
        }
        let mut straight = back.clone();
        rim(&mut straight, sh, (-0.7071, -0.7071), 1.0, true);
        assert!(straight.data() != back.data());
        let mut cache = RimCache::default();
        for frame in 0..4 {
            let mut out = back.clone();
            cache.draw(&mut out, sh, (-0.7071, -0.7071), 1.0, true);
            let far = out.data().iter().zip(straight.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(far <= 3, "frame {frame}: {far}");
            assert_eq!(cache.pixels.is_some(), frame > 0);
        }
        // another light, another shape: drawn anew
        let mut out = back.clone();
        cache.draw(&mut out, sh, (0.7071, -0.7071), 1.0, true);
        assert!(cache.pixels.is_none() && out.data() != straight.data());
    }

    #[test]
    fn opaque_tint_makes_an_opaque_body() {
        let mut out = Pixmap::new(200, 100).unwrap();
        let sh = Shape { x: 20.0, y: 10.0, w: 160.0, h: 60.0, r: 30.0 };
        let mat = Material { glass: None, tint: [20.0, 40.0, 60.0, 255.0], wash: None, shine: 1.0 };
        compose(&mut out, sh, &mat, &[], None, 1.0);
        let p = &out.data()[((40 * 200 + 100) * 4) as usize..][..4];
        // BGRA, a little lighter because of the shine
        assert!(p[0] >= 60 && p[0] < 72 && p[1] >= 40 && p[1] < 52 && p[2] >= 20 && p[2] < 32, "{:?}", p);
        assert_eq!(p[3], 255);
        // outside the shape nothing was drawn
        assert_eq!(out.data()[3], 0);
    }

    #[test]
    fn translucent_tint_stays_translucent() {
        let mut out = Pixmap::new(200, 100).unwrap();
        let sh = Shape { x: 20.0, y: 10.0, w: 160.0, h: 60.0, r: 30.0 };
        let mat = Material { glass: None, tint: [18.0, 18.0, 22.0, 234.0], wash: None, shine: 1.0 };
        compose(&mut out, sh, &mat, &[], None, 1.0);
        let p = &out.data()[((40 * 200 + 100) * 4) as usize..][..4];
        // the shine makes it a little denser
        assert!(p[3] >= 234 && p[3] < 245, "{:?}", p);
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    use std::time::Instant;

    /// `cargo test --release --lib bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn compose_cost() {
        let (fw, fh) = (793u32, 655u32);
        let mut out = Pixmap::new(fw, fh).unwrap();
        let mut glass = Pixmap::new(660, 520).unwrap();
        for p in glass.data_mut().chunks_exact_mut(4) {
            p.copy_from_slice(&[120, 130, 150, 255]);
        }
        let mut panel = Pixmap::new(660, 520).unwrap();
        for (i, p) in panel.data_mut().chunks_exact_mut(4).enumerate() {
            if i % 7 == 0 {
                p.copy_from_slice(&[200, 200, 200, 200]);
            }
        }
        let compact = Pixmap::new(300, 44).unwrap();
        let sh = Shape { x: 66.0, y: 40.0, w: 660.0, h: 520.0, r: 36.0 };
        let run = |name: &str, mat: &Material, layers: &[LayerRef], sweep: Option<Sweep>, out: &mut Pixmap| {
            let t = Instant::now();
            for _ in 0..20 {
                compose(out, sh, mat, layers, sweep, 1.0);
            }
            eprintln!("{:<28} {:.2} ms", name, t.elapsed().as_secs_f32() * 1000.0 / 20.0);
        };
        let g = || Some(GlassRef { pix: &glass, left: 66, top: 40, opacity: 0.8 });
        let lay = [LayerRef { pix: &compact, left: 300, top: 40.0, alpha: 0.5 }, LayerRef { pix: &panel, left: 66, top: 44.5, alpha: 0.7 }];
        run("tint only", &Material { glass: None, tint: [20.0, 20.0, 24.0, 234.0], wash: None, shine: 1.0 }, &[], None, &mut out);
        run("+glass", &Material { glass: g(), tint: [20.0, 20.0, 24.0, 234.0], wash: None, shine: 1.0 }, &[], None, &mut out);
        run("+wash", &Material { glass: g(), tint: [20.0, 20.0, 24.0, 234.0], wash: Some(([200.0, 90.0, 120.0], 0.7)), shine: 1.0 }, &[], None, &mut out);
        run("+layers", &Material { glass: g(), tint: [20.0, 20.0, 24.0, 234.0], wash: Some(([200.0, 90.0, 120.0], 0.7)), shine: 1.0 }, &lay, None, &mut out);
        run("+sweep", &Material { glass: g(), tint: [20.0, 20.0, 24.0, 234.0], wash: Some(([200.0, 90.0, 120.0], 0.7)), shine: 1.0 }, &lay, Some(Sweep::white(300.0, 0.4)), &mut out);
        let t = Instant::now();
        for _ in 0..20 {
            shadow(&mut out, sh, 1.0);
        }
        eprintln!("{:<28} {:.2} ms", "shadow", t.elapsed().as_secs_f32() * 1000.0 / 20.0);
        let t = Instant::now();
        for _ in 0..20 {
            rim(&mut out, sh, (-0.7, -0.7), 1.0, true);
        }
        eprintln!("{:<28} {:.2} ms", "rim", t.elapsed().as_secs_f32() * 1000.0 / 20.0);
    }
}
