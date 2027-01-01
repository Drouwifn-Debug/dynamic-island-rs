//! Live liquid glass: pictures of the screen under the island keep coming (without the island in them), and the glass over
//! them is made again for the shape the island has now — the pill, the open panel, or anything in between while it springs.

use crate::backdrop;
use crate::lens::{render_lens, LensParams, Snapshot};
use tiny_skia::*;

/// A picture of a part of the screen, BGRA as Windows gives it, its top left corner at (`x`, `y`) of the screen.
pub struct LivePic {
    pub x: i32,
    pub y: i32,
    pub w: usize,
    pub h: usize,
    pub bgra: Vec<u8>,
}

/// A rounded shape on the screen, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

/// The glass of a shape: an opaque picture and where its corner lies on the screen.
pub struct LiveGlass {
    pub pix: Pixmap,
    pub left: i32,
    pub top: i32,
}

impl LivePic {
    /// The part of `a` (screen) that the picture has, in its own pixels: x0, y0, x1, y1.
    fn clip(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Option<(usize, usize, usize, usize)> {
        if self.bgra.len() < self.w * self.h * 4 {
            return None;
        }
        let at = |v: f32, origin: i32, len: usize| (v as i64 - origin as i64).clamp(0, len as i64) as usize;
        let (a, b, c, d) = (at(x0.floor(), self.x, self.w), at(y0.floor(), self.y, self.h), at(x1.ceil(), self.x, self.w), at(y1.ceil(), self.y, self.h));
        (c > a && d > b).then_some((a, b, c, d))
    }

    /// Next to nothing but pure black. The magnifier hands out such pictures now and then, right after it changed its size.
    /// (A screen can be black as well: whoever asks must not wait for another one for ever.)
    pub fn blank(&self) -> bool {
        let (mut black, mut all) = (0usize, 0usize);
        for p in self.bgra.chunks_exact(4).step_by(7) {
            black += (p[0] == 0 && p[1] == 0 && p[2] == 0) as usize;
            all += 1;
        }
        black * 20 >= all * 19
    }

    /// Does the picture have the whole shape (a few pixels at its edge do not matter: the glass repeats the last ones).
    pub fn covers(&self, a: &Area) -> bool {
        const SLACK: f32 = 8.0;
        a.x + SLACK >= self.x as f32 && a.y + SLACK >= self.y as f32 && a.x + a.w - SLACK <= (self.x as i64 + self.w as i64) as f32 && a.y + a.h - SLACK <= (self.y as i64 + self.h as i64) as f32
    }

    /// The mean brightness (0..1) under the shape, from every fourth pixel each way.
    pub fn luma(&self, a: &Area) -> Option<f32> {
        let (x0, y0, x1, y1) = self.clip(a.x, a.y, a.x + a.w, a.y + a.h)?;
        let (mut sum, mut n) = (0u64, 0u64);
        for y in (y0..y1).step_by(4) {
            for x in (x0..x1).step_by(4) {
                let p = &self.bgra[(y * self.w + x) * 4..][..3];
                sum += 29 * p[0] as u64 + 150 * p[1] as u64 + 77 * p[2] as u64;
                n += 1;
            }
        }
        (n > 0).then(|| (sum as f64 / (n as f64 * 256.0 * 255.0)) as f32)
    }
}

/// Is the island itself in this picture of the screen? (Windows did not leave it out, and the glass would show its own
/// glass again and again.) `shown` = the frame on the screen now: premultiplied BGRA, `w` x `h` pixels in rows of
/// `stride` bytes, its corner at (`x`, `y`) of the screen. Where the island is opaque, a picture without it hardly ever
/// repeats its sharp edges (the rim, the letters) exactly where they are.
pub fn shows_itself(pic: &LivePic, shown: &[u8], stride: usize, x: i32, y: i32, w: usize, h: usize) -> bool {
    const SHARP: u8 = 40;
    const SAME: u8 = 3;
    if w < 3 || h < 3 || stride < w * 4 || shown.len() < (h - 1) * stride + w * 4 || pic.bgra.len() < pic.w * pic.h * 4 {
        return false;
    }
    // the picture at a point of the frame
    let seen = |col: usize, row: usize| {
        let (px, py) = (x as i64 + col as i64 - pic.x as i64, y as i64 + row as i64 - pic.y as i64);
        (px >= 0 && py >= 0 && (px as usize) < pic.w && (py as usize) < pic.h).then(|| &pic.bgra[(py as usize * pic.w + px as usize) * 4..][..3])
    };
    let at = |col: usize, row: usize| &shown[row * stride + col * 4..][..4];
    let apart = |a: &[u8], b: &[u8]| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
    let (mut edges, mut same) = (0u32, 0u32);
    for row in (0..h - 2).step_by(2) {
        for col in (0..w - 2).step_by(2) {
            let a = at(col, row);
            if a[3] != 255 {
                continue;
            }
            for (c, r) in [(col + 2, row), (col, row + 2)] {
                let b = at(c, r);
                if b[3] != 255 || apart(a, b) < SHARP {
                    continue;
                }
                let (Some(pa), Some(pb)) = (seen(col, row), seen(c, r)) else { continue };
                edges += 1;
                same += (apart(pa, a) <= SAME && apart(pb, b) <= SAME) as u32;
            }
        }
    }
    edges >= 16 && same * 4 >= edges * 3
}

/// Width of the curved edge of the glass of a shape `h` pixels high.
fn bevel(h: f32, s: f32) -> f32 {
    (h * 0.42).min(34.0 * s).max(2.0)
}

/// How far around a shape `h` pixels high the glass looks (its edge pulls in what is around).
pub fn reach(h: f32, s: f32) -> f32 {
    bevel(h, s) * 1.15 + 4.0 * s
}

/// Enlarges a premultiplied RGBA picture `d` times (bilinear, the edge pixels repeated) into `out` (`gw` x `gh`); the top
/// left corner of the small picture lies at (`ox`, `oy`) of it.
#[allow(clippy::too_many_arguments)]
fn enlarge(small: &[u8], sw: usize, sh: usize, d: usize, ox: i32, oy: i32, out: &mut [u8], gw: usize, gh: usize) {
    if sw < 2 || sh < 2 || small.len() < sw * sh * 4 || out.len() < gw * gh * 4 {
        return;
    }
    // for a column or a row of the big picture: the first of two pixels of the small one and the weight of the second (0..256)
    let at = |v: usize, origin: i32, len: usize| -> (usize, u32) {
        let u = (((v as i32 - origin) as f32 + 0.5) / d as f32 - 0.5).clamp(0.0, (len - 1) as f32);
        let i = (u as usize).min(len - 2);
        (i, ((u - i as f32) * 256.0 + 0.5) as u32)
    };
    let cols: Vec<(usize, u32)> = (0..gw).map(|x| at(x, ox, sw)).collect();
    // a row of the small picture made as wide as the big one (in 1/256 steps)
    let widen = |row: usize, to: &mut [u16]| {
        let src = &small[row * sw * 4..(row + 1) * sw * 4];
        for (o, &(i, f)) in to.chunks_exact_mut(4).zip(&cols) {
            let p = &src[i * 4..i * 4 + 8];
            for c in 0..4 {
                o[c] = (p[c] as u32 * (256 - f) + p[c + 4] as u32 * f) as u16;
            }
        }
    };
    let (mut a, mut b) = (vec![0u16; gw * 4], vec![0u16; gw * 4]);
    let mut have = None;
    for (y, row) in out.chunks_exact_mut(gw * 4).take(gh).enumerate() {
        let (i, f) = at(y, oy, sh);
        if have != Some(i) {
            if i > 0 && have == Some(i - 1) {
                std::mem::swap(&mut a, &mut b);
            } else {
                widen(i, &mut a);
            }
            widen(i + 1, &mut b);
            have = Some(i);
        }
        for ((o, &a), &b) in row.iter_mut().zip(&a).zip(&b) {
            *o = ((a as u32 * (256 - f) + b as u32 * f + 32768) >> 16) as u8;
        }
    }
}

/// The blurred picture that glass is made from. It is kept while the same picture is asked for in the same way: the
/// shapes of a spring then cost only the bending.
pub struct Blurred {
    key: (u32, [usize; 4], bool, usize),
    snap: Snapshot,
    soft: Option<Snapshot>,
}

/// The glass of the shape `a` over the picture: `s` = pixels per DIP, `refract` = the slider "Преломление" (percent, 0 =
/// plain frosted glass). A low shape (the pill) is clearer and drawn at full size, a tall one (the panel) is more frosted
/// and made at half the size.
pub fn make(pic: &LivePic, a: &Area, s: f32, refract: u8) -> Option<LiveGlass> {
    make_kept(pic, 0, &mut None, a, s, refract)
}

/// As [`make`]; `id` names the picture (a new picture has a new one), `kept` holds what can be used again.
pub fn make_kept(pic: &LivePic, id: u32, kept: &mut Option<Blurred>, a: &Area, s: f32, refract: u8) -> Option<LiveGlass> {
    make_shaped(pic, id, kept, a, s, refract, bevel(a.h, s))
}

/// As [`make_kept`], with a curved edge `edge` pixels wide.
pub fn make_shaped(pic: &LivePic, id: u32, kept: &mut Option<Blurred>, a: &Area, s: f32, refract: u8, edge: f32) -> Option<LiveGlass> {
    if a.w < 4.0 || a.h < 4.0 {
        return None;
    }
    let tall = a.h > 90.0 * s;
    let lens = refract > 0;
    let down = match (tall, lens) {
        (false, true) => s.floor().max(1.0),
        (false, false) | (true, true) => (2.0 * s).floor().max(2.0),
        (true, false) => (4.0 * s).round().max(2.0),
    } as usize;
    let m = reach(a.h, s);
    let near = pic.clip(a.x - m, a.y - m, a.x + a.w + m, a.y + a.h + m)?;
    // a tall shape is made from the whole picture, so that it serves every size of a spring; a low one from around itself
    // (at full size the whole picture of a panel would be slow)
    let (x0, y0, x1, y1) = if tall { (0, 0, pic.w, pic.h) } else { near };
    // the corner of that part on the screen
    let (ox, oy) = (pic.x + x0 as i32, pic.y + y0 as i32);
    // a light blur, so the lens does not show single pixels, and a little more colour, like the glass of the phone
    // (plain frosted glass is blurred and coloured more)
    let (passes, sat) = match (lens, tall) {
        (true, true) => (4, 1.3),
        (true, false) => (1, 1.3),
        (false, true) => (1, 1.55),
        (false, false) => (5, 1.55),
    };
    let key = (id, [x0, y0, x1, y1], lens, down);
    if kept.as_ref().map(|k| k.key) != Some(key) {
        let snap = backdrop::live(&pic.bgra, pic.w, x0, y0, x1 - x0, y1 - y0, down, passes, sat)?;
        let snap = if !lens && tall { backdrop::soften_fast(&snap, 3, 4) } else { snap };
        // the frosted middle (the edge of the lens stays clear)
        let soft = lens.then(|| backdrop::soften_fast(&snap, if tall { 6 } else { (3.0 * s / down as f32).round().max(1.0) as usize }, 3));
        *kept = Some(Blurred { key, snap, soft });
    }
    let Blurred { snap, soft, .. } = kept.as_ref()?;
    let d = down as f32;
    let p = LensParams { strength: (refract as f32 / 100.0).min(1.2), bevel_px: edge / d, ..LensParams::default() };
    // a little larger than the shape: the composer smooths the edge of the island itself
    let grow = 1.5;
    let (lx, ly) = ((a.x - grow - ox as f32) / d, (a.y - grow - oy as f32) / d);
    let data = render_lens(snap, soft.as_ref(), &p, lx, ly, (a.w + 2.0 * grow) / d, (a.h + 2.0 * grow) / d, (a.r + grow) / d);

    let (gx, gy) = ((a.x - 2.0).floor() as i32, (a.y - 2.0).floor() as i32);
    let gw = ((a.x + a.w + 2.0).ceil() as i32 - gx).max(1) as u32;
    let gh = ((a.y + a.h + 2.0).ceil() as i32 - gy).max(1) as u32;
    let mut pix = Pixmap::new(gw, gh)?;
    enlarge(&data, snap.w, snap.h, down, ox - gx, oy - gy, pix.data_mut(), gw as usize, gh as usize);
    // opaque: what was left see-through (outside the shape, never seen) is filled with the dark base colour
    for px in pix.data_mut().chunks_exact_mut(4) {
        let inv = 255 - px[3] as u32;
        if inv > 0 {
            px[0] = (px[0] as u32 + 9 * inv / 255).min(255) as u8;
            px[1] = (px[1] as u32 + 9 * inv / 255).min(255) as u8;
            px[2] = (px[2] as u32 + 12 * inv / 255).min(255) as u8;
            px[3] = 255;
        }
    }
    Some(LiveGlass { pix, left: gx, top: gy })
}

#[cfg(test)]
mod tests {
    #[test]
    fn enlarging_keeps_the_places_and_repeats_the_edges() {
        // 3 x 2 pixels, one red channel, enlarged twice and put one pixel to the left and up
        let small: Vec<u8> = [0u8, 100, 200, 0, 100, 200].iter().flat_map(|&v| [v, 0, 0, 255]).collect();
        let mut out = vec![0u8; 8 * 6 * 4];
        super::enlarge(&small, 3, 2, 2, -1, -1, &mut out, 8, 6);
        let row: Vec<u8> = (0..8).map(|x| out[x * 4]).collect();
        // the middles of the big pixels lie a quarter and three quarters between the small ones
        assert_eq!(row, [25, 75, 125, 175, 200, 200, 200, 200]);
        assert!(out.chunks_exact(4).all(|p| p[3] == 255 && p[1] == 0));
        assert_eq!(&out[5 * 8 * 4..][..8], &out[4 * 8 * 4..][..8]);
    }

    use super::*;

    #[test]
    fn a_picture_with_the_island_in_it_is_told_apart() {
        let (w, h) = (80usize, 40usize);
        // the frame: an opaque island with bright stripes, a see-through margin around it
        let mut shown = vec![0u8; w * h * 4];
        for y in 4..h - 4 {
            for x in 6..w - 6 {
                let v = if (x / 4) % 2 == 0 { 230 } else { 40 };
                shown[(y * w + x) * 4..][..4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        // the screen: a flat colour, and the island drawn over it (not left out) or not at all
        let pic = |with: bool, shift: usize| {
            let mut bgra = [90u8, 90, 90, 255].repeat(100 * 60);
            if with {
                for y in 4..h - 4 {
                    for x in 6..w - 6 {
                        let o = ((y + 10) * 100 + x + 10 + shift) * 4;
                        bgra[o..o + 4].copy_from_slice(&shown[(y * w + x) * 4..][..4]);
                    }
                }
            }
            LivePic { x: 500, y: 0, w: 100, h: 60, bgra }
        };
        let see = |p: &LivePic| shows_itself(p, &shown, w * 4, 510, 10, w, h);
        assert!(see(&pic(true, 0)));
        assert!(!see(&pic(false, 0)));
        assert!(!see(&pic(true, 3)), "something alike but elsewhere");
        assert!(!shows_itself(&pic(true, 0), &shown[..100], w * 4, 510, 10, w, h));
    }

    #[test]
    fn a_kept_blur_gives_the_same_glass() {
        let pic = screen(0, 0, 500, 400);
        let mut kept = None;
        for h in [80.0f32, 200.0, 300.0, 34.0] {
            let a = Area { x: 60.0, y: 20.0, w: 300.0, h, r: 16.0 };
            let fresh = make(&pic, &a, 1.0, 85).unwrap();
            for _ in 0..2 {
                let again = make_kept(&pic, 7, &mut kept, &a, 1.0, 85).unwrap();
                assert_eq!((again.left, again.top), (fresh.left, fresh.top));
                assert_eq!(again.pix.data(), fresh.pix.data(), "height {h}");
            }
        }
    }

    /// A screen with a red field on the left and a blue one on the right of x = 200.
    fn screen(x: i32, y: i32, w: usize, h: usize) -> LivePic {
        let mut bgra = vec![255u8; w * h * 4];
        for (i, p) in bgra.chunks_exact_mut(4).enumerate() {
            let sx = x + (i % w) as i32;
            p[..3].copy_from_slice(if sx < 200 { &[20, 20, 220] } else { &[220, 20, 20] });
        }
        LivePic { x, y, w, h, bgra }
    }

    fn rgb(g: &LiveGlass, x: i32, y: i32) -> [u8; 4] {
        let i = (((y - g.top) * g.pix.width() as i32 + (x - g.left)) * 4) as usize;
        g.pix.data()[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn the_glass_shows_what_is_under_the_shape_now() {
        for s in [1.0f32, 1.5, 2.0] {
            let pic = screen(60, 0, (300.0 * s) as usize, (80.0 * s) as usize);
            let a = Area { x: 140.0, y: 10.0, w: 120.0 * s, h: 34.0 * s, r: 17.0 * s };
            let g = make(&pic, &a, s, 85).unwrap();
            assert!(g.left <= a.x as i32 && g.left as f32 + g.pix.width() as f32 >= a.x + a.w, "{s}");
            let left = rgb(&g, 170, (a.y + a.h / 2.0) as i32);
            let right = rgb(&g, (a.x + a.w - 20.0 * s) as i32, (a.y + a.h / 2.0) as i32);
            assert!(left[0] > 150 && left[2] < 90 && left[3] == 255, "{s} {left:?}");
            assert!(right[2] > 150 && right[0] < 90, "{s} {right:?}");
        }
    }

    #[test]
    fn a_tall_shape_is_frosted_and_plain_glass_does_not_bend() {
        let pic = screen(0, 0, 500, 400);
        let a = Area { x: 60.0, y: 20.0, w: 300.0, h: 300.0, r: 36.0 };
        for refract in [85u8, 0] {
            let g = make(&pic, &a, 1.0, refract).unwrap();
            // the colours run into each other where they meet
            let mid = rgb(&g, 200, 170);
            assert!(mid[0] > 60 && mid[2] > 60, "{refract} {mid:?}");
            let far = rgb(&g, 90, 170);
            assert!(far[0] > 180, "{refract} {far:?}");
        }
    }

    #[test]
    fn a_black_picture_is_told_apart() {
        let pic = |bgra: Vec<u8>| LivePic { x: 0, y: 0, w: 100, h: 60, bgra };
        assert!(pic(vec![0; 100 * 60 * 4]).blank());
        // nothing but the alpha byte: black as well
        assert!(pic([0u8, 0, 0, 255].repeat(100 * 60)).blank());
        assert!(!pic([12u8, 12, 12, 255].repeat(100 * 60)).blank(), "a dark screen is not black");
        // a corner of the old, smaller picture and black around it
        let mut part = [0u8, 0, 0, 255].repeat(100 * 60);
        part[..100 * 4 * 2].fill(200);
        assert!(pic(part.clone()).blank());
        part[..100 * 4 * 10].fill(200);
        assert!(!pic(part).blank());
    }

    #[test]
    fn coverage_and_brightness() {
        let pic = screen(100, 0, 200, 60);
        assert!(pic.covers(&Area { x: 100.0, y: 0.0, w: 200.0, h: 60.0, r: 10.0 }));
        assert!(pic.covers(&Area { x: 94.0, y: 0.0, w: 200.0, h: 60.0, r: 10.0 }));
        assert!(!pic.covers(&Area { x: 20.0, y: 0.0, w: 200.0, h: 60.0, r: 10.0 }));
        assert!(!pic.covers(&Area { x: 100.0, y: 0.0, w: 200.0, h: 200.0, r: 10.0 }));
        let red = pic.luma(&Area { x: 100.0, y: 0.0, w: 60.0, h: 40.0, r: 0.0 }).unwrap();
        assert!((red - (77.0 * 220.0 + 150.0 * 20.0 + 29.0 * 20.0) / (256.0 * 255.0)).abs() < 0.002, "{red}");
        assert!(pic.luma(&Area { x: 900.0, y: 0.0, w: 60.0, h: 40.0, r: 0.0 }).is_none());
        // off the picture: no glass
        assert!(make(&pic, &Area { x: 900.0, y: 0.0, w: 60.0, h: 40.0, r: 0.0 }, 1.0, 85).is_none());
    }
}
