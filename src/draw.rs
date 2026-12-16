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
        box_pass(&a, &mut tmp, w, h, radius, true);
        box_pass(&tmp, &mut a, w, h, radius, false);
    }
    for (d, v) in pm.data_mut().chunks_exact_mut(4).zip(a.iter()) {
        d[0] = 0;
        d[1] = 0;
        d[2] = 0;
        d[3] = *v;
    }
}

fn box_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horiz: bool) {
    let (len, lines) = if horiz { (w, h) } else { (h, w) };
    let stride = if horiz { 1 } else { w };
    let line_step = if horiz { w } else { 1 };
    let div = (2 * r + 1) as u32;
    for l in 0..lines {
        let base = l * line_step;
        let at = |i: isize| -> u32 {
            let j = i.clamp(0, len as isize - 1) as usize;
            // outside the picture is transparent
            if i < 0 || i >= len as isize {
                0
            } else {
                src[base + j * stride] as u32
            }
        };
        let mut sum: u32 = 0;
        for i in -(r as isize)..=(r as isize) {
            sum += at(i);
        }
        for i in 0..len {
            dst[base + i * stride] = (sum / div) as u8;
            sum += at(i as isize + r as isize + 1);
            sum -= at(i as isize - r as isize);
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
