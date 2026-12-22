//! A small reader of SVG path data ("M12 7a5 5 0 1 0 0 10z"): M, L, H, V, C, A, Z in capitals and in small letters, with the
//! numbers glued together the way SVG allows ("-5.925-4.128", ".01", "1 0-11.62"). The weather icons of the old island are
//! such paths on a 24 x 24 grid; arcs are turned into cubic curves.

use std::f32::consts::PI;
use tiny_skia::{Path, PathBuilder};

struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }

    /// A number follows (not a letter, not the end).
    fn more(&mut self) -> bool {
        self.skip();
        self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || matches!(self.s[self.i], b'-' | b'+' | b'.'))
    }

    fn num(&mut self) -> Option<f32> {
        self.skip();
        let st = self.i;
        if self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+') {
            self.i += 1;
        }
        let mut dot = false;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i < self.s.len() && matches!(self.s[self.i], b'e' | b'E') {
            let save = self.i;
            self.i += 1;
            if self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+') {
                self.i += 1;
            }
            let d0 = self.i;
            while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
                self.i += 1;
            }
            if self.i == d0 {
                self.i = save;
            }
        }
        std::str::from_utf8(&self.s[st..self.i]).ok()?.parse().ok()
    }

    /// The flags of an arc are one character each ("0" or "1"), they may touch the next number.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        match c {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }
}

/// The path, or `None` if the text is not path data.
pub fn parse(d: &str) -> Option<Path> {
    let mut r = Reader { s: d.as_bytes(), i: 0 };
    let mut pb = PathBuilder::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut cmd = 0u8;
    let mut open = false;
    loop {
        r.skip();
        if r.i >= r.s.len() {
            break;
        }
        let c = r.s[r.i];
        if c.is_ascii_alphabetic() {
            cmd = c;
            r.i += 1;
            if matches!(cmd, b'Z' | b'z') {
                if open {
                    pb.close();
                    open = false;
                }
                x = sx;
                y = sy;
                continue;
            }
        } else if !r.more() || cmd == 0 {
            return None;
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let nx = r.num()? + ox;
                let ny = r.num()? + oy;
                pb.move_to(nx, ny);
                open = true;
                x = nx;
                y = ny;
                sx = nx;
                sy = ny;
                // more pairs after a move are lines
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let nx = r.num()? + ox;
                let ny = r.num()? + oy;
                pb.line_to(nx, ny);
                x = nx;
                y = ny;
            }
            b'H' => {
                let nx = r.num()? + ox;
                pb.line_to(nx, y);
                x = nx;
            }
            b'V' => {
                let ny = r.num()? + oy;
                pb.line_to(x, ny);
                y = ny;
            }
            b'C' => {
                let x1 = r.num()? + ox;
                let y1 = r.num()? + oy;
                let x2 = r.num()? + ox;
                let y2 = r.num()? + oy;
                let nx = r.num()? + ox;
                let ny = r.num()? + oy;
                pb.cubic_to(x1, y1, x2, y2, nx, ny);
                x = nx;
                y = ny;
            }
            b'A' => {
                let rx = r.num()?;
                let ry = r.num()?;
                let phi = r.num()?;
                let fa = r.flag()?;
                let fs = r.flag()?;
                let nx = r.num()? + ox;
                let ny = r.num()? + oy;
                arc(&mut pb, x, y, rx, ry, phi, fa, fs, nx, ny);
                x = nx;
                y = ny;
            }
            _ => return None,
        }
    }
    pb.finish()
}

/// An elliptical arc as cubic curves (SVG implementation notes, F.6.5 and F.6.6).
#[allow(clippy::too_many_arguments)]
fn arc(pb: &mut PathBuilder, x1: f32, y1: f32, rx: f32, ry: f32, phi_deg: f32, fa: bool, fs: bool, x2: f32, y2: f32) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if (x1 == x2 && y1 == y2) || rx == 0.0 || ry == 0.0 {
        pb.line_to(x2, y2);
        return;
    }
    let phi = phi_deg.to_radians();
    let (cp, sp) = (phi.cos(), phi.sin());
    let dx = (x1 - x2) / 2.0;
    let dy = (y1 - y2) / 2.0;
    let x1p = cp * dx + sp * dy;
    let y1p = -sp * dx + cp * dy;
    let lam = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry);
    if lam > 1.0 {
        let k = lam.sqrt();
        rx *= k;
        ry *= k;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let coef = if den == 0.0 { 0.0 } else { (num / den).max(0.0).sqrt() } * if fa != fs { 1.0 } else { -1.0 };
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cp * cxp - sp * cyp + (x1 + x2) / 2.0;
    let cy = sp * cxp + cp * cyp + (y1 + y2) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        a
    };
    let th1 = ang(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dth = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !fs && dth > 0.0 {
        dth -= 2.0 * PI;
    } else if fs && dth < 0.0 {
        dth += 2.0 * PI;
    }
    let n = (dth.abs() / (PI / 2.0) - 1e-4).ceil().max(1.0) as usize;
    let step = dth / n as f32;
    let t = 4.0 / 3.0 * (step / 4.0).tan();
    let mut a = th1;
    for _ in 0..n {
        let (c0, s0) = (a.cos(), a.sin());
        let (c1, s1) = ((a + step).cos(), (a + step).sin());
        // the unit circle: start, control points, end; then the ellipse (scaled, turned, moved)
        let pts = [(c0 - t * s0, s0 + t * c0), (c1 + t * s1, s1 - t * c1), (c1, s1)];
        let map = |(ux, uy): (f32, f32)| {
            let (ex, ey) = (ux * rx, uy * ry);
            (cp * ex - sp * ey + cx, sp * ex + cp * ey + cy)
        };
        let (p1, p2, p3) = (map(pts[0]), map(pts[1]), map(pts[2]));
        pb.cubic_to(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1);
        a += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(d: &str) -> (f32, f32, f32, f32) {
        let b = parse(d).expect(d).bounds();
        (b.left(), b.top(), b.right(), b.bottom())
    }

    fn near(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) {
        for (p, q) in [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)] {
            assert!((p - q).abs() < 0.05, "{:?} != {:?}", a, b);
        }
    }

    #[test]
    fn lines_with_every_kind_of_number() {
        near(bounds("M1 2 L4 6"), (1.0, 2.0, 4.0, 6.0));
        near(bounds("M1 2l3 4"), (1.0, 2.0, 4.0, 6.0));
        near(bounds("M8 16h.01"), (8.0, 16.0, 8.01, 16.0));
        near(bounds("M4.22 4.22l1.42 1.42"), (4.22, 4.22, 5.64, 5.64));
        // a minus sign separates numbers, more pairs after a move are lines
        near(bounds("M19.07 4.93l-1.41 1.41"), (17.66, 4.93, 19.07, 6.34));
        near(bounds("M0 0 10 0 10 5"), (0.0, 0.0, 10.0, 5.0));
        near(bounds("M2 3H9V8"), (2.0, 3.0, 9.0, 8.0));
    }

    #[test]
    fn a_full_circle_from_two_arcs() {
        // the sun: M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10z (the second arc repeats without its letter)
        near(bounds("M12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10z"), (7.0, 7.0, 17.0, 17.0));
    }

    #[test]
    fn the_arcs_of_the_moon_and_the_cloud() {
        // the moon is a circle of radius 9 around (12, 12) cut by a smaller arc: it stays inside the grid and reaches both sides
        let b = bounds("M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z");
        assert!(b.0 > 2.0 && b.0 < 4.0 && b.2 > 20.9 && b.2 < 21.1 && b.1 > 2.9 && b.3 < 22.0, "{:?}", b);
        // the big arc of the cloud reaches the left edge at x = 1 or so
        let b = bounds("M18 10h-1.26A8 8 0 1 0 9 20h9a5 5 0 0 0 0-10z");
        assert!(b.0 > 0.5 && b.0 < 1.5 && b.2 > 22.5 && b.2 < 23.5, "{:?}", b);
    }

    #[test]
    fn flags_that_touch_the_next_number() {
        near(bounds("M12 7a5 5 0 1 0 0 10"), bounds("M12 7a5 5 0 10 0 10"));
    }

    #[test]
    fn rubbish_is_refused() {
        assert!(parse("").is_none());
        assert!(parse("hello").is_none());
        assert!(parse("M1").is_none());
        assert!(parse("M1 2 X3 4").is_none());
    }
}
