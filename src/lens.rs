//! "Liquid glass": the snapshot of the screen behind the island is looked at through a curved, bevelled edge.
//!
//!  * near the edge the picture is bent (refraction): straight lines bend, the surroundings are pulled into the rim;
//!  * the three colour channels are bent a little differently (dispersion): a fine colour fringe on the rim;
//!  * the flat middle is magnified a little (the glass is thick);
//!  * the thick edge is clear and the middle is frosted: with a second, softer snapshot the picture goes soft inwards;
//!  * a light from the top left puts a glint on the rim facing it, a weaker one on the opposite side, the rim glows.
//!
//! The glass is computed ONCE for the shape of the open panel (the spring only uncovers the finished picture), so nothing
//! is calculated per frame. The maths of the bend comes from the C# lens of the PowerShell version.

/// A snapshot of the screen behind the glass: straight-alpha RGBA, alpha is always 255.
pub struct Snapshot {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    /// mean brightness 0..1 (the tint adapts to it)
    pub luma: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct LensParams {
    /// 0 .. 1.2: how strongly the edge bends the picture
    pub strength: f32,
    /// width of the curved edge in snapshot pixels
    pub bevel_px: f32,
    /// colour dispersion on the rim
    pub chroma: f32,
    /// magnification of the middle
    pub mag: f32,
    /// strength of the glints
    pub gloss: f32,
    /// direction to the light (unit vector), from the top left by default
    pub light: (f32, f32),
}

impl Default for LensParams {
    fn default() -> Self {
        let (lx, ly) = (-0.55f32, -0.83f32);
        let n = (lx * lx + ly * ly).sqrt();
        LensParams { strength: 0.85, bevel_px: 15.0, chroma: 0.18, mag: 0.05, gloss: 0.9, light: (lx / n, ly / n) }
    }
}

struct Job {
    cx: f32,
    cy: f32,
    ix: f32,
    iy: f32,
    r: f32,
    bevel: f32,
    inv_b: f32,
    amp: f32,
    mg: f32,
    edge_k: f32,
    glow_k: f32,
    fr: f32,
    fb: f32,
    gloss: f32,
    light: (f32, f32),
    w_max: f32,
    h_max: f32,
}

/// Draws the glass of the given shape (snapshot pixels) and returns it as premultiplied RGBA, `snap.w * snap.h * 4` bytes.
/// `soft` (same size as `snap`) is what the flat middle shows.
#[allow(clippy::too_many_arguments)]
pub fn render_lens(snap: &Snapshot, soft: Option<&Snapshot>, p: &LensParams, left: f32, top: f32, width: f32, height: f32, radius: f32) -> Vec<u8> {
    let (bw, bh) = (snap.w, snap.h);
    let soft = soft.filter(|s| s.w == bw && s.h == bh);
    let mut out = vec![0u8; bw * bh * 4];
    if bw < 8 || bh < 8 || width < 4.0 || height < 4.0 {
        return out;
    }
    let hx = width * 0.5;
    let hy = height * 0.5;
    let r = radius.min(hx).min(hy);
    let min_half = hx.min(hy);
    let bevel = p.bevel_px.min(min_half * 0.9).max(2.0);
    let job = Job {
        cx: left + hx,
        cy: top + hy,
        ix: hx - r,
        iy: hy - r,
        r,
        bevel,
        inv_b: 1.0 / bevel,
        amp: p.strength * bevel * 0.95,
        mg: 1.0 - p.mag * p.strength,
        edge_k: 1.0 / (bevel * 0.38),
        glow_k: 1.0 / (bevel * 0.22),
        fr: 1.0 + p.chroma,
        fb: 1.0 - p.chroma,
        gloss: p.gloss,
        light: p.light,
        w_max: bw as f32 - 1.001,
        h_max: bh as f32 - 1.001,
    };
    let mut prof = [0f32; 257];
    for (i, v) in prof.iter_mut().enumerate() {
        *v = (i as f32 / 256.0).powf(1.7);
    }

    let y0 = (top.floor() as i64 - 2).clamp(0, bh as i64) as usize;
    let y1 = ((top + height).ceil() as i64 + 2).clamp(0, bh as i64) as usize;
    let x0 = (left.floor() as i64 - 2).clamp(0, bw as i64) as usize;
    let x1 = ((left + width).ceil() as i64 + 2).clamp(0, bw as i64) as usize;
    if y1 <= y0 || x1 <= x0 {
        return out;
    }

    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 4);
    let rows = y1 - y0;
    let band = rows.div_ceil(threads).max(16);
    let region = &mut out[y0 * bw * 4..y1 * bw * 4];
    if threads == 1 || rows < 32 {
        for (i, row) in region.chunks_mut(bw * 4).enumerate() {
            shade_row(snap, soft, &job, &prof, y0 + i, x0, x1, row);
        }
    } else {
        std::thread::scope(|sc| {
            for (bi, chunk) in region.chunks_mut(band * bw * 4).enumerate() {
                let job = &job;
                let prof = &prof;
                sc.spawn(move || {
                    for (i, row) in chunk.chunks_mut(bw * 4).enumerate() {
                        shade_row(snap, soft, job, prof, y0 + bi * band + i, x0, x1, row);
                    }
                });
            }
        });
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn shade_row(snap: &Snapshot, soft: Option<&Snapshot>, j: &Job, prof: &[f32; 257], y: usize, x0: usize, x1: usize, row: &mut [u8]) {
    let py = y as f32 + 0.5 - j.cy;
    let qy = py.abs() - j.iy;
    let oy = qy.max(0.0);
    for x in x0..x1 {
        let pxv = x as f32 + 0.5 - j.cx;
        let qx = pxv.abs() - j.ix;
        let ox = qx.max(0.0);
        // the distance to the corner is needed only in the corners; along the straight edges it is one of the two
        let ln = if ox > 0.0 && oy > 0.0 { (ox * ox + oy * oy).sqrt() } else { ox + oy };
        let mq = qx.max(qy).min(0.0);
        let d = j.r - (ln + mq); // depth inside the shape (negative outside)
        if d <= -0.5 {
            continue;
        }
        let cover = (d + 0.5).min(1.0);

        // outward normal of the shape
        let (nx, ny) = if ln < 1e-6 {
            if qx > qy {
                (if pxv >= 0.0 { 1.0 } else { -1.0 }, 0.0)
            } else {
                (0.0, if py >= 0.0 { 1.0 } else { -1.0 })
            }
        } else {
            ((if pxv >= 0.0 { ox } else { -ox }) / ln, (if py >= 0.0 { oy } else { -oy }) / ln)
        };

        let t = 1.0 - d * j.inv_b; // 1 on the very edge, 0 where the flat middle begins
        // frosted inwards, clear at the thick edge: how much of the soft picture is seen here
        let frost = if soft.is_some() { crate::spring::smoothstep((d - j.bevel * 0.35) / (j.bevel * 1.2)) } else { 0.0 };
        let (mut r, mut g, mut b);
        // where the green (middle) colour is looked up
        let (gx, gy);
        if t <= 0.0 {
            let sx = j.cx + (x as f32 + 0.5 - j.cx) * j.mg;
            let sy = j.cy + (y as f32 + 0.5 - j.cy) * j.mg;
            // deep inside only the soft picture is seen (most pixels of a big shape)
            let c = if frost >= 1.0 { (0.0, 0.0, 0.0) } else { sample3(snap, sx, sy, j) };
            r = c.0;
            g = c.1;
            b = c.2;
            (gx, gy) = (sx, sy);
        } else {
            let t = t.min(1.0);
            let m = j.amp * prof[(t * 256.0) as usize];
            let (dx, dy) = (nx * m, ny * m);
            let (bx, by) = (x as f32 + 0.5, y as f32 + 0.5);
            let sxr = j.cx + (bx + dx * j.fr - j.cx) * j.mg;
            let syr = j.cy + (by + dy * j.fr - j.cy) * j.mg;
            let sxg = j.cx + (bx + dx - j.cx) * j.mg;
            let syg = j.cy + (by + dy - j.cy) * j.mg;
            let sxb = j.cx + (bx + dx * j.fb - j.cx) * j.mg;
            let syb = j.cy + (by + dy * j.fb - j.cy) * j.mg;
            r = sample_ch(snap, sxr, syr, j, 0);
            g = sample_ch(snap, sxg, syg, j, 1);
            b = sample_ch(snap, sxb, syb, j, 2);
            (gx, gy) = (sxg, syg);
        }

        if let Some(soft) = soft.filter(|_| frost > 0.0) {
            let c = sample3(soft, gx, gy, j);
            r += (c.0 - r) * frost;
            g += (c.1 - g) * frost;
            b += (c.2 - b) * frost;
        }

        // glints and the glow of the rim
        if d < j.bevel * 2.4 {
            let edge = (-d * j.edge_k).exp();
            let ndl = nx * j.light.0 + ny * j.light.1;
            let mut spec = if ndl > 0.0 { ndl * ndl.sqrt() * edge * 0.95 } else { ndl * ndl * edge * 0.55 };
            spec = (spec * j.gloss).min(1.0);
            let glow = (-d * j.glow_k).exp() * 0.16;
            r += (255.0 - r) * glow;
            g += (255.0 - g) * glow;
            b += (255.0 - b) * glow;
            r += (255.0 - r) * spec;
            g += (255.0 - g) * spec;
            b += (255.0 - b) * spec;
        }

        let o = x * 4;
        row[o] = (r * cover + 0.5).min(255.0) as u8;
        row[o + 1] = (g * cover + 0.5).min(255.0) as u8;
        row[o + 2] = (b * cover + 0.5).min(255.0) as u8;
        row[o + 3] = (cover * 255.0 + 0.5) as u8;
    }
}

#[inline]
fn sample3(s: &Snapshot, sx: f32, sy: f32, j: &Job) -> (f32, f32, f32) {
    let sx = sx.clamp(0.0, j.w_max);
    let sy = sy.clamp(0.0, j.h_max);
    let (xi, yi) = (sx as usize, sy as usize);
    let (fx, fy) = (sx - xi as f32, sy - yi as f32);
    let i00 = (yi * s.w + xi) * 4;
    let i10 = i00 + 4;
    let i01 = i00 + s.w * 4;
    let i11 = i01 + 4;
    let (w00, w10, w01, w11) = ((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy);
    let d = &s.rgba;
    let c = |o: usize| d[i00 + o] as f32 * w00 + d[i10 + o] as f32 * w10 + d[i01 + o] as f32 * w01 + d[i11 + o] as f32 * w11;
    (c(0), c(1), c(2))
}

#[inline]
fn sample_ch(s: &Snapshot, sx: f32, sy: f32, j: &Job, ch: usize) -> f32 {
    let sx = sx.clamp(0.0, j.w_max);
    let sy = sy.clamp(0.0, j.h_max);
    let (xi, yi) = (sx as usize, sy as usize);
    let (fx, fy) = (sx - xi as f32, sy - yi as f32);
    let i00 = (yi * s.w + xi) * 4 + ch;
    let i10 = i00 + 4;
    let i01 = i00 + s.w * 4;
    let i11 = i01 + 4;
    let d = &s.rgba;
    (d[i00] as f32 * (1.0 - fx) + d[i10] as f32 * fx) * (1.0 - fy) + (d[i01] as f32 * (1.0 - fx) + d[i11] as f32 * fx) * fy
}
