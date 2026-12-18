//! Small drawing helpers on top of tiny-skia: rounded rectangles, icons, blurred shadow.

use tiny_skia::*;

const K: f32 = 0.552_284_75;

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = r * (1.0 - K);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - k, y, x + w, y + k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + k, y + h, x, y + h - k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + k, x + k, y, x + r, y);
    p.close();
    p.finish()
}

fn paint(c: [u8; 4]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = true;
    p
}

pub fn fill(pm: &mut Pixmap, path: &Path, c: [u8; 4], mask: Option<&Mask>) {
    pm.fill_path(path, &paint(c), FillRule::Winding, Transform::identity(), mask);
}

pub fn stroke(pm: &mut Pixmap, path: &Path, c: [u8; 4], width: f32, round: bool, mask: Option<&Mask>) {
    let mut st = Stroke::default();
    st.width = width;
    if round {
        st.line_cap = LineCap::Round;
        st.line_join = LineJoin::Round;
    }
    pm.stroke_path(path, &paint(c), &st, Transform::identity(), mask);
}

pub fn fill_shader(pm: &mut Pixmap, path: &Path, shader: Shader, mask: Option<&Mask>) {
    let mut p = Paint::default();
    p.shader = shader;
    p.anti_alias = true;
    pm.fill_path(path, &p, FillRule::Winding, Transform::identity(), mask);
}

pub fn stroke_shader(pm: &mut Pixmap, path: &Path, shader: Shader, width: f32, mask: Option<&Mask>) {
    let mut p = Paint::default();
    p.shader = shader;
    p.anti_alias = true;
    let mut st = Stroke::default();
    st.width = width;
    pm.stroke_path(path, &p, &st, Transform::identity(), mask);
}

pub fn circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
        fill(pm, &p, c, None);
    }
}

fn poly(pts: &[(f32, f32)]) -> Option<Path> {
    let mut p = PathBuilder::new();
    p.move_to(pts[0].0, pts[0].1);
    for q in &pts[1..] {
        p.line_to(q.0, q.1);
    }
    p.close();
    p.finish()
}

/// A triangle with softly rounded corners (fill + a round stroke).
fn soft_poly(pm: &mut Pixmap, pts: &[(f32, f32)], round: f32, c: [u8; 4]) {
    if let Some(p) = poly(pts) {
        fill(pm, &p, c, None);
        stroke(pm, &p, c, round, true, None);
    }
}

/// size = height of the glyph in pixels
pub fn icon_play(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, c: [u8; 4]) {
    let (w, h) = (s * 0.80, s * 0.92);
    let x0 = cx - w * 0.42;
    soft_poly(pm, &[(x0, cy - h / 2.0), (x0, cy + h / 2.0), (x0 + w, cy)], s * 0.10, c);
}

pub fn icon_pause(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, c: [u8; 4]) {
    let (bw, bh, gap) = (s * 0.27, s * 0.92, s * 0.20);
    for dx in [-(gap / 2.0 + bw), gap / 2.0] {
        if let Some(p) = rrect(cx + dx, cy - bh / 2.0, bw, bh, bw * 0.3) {
            fill(pm, &p, c, None);
        }
    }
}

/// dir = +1 next, -1 previous: two triangles side by side
pub fn icon_skip(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, dir: f32, c: [u8; 4]) {
    let h = s * 0.84;
    let tw = s * 0.50;
    let t0 = cx - dir * tw * 0.95; // base of the first triangle
    for i in 0..2 {
        let x = t0 + dir * (i as f32) * tw * 0.98;
        soft_poly(pm, &[(x, cy - h / 2.0), (x, cy + h / 2.0), (x + dir * tw, cy)], s * 0.08, c);
    }
}

pub fn icon_close(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, c: [u8; 4]) {
    let d = s * 0.5;
    let mut p = PathBuilder::new();
    p.move_to(cx - d, cy - d);
    p.line_to(cx + d, cy + d);
    p.move_to(cx + d, cy - d);
    p.line_to(cx - d, cy + d);
    if let Some(p) = p.finish() {
        stroke(pm, &p, c, s * 0.2, true, None);
    }
}

/// speaker with waves; `level` 0..1 decides how many waves are shown
pub fn icon_speaker(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, level: f32, c: [u8; 4]) {
    let x0 = cx - s * 0.55;
    let body = [
        (x0, cy - s * 0.17),
        (x0 + s * 0.26, cy - s * 0.17),
        (x0 + s * 0.62, cy - s * 0.46),
        (x0 + s * 0.62, cy + s * 0.46),
        (x0 + s * 0.26, cy + s * 0.17),
        (x0, cy + s * 0.17),
    ];
    soft_poly(pm, &body, s * 0.06, c);
    let waves = if level <= 0.001 { 0 } else if level < 0.4 { 1 } else { 2 };
    for i in 0..waves {
        let a = s * (0.26 + 0.2 * i as f32);
        let x = x0 + s * 0.78 + s * 0.12 * i as f32;
        let mut p = PathBuilder::new();
        p.move_to(x, cy - a);
        p.quad_to(x + a * 1.1, cy, x, cy + a);
        if let Some(p) = p.finish() {
            stroke(pm, &p, c, s * 0.11, true, None);
        }
    }
    if waves == 0 {
        let mut p = PathBuilder::new();
        p.move_to(x0 + s * 0.80, cy - s * 0.2);
        p.line_to(x0 + s * 1.12, cy + s * 0.2);
        p.move_to(x0 + s * 1.12, cy - s * 0.2);
        p.line_to(x0 + s * 0.80, cy + s * 0.2);
        if let Some(p) = p.finish() {
            stroke(pm, &p, c, s * 0.11, true, None);
        }
    }
}

/// a music note: placeholder of a missing cover
pub fn icon_note(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, c: [u8; 4]) {
    let hr = s * 0.17;
    let (x1, y1) = (cx - s * 0.12, cy + s * 0.28);
    if let Some(p) = PathBuilder::from_oval(Rect::from_xywh(x1 - hr * 1.15, y1 - hr * 0.85, hr * 2.3, hr * 1.7).unwrap_or(Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap())) {
        fill(pm, &p, c, None);
    }
    let sx = x1 + hr * 0.95;
    let mut p = PathBuilder::new();
    p.move_to(sx, y1);
    p.line_to(sx, cy - s * 0.38);
    p.cubic_to(sx + s * 0.05, cy - s * 0.30, sx + s * 0.32, cy - s * 0.30, sx + s * 0.30, cy - s * 0.04);
    if let Some(p) = p.finish() {
        stroke(pm, &p, c, s * 0.095, true, None);
    }
}

/// Soft shadow: the (low resolution) alpha plane is blurred with three box passes.
pub fn blur_alpha(pm: &mut Pixmap, radius: usize) {
    if radius == 0 {
        return;
    }
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut a: Vec<u8> = pm.data().chunks_exact(4).map(|p| p[3]).collect();
    let mut tmp = vec![0u8; a.len()];
    for _ in 0..3 {
        box_h(&a, &mut tmp, w, h, radius);
        box_v(&tmp, &mut a, w, h, radius);
    }
    for (d, v) in pm.data_mut().chunks_exact_mut(4).zip(a.iter()) {
        d[0] = 0;
        d[1] = 0;
        d[2] = 0;
        d[3] = *v;
    }
}

/// 1 / (2r + 1) as a 16 bit fraction
fn recip(r: usize) -> u32 {
    let div = (2 * r + 1) as u32;
    (65536 + div / 2) / div
}

/// Box blur along the rows; outside of the picture counts as transparent.
fn box_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let k = recip(r);
    let mut pad = vec![0u8; w + 2 * r + 1];
    for y in 0..h {
        pad[r..r + w].copy_from_slice(&src[y * w..(y + 1) * w]);
        let mut sum: u32 = pad[..2 * r + 1].iter().map(|v| *v as u32).sum();
        let out = &mut dst[y * w..(y + 1) * w];
        for (x, o) in out.iter_mut().enumerate() {
            *o = ((sum * k + 32768) >> 16).min(255) as u8;
            sum = sum + pad[x + 2 * r + 1] as u32 - pad[x] as u32;
        }
    }
}

/// Box blur along the columns, a whole row at a time.
fn box_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let k = recip(r);
    let mut sums = vec![0u32; w];
    for y in 0..=r.min(h - 1) {
        for (s, v) in sums.iter_mut().zip(&src[y * w..(y + 1) * w]) {
            *s += *v as u32;
        }
    }
    for y in 0..h {
        for (o, s) in dst[y * w..(y + 1) * w].iter_mut().zip(sums.iter()) {
            *o = ((*s * k + 32768) >> 16).min(255) as u8;
        }
        if y + r + 1 < h {
            for (s, v) in sums.iter_mut().zip(&src[(y + r + 1) * w..(y + r + 2) * w]) {
                *s += *v as u32;
            }
        }
        if y >= r {
            for (s, v) in sums.iter_mut().zip(&src[(y - r) * w..(y - r + 1) * w]) {
                *s -= *v as u32;
            }
        }
    }
}

// ---- the glass material, drawn by hand: gradients over the whole panel are slow in the generic pipeline ----

/// Base colour, the glass picture over it (if any) and the tint over both, in one pass. Everything ends up opaque.
/// `glass` must have the same size as `out`; `ta` is the opacity of the tint, 0..=255.
pub fn compose_glass(out: &mut Pixmap, glass: Option<&Pixmap>, base: [u8; 3], tint: [u8; 3], ta: u32) {
    let ta = ta.min(255);
    let ita = 255 - ta;
    let t = [tint[0] as u32 * ta, tint[1] as u32 * ta, tint[2] as u32 * ta];
    match glass {
        Some(g) if g.width() == out.width() && g.height() == out.height() => {
            let b = [base[0] as u32, base[1] as u32, base[2] as u32];
            for (d, s) in out.data_mut().chunks_exact_mut(4).zip(g.data().chunks_exact(4)) {
                let inv = 255 - s[3] as u32;
                for c in 0..3 {
                    let v = s[c] as u32 + b[c] * inv / 255;
                    d[c] = ((v.min(255) * ita + t[c]) / 255) as u8;
                }
                d[3] = 255;
            }
        }
        _ => {
            let v = [
                ((base[0] as u32 * ita + t[0]) / 255) as u8,
                ((base[1] as u32 * ita + t[1]) / 255) as u8,
                ((base[2] as u32 * ita + t[2]) / 255) as u8,
            ];
            for d in out.data_mut().chunks_exact_mut(4) {
                d[0] = v[0];
                d[1] = v[1];
                d[2] = v[2];
                d[3] = 255;
            }
        }
    }
}

/// A soft elliptical glow: `col` fades from `peak` (0..1) in the centre `(cx, cy)` to nothing at the radii `(rx, ry)`.
/// The picture under it must be opaque.
pub fn glow(out: &mut Pixmap, col: [u8; 3], cx: f32, cy: f32, rx: f32, ry: f32, peak: f32) {
    let (w, h) = (out.width() as usize, out.height() as usize);
    let nx2: Vec<f32> = (0..w).map(|x| ((x as f32 + 0.5 - cx) / rx).powi(2)).collect();
    let c = [col[0] as u32, col[1] as u32, col[2] as u32];
    let data = out.data_mut();
    for y in 0..h {
        let ny2 = ((y as f32 + 0.5 - cy) / ry).powi(2);
        if ny2 >= 1.0 {
            continue;
        }
        let row = &mut data[y * w * 4..(y + 1) * w * 4];
        for (px, n) in row.chunks_exact_mut(4).zip(nx2.iter()) {
            let d2 = n + ny2;
            if d2 >= 1.0 {
                continue;
            }
            let ia = ((1.0 - d2.sqrt()) * peak * 256.0) as u32;
            let inv = 256 - ia;
            px[0] = ((px[0] as u32 * inv + c[0] * ia) >> 8) as u8;
            px[1] = ((px[1] as u32 * inv + c[1] * ia) >> 8) as u8;
            px[2] = ((px[2] as u32 * inv + c[2] * ia) >> 8) as u8;
        }
    }
}

/// White shine over the whole panel, a vertical gradient: `stops` are (position 0..1, opacity 0..1). Needs an opaque picture.
pub fn shine(out: &mut Pixmap, stops: &[(f32, f32)]) {
    let (w, h) = (out.width() as usize, out.height() as usize);
    let data = out.data_mut();
    for y in 0..h {
        let t = (y as f32 + 0.5) / h as f32;
        let mut a = stops.last().map(|s| s.1).unwrap_or(0.0);
        for k in 1..stops.len() {
            if t <= stops[k].0 {
                let (p0, a0) = stops[k - 1];
                let (p1, a1) = stops[k];
                a = a0 + (a1 - a0) * ((t - p0) / (p1 - p0).max(1e-6)).clamp(0.0, 1.0);
                break;
            }
        }
        let ia = (a * 256.0) as u32;
        if ia == 0 {
            continue;
        }
        for px in data[y * w * 4..(y + 1) * w * 4].chunks_exact_mut(4) {
            px[0] = (px[0] as u32 + (((255 - px[0] as u32) * ia) >> 8)) as u8;
            px[1] = (px[1] as u32 + (((255 - px[1] as u32) * ia) >> 8)) as u8;
            px[2] = (px[2] as u32 + (((255 - px[2] as u32) * ia) >> 8)) as u8;
        }
    }
}

/// A speaker on a 24 x 24 view box, drawn with its top left corner at (ux, uy) and scaled by `f` (pixels per view box unit).
/// `muted` replaces the sound waves by a cross in `cross` colour.
#[allow(clippy::too_many_arguments)]
pub fn icon_speaker24(pm: &mut Pixmap, ux: f32, uy: f32, f: f32, muted: bool, body: [u8; 4], waves: [u8; 4], cross: [u8; 4]) {
    let p = |vx: f32, vy: f32| (ux + vx * f, uy + vy * f);
    let mut pb = PathBuilder::new();
    for (i, (vx, vy)) in [(11.0, 5.0), (6.5, 9.0), (3.0, 9.0), (3.0, 15.0), (6.5, 15.0), (11.0, 19.0)].iter().enumerate() {
        let q = p(*vx, *vy);
        if i == 0 {
            pb.move_to(q.0, q.1);
        } else {
            pb.line_to(q.0, q.1);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        fill(pm, &path, body, None);
    }
    let mut pb = PathBuilder::new();
    if muted {
        let (a, b, c, d) = (p(15.0, 9.5), p(20.0, 14.5), p(20.0, 9.5), p(15.0, 14.5));
        pb.move_to(a.0, a.1);
        pb.line_to(b.0, b.1);
        pb.move_to(c.0, c.1);
        pb.line_to(d.0, d.1);
    } else {
        let (a, ca, b) = (p(15.5, 8.5), p(18.36, 12.0), p(15.5, 15.5));
        pb.move_to(a.0, a.1);
        pb.quad_to(ca.0, ca.1, b.0, b.1);
        let (a, ca, b) = (p(18.5, 5.5), p(24.05, 12.0), p(18.5, 18.5));
        pb.move_to(a.0, a.1);
        pb.quad_to(ca.0, ca.1, b.0, b.1);
    }
    if let Some(path) = pb.finish() {
        stroke(pm, &path, if muted { cross } else { waves }, 2.0 * f, true, None);
    }
}

/// Two triangles side by side, as in the old transport buttons (a 24 x 24 view box; `dir` -1 = previous, +1 = next).
/// `cx, cy` = the middle of the icon, `k` = pixels per view box unit (already includes the stretch of the old path).
pub fn icon_skip24(pm: &mut Pixmap, cx: f32, cy: f32, k: f32, dir: f32, stroke_w: f32, c: [u8; 4]) {
    // prev: x 2.8..20.4 (middle 11.6); next: x 3.6..21.2 (middle 12.4); y 5.8..18.2 (middle 12)
    let (mid, tris): (f32, [[(f32, f32); 3]; 2]) = if dir < 0.0 {
        (11.6, [[(20.4, 5.8), (11.6, 12.0), (20.4, 18.2)], [(11.6, 5.8), (2.8, 12.0), (11.6, 18.2)]])
    } else {
        (12.4, [[(3.6, 5.8), (12.4, 12.0), (3.6, 18.2)], [(12.4, 5.8), (21.2, 12.0), (12.4, 18.2)]])
    };
    for t in tris {
        let pts: Vec<(f32, f32)> = t.iter().map(|(x, y)| (cx + (x - mid) * k, cy + (y - 12.0) * k)).collect();
        if let Some(p) = poly(&pts) {
            fill(pm, &p, c, None);
            stroke(pm, &p, c, stroke_w, true, None);
        }
    }
}

/// A rounded triangle "play" on a 24 x 24 view box (`k` pixels per unit, `cx, cy` = the middle of the box).
pub fn icon_play24(pm: &mut Pixmap, cx: f32, cy: f32, k: f32, stroke_w: f32, c: [u8; 4]) {
    let pts: Vec<(f32, f32)> = [(6.6, 4.6), (19.6, 12.0), (6.6, 19.4)].iter().map(|(x, y)| (cx + (x - 12.0) * k, cy + (y - 12.0) * k)).collect();
    if let Some(p) = poly(&pts) {
        fill(pm, &p, c, None);
        stroke(pm, &p, c, stroke_w, true, None);
    }
}

/// Two bars "pause" on a 24 x 24 view box.
pub fn icon_pause24(pm: &mut Pixmap, cx: f32, cy: f32, k: f32, c: [u8; 4]) {
    for x in [4.4f32, 14.2] {
        if let Some(p) = rrect(cx + (x - 12.0) * k, cy + (3.4 - 12.0) * k, 5.4 * k, 17.2 * k, 2.0 * k) {
            fill(pm, &p, c, None);
        }
    }
}
