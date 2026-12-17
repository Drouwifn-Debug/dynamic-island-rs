//! The island itself: state machine, springs, layout, hit testing and drawing.
//!
//! Platform independent: the Windows layer feeds it with pointer events, media snapshots and screen grabs,
//! calls `tick`, and presents the `Frame` that `render` returns.

use crate::backdrop;
use crate::draw::*;
use crate::lens::{render_lens, LensParams};
use crate::media::{Cmd, Cover, MediaState};
use crate::pill::{self, Battery, Clock, Pill};
use crate::spring::{lerp, smoothstep, Spring};
use crate::text::Fonts;
use crate::theme;
use tiny_skia::*;

// ---- geometry in DIP (1 DIP = 1 pixel at 96 dpi) ----
pub const PANEL_W: f32 = 660.0;
pub const PANEL_H: f32 = 520.0;
pub const PANEL_R: f32 = 36.0;
pub const PILL_W: f32 = pill::REST_W;
pub const PILL_H: f32 = pill::H;
pub const TOP: f32 = 10.0;
pub const MARGIN: f32 = 40.0;

const TABS: [&str; 10] = ["Музыка", "Дела", "Погода", "Система", "Звук", "Буфер", "Сайты", "Полка", "Вид", "Ещё"];

const CLOSE_C: (f32, f32) = (630.0, 30.0);
const PREV_C: (f32, f32) = (101.0, 402.0);
const PLAY_C: (f32, f32) = (168.0, 402.0);
const NEXT_C: (f32, f32) = (235.0, 402.0);
const BAR_X: f32 = 25.0;
const BAR_W: f32 = 286.0;
const BAR_Y: f32 = 342.0;
const VOL_X: f32 = 57.0;
const VOL_W: f32 = 206.0;
const VOL_Y: f32 = 457.0;

/// no cover: the glass is almost neutral (the colour of the old default accent, a weak mix)
const NO_TINT: [f32; 4] = [242.0, 242.0, 242.0, 0.03];

const WHITE: [u8; 4] = [255, 255, 255, 255];
fn white(a: f32) -> [u8; 4] {
    [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0) as u8]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Hit {
    None,
    Pill,
    Panel,
    Close,
    Tab(usize),
    Prev,
    Play,
    Next,
    Prog,
    Vol,
}

impl Hit {
    fn idx(self) -> Option<usize> {
        match self {
            Hit::Pill => Some(0),
            Hit::Close => Some(1),
            Hit::Prev => Some(2),
            Hit::Play => Some(3),
            Hit::Next => Some(4),
            Hit::Prog => Some(5),
            Hit::Vol => Some(6),
            Hit::Tab(i) => Some(7 + i),
            _ => None,
        }
    }
}
const HV: usize = 17;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Collapsed,
    /// waiting for the screen grab
    Wait,
    Opening,
    Open,
    Closing,
}

/// What the platform has to grab from the screen (physical pixels).
#[derive(Clone, Debug)]
pub struct BackdropRequest {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// the island itself (x, y, w, h) relative to the grab: it is in the picture and gets painted over
    pub hole: (i32, i32, i32, i32),
}

/// A picture for the layered window: premultiplied BGRA at the screen position (x, y).
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

struct Glass {
    pix: Pixmap,
    luma: f32,
}

/// How long drawing took (milliseconds, summed over `frames`): the platform writes it to the log.
#[derive(Default, Clone, Copy, Debug)]
pub struct RenderStats {
    pub frames: u32,
    pub build_ms: f32,
    pub rim_ms: f32,
    pub swap_ms: f32,
    pub max_ms: f32,
    /// how many times the whole panel (glass + contents) had to be drawn again, and how long that took
    pub panel_builds: u32,
    pub panel_ms: f32,
}

pub struct App {
    fonts: Fonts,
    scale: f32,
    screen: (i32, i32, i32, i32),
    tabs: Vec<(f32, f32)>,

    phase: Phase,
    t_phase: f32,
    w: Spring,
    h: Spring,
    clock: f32,
    close_from: (f32, f32, f32),
    shrunk: bool,

    media: MediaState,
    pos_base: f32,
    pos_clock: f32,
    cover_big: Option<Pixmap>,
    cover_small: Option<Pixmap>,
    accent: [f32; 3],
    accent_to: [f32; 3],
    /// colour that tints the glass: r, g, b and how strongly it is mixed in (follows the cover, like the accent)
    tint: [f32; 4],
    tint_to: [f32; 4],
    volume: f32,
    muted: bool,
    volume_known: bool,
    pill: Pill,
    pill_hover: bool,
    pill_pressed: bool,

    glass: Option<Glass>,
    cache: Option<(u64, Pixmap)>,
    panel: Option<(u64, Pixmap)>,
    bg: Option<(u64, Pixmap)>,
    cover_id: u32,
    glass_id: u32,
    pending: Option<BackdropRequest>,
    asked: Option<BackdropRequest>,

    pointer: Option<(f32, f32)>,
    down: Option<Hit>,
    drag_frac: Option<f32>,
    hv: [f32; HV],
    light: (f32, f32),
    outside_t: f32,
    pub auto_collapse: bool,

    cmds: Vec<Cmd>,
    dirty: bool,
    busy: bool,
    last_key: u64,
    stats: RenderStats,
}

fn norm(v: (f32, f32)) -> (f32, f32) {
    let l = (v.0 * v.0 + v.1 * v.1).sqrt();
    if l < 1e-4 {
        (-0.55, -0.83)
    } else {
        (v.0 / l, v.1 / l)
    }
}

fn pm(w: u32, h: u32) -> Pixmap {
    Pixmap::new(w.max(1), h.max(1)).expect("pixmap")
}

fn cover_pix(c: &Cover, size: u32) -> Option<Pixmap> {
    let img = image::RgbaImage::from_raw(c.w as u32, c.h as u32, c.rgba.clone())?;
    let r = image::imageops::resize(&img, size, size, image::imageops::FilterType::Triangle);
    let mut p = Pixmap::new(size, size)?;
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(r.as_raw().chunks_exact(4)) {
        d[0] = s[0];
        d[1] = s[1];
        d[2] = s[2];
        d[3] = 255;
    }
    Some(p)
}

fn fmt_time(ms: f32) -> String {
    let s = (ms.max(0.0) / 1000.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The body of the island: a flat dark colour with the finished panel faded over it by `po`, cut to a rounded rectangle.
/// The inside is plain row copying (fast); only the thin edge is smoothed pixel by pixel.
#[allow(clippy::too_many_arguments)]
fn draw_body(out: &mut Pixmap, panel: Option<&Pixmap>, left: i32, top: i32, po: f32, flat: [u8; 3], ix: f32, iy: f32, w: f32, h: f32, r: f32) {
    let (fw, fh) = (out.width() as i32, out.height() as i32);
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let (cx, cy) = (ix + w * 0.5, iy + h * 0.5);
    let (hx, hy) = (w * 0.5 - r, h * 0.5 - r);
    let pq = (po.clamp(0.0, 1.0) * 256.0).round() as i32;
    let f = [flat[0] as i32, flat[1] as i32, flat[2] as i32];
    let (pw, ph) = panel.map(|p| (p.width() as i32, p.height() as i32)).unwrap_or((0, 0));
    let src_data = panel.map(|p| p.data());
    let dst = out.data_mut();

    // colour of the body at one pixel
    let body_at = |x: i32, y: i32| -> [i32; 3] {
        match src_data {
            Some(sd) if pq > 0 => {
                let sx = (x - left).clamp(0, pw - 1);
                let sy = (y - top).clamp(0, ph - 1);
                let o = ((sy * pw + sx) * 4) as usize;
                [f[0] + (((sd[o] as i32 - f[0]) * pq) >> 8), f[1] + (((sd[o + 1] as i32 - f[1]) * pq) >> 8), f[2] + (((sd[o + 2] as i32 - f[2]) * pq) >> 8)]
            }
            _ => f,
        }
    };
    // half width of the shape at the height y
    let half_at = |y: f32| -> f32 {
        let dy = (y - cy).abs();
        if dy > h * 0.5 {
            0.0
        } else if dy <= hy {
            w * 0.5
        } else {
            let t = dy - hy;
            hx + (r * r - t * t).max(0.0).sqrt()
        }
    };

    let y0 = (iy.floor() as i32 - 1).max(0);
    let y1 = ((iy + h).ceil() as i32 + 1).min(fh);
    let xa = (ix.floor() as i32 - 1).max(0);
    let xb = ((ix + w).ceil() as i32 + 1).min(fw);
    for y in y0..y1 {
        let fy = y as f32;
        let hw = half_at(fy).min(half_at(fy + 1.0)) - 1.5;
        let (sl, sr) = if hw > 0.0 { (((cx - hw).ceil() as i32).clamp(xa, xb), ((cx + hw).floor() as i32).clamp(xa, xb)) } else { (xb, xb) };
        let row = (y * fw) as usize * 4;
        // inside: no smoothing needed
        if sr > sl {
            match src_data {
                Some(sd) if pq > 0 => {
                    let sy = (y - top).clamp(0, ph - 1);
                    let (ol, or) = (sl.max(left), sr.min(left + pw));
                    if or <= ol {
                        for x in sl..sr {
                            let c = body_at(x, y);
                            let o = row + x as usize * 4;
                            dst_px(&mut dst[o..o + 4], c);
                        }
                    } else {
                        for x in sl..ol {
                            let c = body_at(x, y);
                            let o = row + x as usize * 4;
                            dst_px(&mut dst[o..o + 4], c);
                        }
                        let n = (or - ol) as usize;
                        let so = ((sy * pw + (ol - left)) * 4) as usize;
                        let dd = &mut dst[row + ol as usize * 4..row + (ol as usize + n) * 4];
                        let ss = &sd[so..so + n * 4];
                        if pq >= 256 {
                            dd.copy_from_slice(ss);
                        } else {
                            for (dp, sp) in dd.chunks_exact_mut(4).zip(ss.chunks_exact(4)) {
                                dp[0] = (f[0] + (((sp[0] as i32 - f[0]) * pq) >> 8)) as u8;
                                dp[1] = (f[1] + (((sp[1] as i32 - f[1]) * pq) >> 8)) as u8;
                                dp[2] = (f[2] + (((sp[2] as i32 - f[2]) * pq) >> 8)) as u8;
                                dp[3] = 255;
                            }
                        }
                        for x in or..sr {
                            let c = body_at(x, y);
                            let o = row + x as usize * 4;
                            dst_px(&mut dst[o..o + 4], c);
                        }
                    }
                }
                _ => {
                    for p in dst[row + sl as usize * 4..row + sr as usize * 4].chunks_exact_mut(4) {
                        p[0] = flat[0];
                        p[1] = flat[1];
                        p[2] = flat[2];
                        p[3] = 255;
                    }
                }
            }
        }
        // the edge: coverage from the distance to the rounded rectangle
        let mut edge = |x: i32| {
            let (px, py) = (x as f32 + 0.5, fy + 0.5);
            let qx = (px - cx).abs() - hx;
            let qy = (py - cy).abs() - hy;
            let sdf = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - sdf).clamp(0.0, 1.0);
            if cov <= 0.0 {
                return;
            }
            let c = body_at(x, y);
            let o = row + x as usize * 4;
            let ic = ((1.0 - cov) * 256.0) as i32;
            let cv = 256 - ic;
            for k in 0..3 {
                dst[o + k] = ((c[k] * cv + dst[o + k] as i32 * ic) >> 8).clamp(0, 255) as u8;
            }
            dst[o + 3] = ((255 * cv + dst[o + 3] as i32 * ic) >> 8).clamp(0, 255) as u8;
        };
        for x in xa..sl.min(xb) {
            edge(x);
        }
        for x in sr.max(xa)..xb {
            edge(x);
        }
    }
}

fn dst_px(d: &mut [u8], c: [i32; 3]) {
    d[0] = c[0].clamp(0, 255) as u8;
    d[1] = c[1].clamp(0, 255) as u8;
    d[2] = c[2].clamp(0, 255) as u8;
    d[3] = 255;
}

/// RGBA <-> BGRA in place.
fn swap_rb(p: &mut Pixmap) {
    let data = p.data_mut();
    match bytemuck::try_cast_slice_mut::<u8, u32>(data) {
        Ok(px) => {
            for v in px.iter_mut() {
                *v = (*v & 0xFF00_FF00) | ((*v & 0xFF) << 16) | ((*v >> 16) & 0xFF);
            }
        }
        Err(_) => {
            for c in data.chunks_exact_mut(4) {
                c.swap(0, 2);
            }
        }
    }
}

/// Soft shadow: drawn at 1/4 resolution, blurred, then enlarged by hand. The part under the body is skipped (the body is opaque).
#[allow(clippy::too_many_arguments)]
fn draw_shadow(out: &mut Pixmap, ix: f32, iy: f32, w: f32, h: f32, r: f32, e: f32, s: f32) {
    let q = 4.0f32;
    let (fw, fh) = (out.width() as usize, out.height() as usize);
    let (sw, sh) = (((fw as f32) / q).ceil() as usize + 2, ((fh as f32) / q).ceil() as usize + 2);
    let mut sp = pm(sw as u32, sh as u32);
    let dy = lerp(3.0, 10.0, e) * s;
    if let Some(p) = rrect(ix / q, (iy + dy) / q, w / q, h / q, r / q) {
        fill(&mut sp, &p, [0, 0, 0, 255], None);
    }
    blur_alpha(&mut sp, (lerp(5.0, 14.0, e) * s / q).round().max(1.0) as usize);
    let opacity = lerp(0.38, 0.55, e);
    let a: Vec<f32> = sp.data().chunks_exact(4).map(|p| p[3] as f32 * opacity).collect();
    let cols: Vec<(usize, f32)> = (0..fw)
        .map(|x| {
            let sx = ((x as f32 + 0.5) / q - 0.5).clamp(0.0, (sw - 1) as f32 - 0.001);
            (sx as usize, sx.fract())
        })
        .collect();
    let (x0, x1) = ((ix + r).max(0.0) as usize, (ix + w - r).max(0.0) as usize);
    // the shadow reaches only so far: do not touch the rest of the (possibly much bigger) frame
    let reach = (lerp(5.0, 14.0, e) * 3.0 + lerp(3.0, 10.0, e)) * s + 8.0;
    let (ya, yb) = (((iy - reach).floor().max(0.0)) as usize, (((iy + h + reach).ceil()).max(0.0) as usize).min(fh));
    let (xa, xb) = (((ix - reach).floor().max(0.0)) as usize, (((ix + w + reach).ceil()).max(0.0) as usize).min(fw));
    let data = out.data_mut();
    for y in ya..yb {
        let sy = ((y as f32 + 0.5) / q - 0.5).clamp(0.0, (sh - 1) as f32 - 0.001);
        let (r0, fy) = (sy as usize, sy.fract());
        let skip = (y as f32) >= iy + r && (y as f32) < iy + h - r;
        for x in xa..xb {
            if skip && x >= x0 && x < x1 {
                continue;
            }
            let (c0, fx) = cols[x];
            let i = r0 * sw + c0;
            let t = a[i] * (1.0 - fx) + a[i + 1] * fx;
            let b = a[i + sw] * (1.0 - fx) + a[i + sw + 1] * fx;
            let v = t * (1.0 - fy) + b * fy;
            if v >= 0.5 {
                data[(y * fw + x) * 4 + 3] = v as u8;
            }
        }
    }
}

impl App {
    /// `screen` = the primary monitor (x, y, width, height) in physical pixels, `scale` = dpi / 96.
    pub fn new(mut fonts: Fonts, scale: f32, screen: (i32, i32, i32, i32)) -> App {
        // tabs: one row, the free space is shared as padding
        let widths: Vec<f32> = TABS.iter().map(|t| fonts.measure(t, 13.0, true)).collect();
        let (l, r, gap) = (22.0f32, 604.0f32, 4.0f32);
        let sum: f32 = widths.iter().sum();
        let pad = (((r - l) - sum - gap * 9.0) / 20.0).clamp(5.0, 12.0);
        let total = sum + 20.0 * pad + gap * 9.0;
        let mut x = l + ((r - l) - total).max(0.0) / 2.0;
        let mut tabs = Vec::new();
        for w in &widths {
            tabs.push((x, w + 2.0 * pad));
            x += w + 2.0 * pad + gap;
        }
        let mut a = App {
            fonts,
            scale,
            screen,
            tabs,
            phase: Phase::Collapsed,
            t_phase: 0.0,
            w: Spring::new(PILL_W),
            h: Spring::new(PILL_H),
            clock: 0.0,
            close_from: (0.0, 0.0, 1.0),
            shrunk: false,
            media: MediaState::default(),
            pos_base: 0.0,
            pos_clock: 0.0,
            cover_big: None,
            cover_small: None,
            accent: [150.0, 160.0, 215.0],
            accent_to: [150.0, 160.0, 215.0],
            tint: NO_TINT,
            tint_to: NO_TINT,
            volume: 0.5,
            muted: false,
            volume_known: false,
            pill: Pill::new(),
            pill_hover: false,
            pill_pressed: false,
            glass: None,
            cache: None,
            panel: None,
            bg: None,
            cover_id: 0,
            glass_id: 0,
            pending: None,
            asked: None,
            pointer: None,
            down: None,
            drag_frac: None,
            hv: [0.0; HV],
            light: norm((-0.55, -0.83)),
            outside_t: 0.0,
            auto_collapse: true,
            cmds: Vec::new(),
            dirty: true,
            busy: false,
            last_key: 0,
            stats: RenderStats::default(),
        };
        a.w.tune(0.38, 0.8);
        a.h.tune(0.38, 0.8);
        a
    }

    // ------------------------------------------------------------------ input from the platform

    pub fn set_media(&mut self, m: MediaState) {
        if m == self.media {
            return;
        }
        self.pos_base = m.position_ms as f32;
        self.pos_clock = self.clock;
        self.media = m;
        self.pill.set_music(&mut self.fonts, self.media.active, &self.media.title, &self.media.artist);
        self.dirty = true;
    }

    pub fn set_cover(&mut self, c: Option<Cover>) {
        let s = self.scale;
        self.cover_id = self.cover_id.wrapping_add(1);
        match c {
            Some(c) => {
                self.cover_big = cover_pix(&c, (176.0 * s).round() as u32);
                self.cover_small = cover_pix(&c, (22.0 * s).round() as u32);
                self.accent_to = {
                    let a = theme::accent_from_rgba(&c.rgba, c.w, c.h);
                    [a[0] as f32, a[1] as f32, a[2] as f32]
                };
                self.tint_to = match theme::tint_from_rgba(&c.rgba, c.w, c.h) {
                    Some(t) => [t[0] as f32, t[1] as f32, t[2] as f32, 0.30],
                    None => NO_TINT,
                };
                // the glass is not on the screen now: take the new colour at once (no panel redraws while it is fading)
                if matches!(self.phase, Phase::Collapsed | Phase::Wait) {
                    self.tint = self.tint_to;
                }
            }
            None => {
                self.cover_big = None;
                self.cover_small = None;
                self.accent_to = [150.0, 160.0, 215.0];
                self.tint_to = NO_TINT;
                if matches!(self.phase, Phase::Collapsed | Phase::Wait) {
                    self.tint = self.tint_to;
                }
            }
        }
        self.dirty = true;
    }

    /// The system volume (and whether it is muted). A change made elsewhere (keys, another program) shows the volume bar in the pill.
    pub fn set_volume(&mut self, v: f32, muted: bool) {
        if self.down == Some(Hit::Vol) {
            return;
        }
        let v = v.clamp(0.0, 1.0);
        if (v - self.volume).abs() > 0.004 || muted != self.muted {
            let flash = self.volume_known && matches!(self.phase, Phase::Collapsed | Phase::Wait);
            self.volume = v;
            self.muted = muted;
            self.pill.show_volume(v, muted, flash);
            self.dirty = true;
        }
        self.volume_known = true;
    }

    /// Local time (the platform calls it about once a second).
    pub fn set_clock(&mut self, c: Clock) {
        if self.pill.set_clock(c) {
            self.dirty = true;
        }
    }

    /// The battery, `None` on a PC without one.
    pub fn set_battery(&mut self, b: Option<Battery>) {
        if self.pill.set_battery(b) {
            self.dirty = true;
        }
        // a plug-in sign is a reason to wake up
        self.dirty = true;
    }

    /// Seconds left on a timer (`None` = no timer): the pill shows it.
    pub fn set_timer(&mut self, secs: Option<u32>) {
        self.pill.set_timer(secs);
        self.dirty = true;
    }

    /// The pill shows a green check and `text` for `secs` seconds.
    pub fn flash_done(&mut self, text: &str, secs: f32) {
        self.pill.flash_done(text, secs);
        self.dirty = true;
    }

    /// The pill shows a bell and `text` for `secs` seconds.
    pub fn flash_event(&mut self, text: &str, secs: f32) {
        self.pill.flash_event(text, secs);
        self.dirty = true;
    }

    pub fn pill_options(&self) -> pill::Options {
        self.pill.opts
    }

    pub fn set_pill_options(&mut self, o: pill::Options) {
        self.pill.set_options(&mut self.fonts, o);
        self.dirty = true;
    }

    pub fn take_stats(&mut self) -> RenderStats {
        std::mem::take(&mut self.stats)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn take_commands(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.cmds)
    }

    pub fn take_backdrop_request(&mut self) -> Option<BackdropRequest> {
        let r = self.pending.take();
        if r.is_some() {
            self.asked = r.clone();
        }
        r
    }

    /// The raw grab (BGRA, `w * h`) of the area that `take_backdrop_request` asked for.
    pub fn provide_backdrop(&mut self, raw_bgra: &[u8], w: usize, h: usize) {
        if self.phase != Phase::Wait {
            return;
        }
        let s = self.scale;
        let down = (2.0 * s).round().max(1.0) as usize;
        let hole = self.asked.as_ref().map(|r| (r.hole.0.max(0) as usize, r.hole.1.max(0) as usize, r.hole.2.max(0) as usize, r.hole.3.max(0) as usize));
        self.glass = None;
        self.glass_id = self.glass_id.wrapping_add(1);
        if let Some(snap) = backdrop::prepare(raw_bgra, w, h, hole, down) {
            let mut p = LensParams::default();
            p.bevel_px = 30.0 * snap.w as f32 / 660.0;
            let data = render_lens(&snap, &p, 0.0, 0.0, snap.w as f32, snap.h as f32, PANEL_R * s / down as f32);
            if let Some(size) = IntSize::from_wh(snap.w as u32, snap.h as u32) {
                if let Some(small) = Pixmap::from_vec(data, size) {
                    // enlarge once to the size of the panel, so drawing it later is a plain copy
                    let (gw, gh) = ((PANEL_W * s).round() as u32, (PANEL_H * s).round() as u32);
                    if let Some(mut pix) = Pixmap::new(gw, gh) {
                        let tr = Transform::from_row(gw as f32 / small.width() as f32, 0.0, 0.0, gh as f32 / small.height() as f32, 0.0, 0.0);
                        let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
                        pix.draw_pixmap(0, 0, small.as_ref(), &paint, tr, None);
                        self.glass = Some(Glass { pix, luma: snap.luma });
                    }
                }
            }
        }
        self.begin_open();
    }

    /// The grab did not work: open without glass (a plain dark panel).
    pub fn backdrop_failed(&mut self) {
        if self.phase == Phase::Wait {
            self.glass = None;
            self.glass_id = self.glass_id.wrapping_add(1);
            self.begin_open();
        }
    }

    pub fn pointer_move(&mut self, sx: i32, sy: i32) {
        let p = Some((sx as f32, sy as f32));
        if self.pointer == p {
            // Windows sends a move when the window moves under a still mouse: not a reason to redraw
            return;
        }
        self.pointer = p;
        self.dirty = true;
        match self.down {
            Some(Hit::Prog) => self.drag_progress(),
            Some(Hit::Vol) => self.drag_volume(),
            _ => {}
        }
    }

    pub fn pointer_leave(&mut self) {
        self.pointer = None;
        self.dirty = true;
    }

    pub fn pointer_down(&mut self, sx: i32, sy: i32) {
        self.pointer = Some((sx as f32, sy as f32));
        let h = self.hit();
        self.down = Some(h);
        match h {
            Hit::Prog if self.media.active => self.drag_progress(),
            Hit::Vol => self.drag_volume(),
            _ => {}
        }
        self.dirty = true;
    }

    pub fn pointer_up(&mut self, sx: i32, sy: i32) {
        self.pointer = Some((sx as f32, sy as f32));
        let h = self.hit();
        let d = self.down.take();
        self.dirty = true;
        if let Some(f) = self.drag_frac.take() {
            if self.media.duration_ms > 0 {
                let ms = (f * self.media.duration_ms as f32) as u64;
                self.cmds.push(Cmd::SeekMs(ms));
                self.pos_base = ms as f32;
                self.pos_clock = self.clock;
            }
            return;
        }
        if d != Some(h) {
            return;
        }
        match h {
            Hit::Pill => self.request_open(),
            Hit::Close => self.collapse(),
            Hit::Play => {
                self.cmds.push(Cmd::TogglePlay);
                // optimistic: the real state arrives with the next snapshot
                let p = self.position_ms();
                self.media.playing = !self.media.playing;
                self.pos_base = p;
                self.pos_clock = self.clock;
            }
            Hit::Next => self.cmds.push(Cmd::Next),
            Hit::Prev => self.cmds.push(Cmd::Prev),
            _ => {}
        }
    }

    /// Mouse wheel over the island = volume (one notch = 2 %).
    pub fn wheel(&mut self, notches: f32) {
        if self.hit() == Hit::None {
            return;
        }
        self.volume = (self.volume + 0.02 * notches).clamp(0.0, 1.0);
        self.cmds.push(Cmd::Volume(self.volume));
        self.pill.show_volume(self.volume, self.muted, matches!(self.phase, Phase::Collapsed | Phase::Wait));
        self.dirty = true;
    }

    /// Opens the panel (the same as a click on the pill).
    pub fn open(&mut self) {
        self.request_open();
    }

    pub fn collapse(&mut self) {
        match self.phase {
            Phase::Open | Phase::Opening => {
                self.close_from = self.alphas();
                self.phase = Phase::Closing;
                self.t_phase = 0.0;
                self.shrunk = false;
                self.dirty = true;
            }
            Phase::Wait => {
                self.phase = Phase::Collapsed;
                self.pending = None;
                self.dirty = true;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ state

    fn anchor(&self) -> (f32, f32) {
        let (sx, sy, sw, _) = self.screen;
        (sx as f32 + sw as f32 / 2.0, sy as f32 + TOP * self.scale)
    }

    fn position_ms(&self) -> f32 {
        let mut p = self.pos_base;
        if self.media.playing {
            p += (self.clock - self.pos_clock) * 1000.0;
        }
        if self.media.duration_ms > 0 {
            p = p.min(self.media.duration_ms as f32);
        }
        p.max(0.0)
    }

    fn frac(&self) -> f32 {
        if let Some(f) = self.drag_frac {
            return f;
        }
        if self.media.duration_ms == 0 {
            return 0.0;
        }
        (self.position_ms() / self.media.duration_ms as f32).clamp(0.0, 1.0)
    }

    fn request_open(&mut self) {
        if self.phase != Phase::Collapsed {
            return;
        }
        let s = self.scale;
        let (cx, top) = self.anchor();
        let pw = (PANEL_W * s).round() as i32;
        let ph = (PANEL_H * s).round() as i32;
        let iw = (self.w.x * s).round() as i32 + 8;
        let ih = (self.h.x * s).round() as i32 + 10;
        self.pending = Some(BackdropRequest {
            x: (cx - pw as f32 / 2.0).round() as i32,
            y: top.round() as i32,
            w: pw,
            h: ph,
            hole: (((pw - iw) / 2).max(0), 0, iw, ih),
        });
        self.phase = Phase::Wait;
        self.t_phase = 0.0;
        self.dirty = true;
    }

    fn begin_open(&mut self) {
        self.phase = Phase::Opening;
        self.t_phase = 0.0;
        self.w.tune(0.52, 0.82);
        self.h.tune(0.52, 0.82);
        self.w.set_target(PANEL_W);
        self.h.set_target(PANEL_H);
        self.outside_t = 0.0;
        self.dirty = true;
    }

    /// (panel, panel, pill content) opacity; the panel is glass and contents together
    fn alphas(&self) -> (f32, f32, f32) {
        let t = self.t_phase;
        match self.phase {
            Phase::Collapsed | Phase::Wait => (0.0, 0.0, 1.0),
            Phase::Opening => {
                let g = smoothstep(t / 0.30);
                (g, g, 1.0 - smoothstep(t / 0.10))
            }
            Phase::Open => (1.0, 1.0, 0.0),
            Phase::Closing => {
                let (g0, _, p0) = self.close_from;
                let g = g0 * (1.0 - smoothstep((t - 0.05) / 0.28));
                (g, g, p0 + (1.0 - p0) * smoothstep((t - 0.30) / 0.20))
            }
        }
    }

    // ------------------------------------------------------------------ hit testing

    fn local(&self, p: (f32, f32)) -> (f32, f32) {
        let s = self.scale;
        let (cx, top) = self.anchor();
        ((p.0 - (cx - PANEL_W * s / 2.0)) / s, (p.1 - top) / s)
    }

    fn inside_island(&self, p: (f32, f32), grow: f32) -> bool {
        let (px, py) = self.local(p);
        let w = self.w.x.max(20.0);
        let h = self.h.x.max(10.0);
        let g = grow / self.scale;
        px >= PANEL_W / 2.0 - w / 2.0 - g && px <= PANEL_W / 2.0 + w / 2.0 + g && py >= -g && py <= h + g
    }

    fn hit(&self) -> Hit {
        let p = match self.pointer {
            Some(p) => p,
            None => return Hit::None,
        };
        if !self.inside_island(p, 0.0) {
            return Hit::None;
        }
        match self.phase {
            Phase::Collapsed => Hit::Pill,
            Phase::Open => {
                let (x, y) = self.local(p);
                let d = |c: (f32, f32)| ((x - c.0).powi(2) + (y - c.1).powi(2)).sqrt();
                if d(CLOSE_C) < 16.0 {
                    return Hit::Close;
                }
                if (14.0..46.0).contains(&y) {
                    for (i, (tx, tw)) in self.tabs.iter().enumerate() {
                        if x >= *tx && x <= tx + tw {
                            return Hit::Tab(i);
                        }
                    }
                }
                if d(PLAY_C) < 33.0 {
                    return Hit::Play;
                }
                if d(PREV_C) < 26.0 {
                    return Hit::Prev;
                }
                if d(NEXT_C) < 26.0 {
                    return Hit::Next;
                }
                if x >= BAR_X - 6.0 && x <= BAR_X + BAR_W + 6.0 && (BAR_Y - 13.0..BAR_Y + 13.0).contains(&y) {
                    return Hit::Prog;
                }
                if x >= VOL_X - 8.0 && x <= VOL_X + VOL_W + 8.0 && (VOL_Y - 12.0..VOL_Y + 12.0).contains(&y) {
                    return Hit::Vol;
                }
                Hit::Panel
            }
            _ => Hit::Panel,
        }
    }

    fn drag_progress(&mut self) {
        if let Some(p) = self.pointer {
            let (x, _) = self.local(p);
            self.drag_frac = Some(((x - BAR_X) / BAR_W).clamp(0.0, 1.0));
        }
    }

    fn drag_volume(&mut self) {
        if let Some(p) = self.pointer {
            let (x, _) = self.local(p);
            let v = ((x - VOL_X) / VOL_W).clamp(0.0, 1.0);
            // snap to whole percents so the player is not flooded
            let v = (v * 100.0).round() / 100.0;
            if (v - self.volume).abs() > 0.001 {
                self.volume = v;
                self.cmds.push(Cmd::Volume(v));
            }
        }
    }

    // ------------------------------------------------------------------ animation

    /// Advances the animation; `cursor` is the polled screen position of the mouse. Returns true when the picture changed.
    pub fn tick(&mut self, dt: f32, cursor: Option<(i32, i32)>) -> bool {
        let dt = dt.clamp(0.0, 0.25);
        self.clock += dt;
        self.t_phase += dt;
        let mut changed = self.dirty;
        if let Some((x, y)) = cursor {
            self.pointer = Some((x as f32, y as f32));
        }
        let mut busy = false;

        // hover
        let hit = self.hit();
        let k = 1.0 - (-dt * 18.0).exp();
        let hit_idx = hit.idx();
        for i in 0..HV {
            let t = if hit_idx == Some(i) { 1.0 } else { 0.0 };
            let d = t - self.hv[i];
            if d.abs() > 0.004 {
                self.hv[i] += d * k;
                busy = true;
            } else {
                self.hv[i] = t;
            }
        }

        // pointer light
        let want = match self.pointer {
            Some(p) if self.inside_island(p, 0.0) && self.phase != Phase::Collapsed => {
                let s = self.scale;
                let (cx, top) = self.anchor();
                norm((p.0 - cx, p.1 - (top + self.h.x * s / 2.0)))
            }
            _ => norm((-0.55, -0.83)),
        };
        let kl = 1.0 - (-dt * 9.0).exp();
        let nl = norm((self.light.0 + (want.0 - self.light.0) * kl, self.light.1 + (want.1 - self.light.1) * kl));
        if (nl.0 - self.light.0).abs() + (nl.1 - self.light.1).abs() > 0.002 {
            self.light = nl;
            changed = true;
        }

        // accent follows the cover
        let ka = 1.0 - (-dt * 5.0).exp();
        for i in 0..3 {
            let d = self.accent_to[i] - self.accent[i];
            if d.abs() > 0.5 {
                self.accent[i] += d * ka;
                busy = true;
            } else {
                self.accent[i] = self.accent_to[i];
            }
        }

        for i in 0..4 {
            let lim = if i == 3 { 0.004 } else { 0.5 };
            let d = self.tint_to[i] - self.tint[i];
            if d.abs() > lim {
                self.tint[i] += d * ka;
                busy = true;
            } else {
                self.tint[i] = self.tint_to[i];
            }
        }

        // the pill: what it shows and how it moves
        let pill_visible = matches!(self.phase, Phase::Collapsed | Phase::Wait);
        let pill_hover = self.phase == Phase::Collapsed && hit == Hit::Pill;
        self.pill.set_playing(self.media.playing);
        if self.pill.update(dt, pill_visible, pill_hover) {
            busy = true;
        }

        match self.phase {
            Phase::Collapsed => {
                let pressed = pill_hover && self.down == Some(Hit::Pill);
                let (tw, th) = self.pill.size(pill_hover, pressed);
                if (tw - self.w.target).abs() > 0.01 || (th - self.h.target).abs() > 0.01 {
                    // the feel of the spring depends on what made the pill change its size
                    let (resp, zeta) = if pressed != self.pill_pressed {
                        (0.20, 0.85)
                    } else if pill_hover != self.pill_hover {
                        if pill_hover {
                            (0.30, 0.80)
                        } else {
                            (0.34, 0.86)
                        }
                    } else {
                        (0.42, 0.84)
                    };
                    self.w.tune(resp, zeta);
                    self.h.tune(resp, zeta);
                    self.w.set_target(tw);
                    self.h.set_target(th);
                }
                self.pill_hover = pill_hover;
                self.pill_pressed = pressed;
                if self.pill.animating() {
                    changed = true; // the equalizer moves
                }
            }
            Phase::Wait => {
                busy = true;
                if self.t_phase > 1.5 {
                    self.backdrop_failed();
                }
            }
            Phase::Opening => {
                busy = true;
                if self.w.settled() && self.h.settled() && self.t_phase > 0.45 {
                    self.w.finish();
                    self.h.finish();
                    self.phase = Phase::Open;
                }
            }
            Phase::Open => {
                if self.auto_collapse && self.down.is_none() {
                    let out = match self.pointer {
                        Some(p) => !self.inside_island(p, 16.0 * self.scale),
                        None => true,
                    };
                    if out {
                        self.outside_t += dt;
                        if self.outside_t > 1.2 {
                            self.collapse();
                        }
                    } else {
                        self.outside_t = 0.0;
                    }
                }
                if self.media.playing || self.drag_frac.is_some() {
                    let key = ((self.position_ms() / 250.0) as u64) * 4 + (self.drag_frac.is_some() as u64);
                    if key != self.last_key {
                        self.last_key = key;
                        changed = true;
                    }
                }
            }
            Phase::Closing => {
                busy = true;
                if !self.shrunk && self.t_phase >= 0.12 {
                    self.shrunk = true;
                    let (tw, th) = self.pill.size(false, false);
                    self.w.tune(0.42, 0.9);
                    self.h.tune(0.42, 0.9);
                    self.w.set_target(tw);
                    self.h.set_target(th);
                }
                if self.shrunk && self.w.settled() && self.h.settled() && self.t_phase > 0.55 {
                    self.w.tune(0.38, 0.8);
                    self.h.tune(0.38, 0.8);
                    self.phase = Phase::Collapsed;
                    self.glass = None;
                    self.panel = None;
                    self.cache = None;
                    self.dirty = true;
                }
            }
        }

        if !self.w.settled() || !self.h.settled() {
            busy = true;
        }
        self.w.step(dt);
        self.h.step(dt);

        self.busy = busy;
        if busy {
            changed = true;
        }
        self.dirty = false;
        changed
    }

    /// When the platform has to call `tick` next (milliseconds), None = nothing to animate, sleep.
    pub fn next_tick_ms(&self) -> Option<u32> {
        if self.dirty || self.busy {
            return Some(16);
        }
        match self.phase {
            Phase::Open => Some(if self.media.playing { 200 } else { 300 }),
            Phase::Collapsed if self.pill.animating() => Some(33),
            Phase::Collapsed if self.pill.pending() => Some(60),
            Phase::Collapsed => None,
            _ => Some(16),
        }
    }

    // ------------------------------------------------------------------ drawing

    pub fn render(&mut self) -> Frame {
        use std::hash::{Hash, Hasher};
        let s = self.scale;
        let (cx, top) = self.anchor();
        let wd = self.w.x.max(24.0);
        let hd = self.h.x.max(12.0);
        let (wpx, hpx) = (wd * s, hd * s);
        let m = MARGIN * s;
        // While the panel opens, is open and closes, the window keeps ONE size (Windows reallocates the surface of a
        // layered window every time its size changes, and that is slow). Otherwise it hugs the pill.
        let fixed = matches!(self.phase, Phase::Opening | Phase::Open | Phase::Closing);
        let (fx, fy, fw, fh) = if fixed {
            let fw = ((PANEL_W * 1.08 + 2.0 * MARGIN) * s).ceil() as u32 + 2;
            let fh = ((PANEL_H * 1.08 + 2.0 * MARGIN + 14.0) * s).ceil() as u32 + 2;
            ((cx - fw as f32 / 2.0).floor(), (top - m).floor(), fw, fh)
        } else {
            ((cx - wpx * 0.5 - m).floor(), (top - m).floor(), (wpx + 2.0 * m).ceil() as u32 + 2, (hpx + 2.0 * m + 14.0 * s).ceil() as u32 + 2)
        };
        let ix = cx - wpx * 0.5 - fx;
        let iy = top - fy;

        let (ga, _, pa) = self.alphas();
        let e = smoothstep((hd - PILL_H) / (PANEL_H - PILL_H));
        let r = lerp(hd.min(PILL_H + 4.0) / 2.0, PANEL_R, e).min(wd / 2.0).min(hd / 2.0) * s;

        // an open, motionless panel: everything but the rim light comes from the cache
        let cacheable = self.phase == Phase::Open && self.w.settled() && self.h.settled();
        let key = if cacheable {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (self.content_key(), fw, fh, ix.to_bits(), iy.to_bits()).hash(&mut h);
            h.finish()
        } else {
            0
        };
        // The picture is kept as BGRA (what the window wants). The rim is pure white, so it does not care about the order
        // of the channels and can be drawn on top of it.
        let cached = match &self.cache {
            Some((k, p)) if cacheable && *k == key => Some(p.clone()),
            _ => None,
        };
        let t0 = std::time::Instant::now();
        let mut out = match cached {
            Some(p) => p,
            None => {
                let mut p = self.build(fw, fh, ix, iy, wpx, hpx, r, e, ga, pa);
                let t1 = std::time::Instant::now();
                swap_rb(&mut p);
                self.stats.swap_ms += t1.elapsed().as_secs_f32() * 1000.0;
                self.cache = if cacheable { Some((key, p.clone())) } else { None };
                p
            }
        };
        let t2 = std::time::Instant::now();
        self.stats.build_ms += (t2 - t0).as_secs_f32() * 1000.0;

        let rim = if self.glass.is_some() { ga.max(e * 0.8) } else { e * 0.8 };
        self.draw_rim(&mut out, ix, iy, wpx, hpx, r, rim);
        self.stats.rim_ms += t2.elapsed().as_secs_f32() * 1000.0;
        self.stats.frames += 1;
        self.stats.max_ms = self.stats.max_ms.max(t0.elapsed().as_secs_f32() * 1000.0);
        let bgra = out.take();
        Frame { x: fx as i32, y: fy as i32, w: fw, h: fh, bgra }
    }

    /// Everything that changes the look of the panel itself (not its place or size).
    fn content_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.glass_id, self.cover_id, self.scale.to_bits()).hash(&mut h);
        for v in &self.hv {
            ((v * 60.0) as u8).hash(&mut h);
        }
        self.down.hash(&mut h);
        let m = &self.media;
        (m.title.as_str(), m.artist.as_str(), m.album.as_str(), m.source.as_str(), m.playing, m.active, m.duration_ms).hash(&mut h);
        ((self.position_ms() / 250.0) as u64).hash(&mut h);
        self.drag_frac.map(|f| (f * 1000.0) as i32).hash(&mut h);
        ((self.volume * 200.0) as i32).hash(&mut h);
        for a in self.accent {
            (a as u8).hash(&mut h);
        }
        self.tint_q().hash(&mut h);
        h.finish()
    }

    /// The tint as it counts for the pictures: colour in steps of 6, strength in steps of 2 %, so a slow fade does not
    /// make the glass be drawn again on every frame.
    fn tint_q(&self) -> [i32; 4] {
        let q = |v: f32, st: f32| (v / st).round() as i32;
        [q(self.tint[0], 6.0), q(self.tint[1], 6.0), q(self.tint[2], 6.0), q(self.tint[3], 0.02)]
    }

    /// Glass, tint and colour wash: the material under the contents. It changes only with the grab, the cover and the scale,
    /// so it is kept and the panel starts from a copy of it.
    fn ensure_bg(&mut self) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.glass_id, self.glass.is_some(), self.scale.to_bits(), self.tint_q()).hash(&mut h);
        let key = h.finish();
        if matches!(&self.bg, Some((k, _)) if *k == key) {
            return;
        }
        let s = self.scale;
        let (gw, gh) = ((PANEL_W * s).round() as u32, (PANEL_H * s).round() as u32);
        let mut p = pm(gw, gh);
        let q = self.tint_q();
        let [tr, tg, tb] = [q[0] as f32 * 6.0, q[1] as f32 * 6.0, q[2] as f32 * 6.0];
        let tk = q[3] as f32 * 0.02;
        // the tint layer: a dark base plus a part of the cover colour (as in the old island)
        let col = [(11.0 + tr * tk).clamp(0.0, 255.0) as u8, (11.0 + tg * tk).clamp(0.0, 255.0) as u8, (15.0 + tb * tk).clamp(0.0, 255.0) as u8];
        // glass alpha 55 % -> 167, lighter over bright backdrops, denser over dark ones; no glass: a dense plate
        let tint_a = match &self.glass {
            Some(g) => (167.0 * (0.50 + 0.42 * g.luma)).clamp(70.0, 236.0) as u32,
            None => 234,
        };
        compose_glass(&mut p, self.glass.as_ref().map(|g| &g.pix), [9, 9, 12], col, tint_a);
        // colour wash: two soft glows (top left, bottom right) in the colour of the cover
        if self.glass.is_some() && tk > 0.1 {
            let wc = [tr.clamp(0.0, 255.0) as u8, tg.clamp(0.0, 255.0) as u8, tb.clamp(0.0, 255.0) as u8];
            let k = (tk / 0.30).clamp(0.0, 1.0) * 0.72;
            let (w, h) = (gw as f32, gh as f32);
            glow(&mut p, wc, 0.10 * w, 0.06 * h, 1.05 * w, 1.15 * h, k * 150.0 / 255.0);
            glow(&mut p, wc, 0.92 * w, 1.00 * h, 1.00 * w, 1.00 * h, k * 125.0 / 255.0);
        }
        self.bg = Some((key, p));
    }

    /// The finished panel (glass, tint, all the contents) at full size. It does not depend on the place or the size of
    /// the island: while the island grows or shrinks, this picture is only uncovered through the island shape.
    fn ensure_panel(&mut self) {
        let key = self.content_key();
        if matches!(&self.panel, Some((k, _)) if *k == key) {
            return;
        }
        let t_panel = std::time::Instant::now();
        self.ensure_bg();
        let mut p = match &self.bg {
            Some((_, b)) => b.clone(),
            None => return,
        };
        self.draw_panel(&mut p, 0.0, 0.0);
        // the shine of the glass above the contents: light at the top, a little at the bottom
        shine(&mut p, &[(0.0, 0.204), (0.32, 0.047), (0.6, 0.0), (1.0, 0.063)]);
        self.panel = Some((key, p));
        self.stats.panel_builds += 1;
        self.stats.panel_ms += t_panel.elapsed().as_secs_f32() * 1000.0;
    }

    /// Shadow, body and contents, without the rim light. `po` = opacity of the panel, `pa` = opacity of the pill contents.
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, fw: u32, fh: u32, ix: f32, iy: f32, wpx: f32, hpx: f32, r: f32, e: f32, po: f32, pa: f32) -> Pixmap {
        let s = self.scale;
        let mut out = pm(fw, fh);
        draw_shadow(&mut out, ix, iy, wpx, hpx, r, e, s);
        if po > 0.003 {
            self.ensure_panel();
        }
        let panel = if po > 0.003 { self.panel.as_ref().map(|(_, p)| p) } else { None };
        let (left, top) = match panel {
            Some(p) => ((ix + wpx * 0.5 - p.width() as f32 * 0.5).round() as i32, iy.round() as i32),
            None => (0, 0),
        };
        draw_body(&mut out, panel, left, top, po, [13, 13, 18], ix, iy, wpx, hpx, r);
        if pa > 0.01 {
            self.draw_pill(&mut out, ix, iy, wpx, hpx, r, pa);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rim(&self, out: &mut Pixmap, ix: f32, iy: f32, w: f32, h: f32, r: f32, g: f32) {
        let s = self.scale;
        let (c0, c1) = ((ix + w / 2.0), (iy + h / 2.0));
        let (dx, dy) = self.light;
        let ext = dx.abs() * w / 2.0 + dy.abs() * h / 2.0;
        let (p0, p1) = (Point::from_xy(c0 + dx * ext, c1 + dy * ext), Point::from_xy(c0 - dx * ext, c1 - dy * ext));
        let make = |k: f32| -> Option<Shader<'static>> {
            let a = |v: f32| Color::from_rgba(1.0, 1.0, 1.0, (v * k).clamp(0.0, 1.0)).unwrap_or(Color::WHITE);
            LinearGradient::new(
                p0,
                p1,
                vec![GradientStop::new(0.0, a(0.22 + 0.55 * g)), GradientStop::new(0.5, a(0.04 + 0.07 * g)), GradientStop::new(1.0, a(0.12 + 0.22 * g))],
                SpreadMode::Pad,
                Transform::identity(),
            )
        };
        // soft inner glow: a wide stroke that lies completely inside of the shape
        if g > 0.05 {
            let gi = 3.6 * s * g;
            if let Some(path) = rrect(ix + gi, iy + gi, w - 2.0 * gi, h - 2.0 * gi, (r - gi).max(1.0)) {
                if let Some(sh) = make(0.28) {
                    stroke_shader(out, &path, sh, 2.0 * gi, None);
                }
            }
        }
        let inset = 0.65 * s;
        if let Some(path) = rrect(ix + inset, iy + inset, w - 2.0 * inset, h - 2.0 * inset, (r - inset).max(1.0)) {
            if let Some(sh) = make(1.0) {
                stroke_shader(out, &path, sh, 1.25 * s, None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pill(&mut self, pm: &mut Pixmap, ix: f32, iy: f32, w: f32, h: f32, r: f32, a: f32) {
        let acc = [self.accent[0] as u8, self.accent[1] as u8, self.accent[2] as u8];
        self.pill.draw(pm, &mut self.fonts, self.scale, ix, iy, w, h, r, a, acc, self.cover_small.as_ref());
    }

    fn draw_panel(&mut self, pm: &mut Pixmap, ox: f32, oy: f32) {
        let s = self.scale;
        let hv = self.hv;
        let m = self.media.clone();
        let acc = [self.accent[0] as u8, self.accent[1] as u8, self.accent[2] as u8];
        let pressed = |h: Hit| -> f32 {
            if self.down == Some(h) {
                0.92
            } else {
                1.0
            }
        };
        let (pp, pn, pq) = (pressed(Hit::Prev), pressed(Hit::Next), pressed(Hit::Play));
        let frac = self.frac();
        let pos = if self.drag_frac.is_some() { frac * m.duration_ms as f32 } else { self.position_ms() };
        let vol = self.volume;
        let x = |v: f32| ox + v * s;
        let y = |v: f32| oy + v * s;

        // ---- tabs
        for (i, name) in TABS.iter().enumerate() {
            let (tx, tw) = self.tabs[i];
            let active = i == 0;
            let h = hv[7 + i];
            if let Some(p) = rrect(x(tx), y(16.0), tw * s, 28.0 * s, 14.0 * s) {
                if active {
                    fill(pm, &p, white(0.92), None);
                } else if h > 0.01 {
                    fill(pm, &p, white(0.10 * h), None);
                }
            }
            let col = if active { [22, 22, 28, 255] } else { white(0.60 + 0.30 * h) };
            self.fonts.draw_center(pm, name, x(tx + tw / 2.0), y(34.6), 13.0 * s, col, true);
        }
        // close
        circle(pm, x(CLOSE_C.0), y(CLOSE_C.1), 13.0 * s, white(0.10 + 0.12 * hv[1]));
        icon_close(pm, x(CLOSE_C.0), y(CLOSE_C.1), 9.0 * s, white(0.75 + 0.2 * hv[1]));

        // ---- cover
        let (cx0, cy0, cs) = (x(80.0), y(88.0), 176.0 * s);
        if let Some(path) = rrect(cx0, cy0, cs, cs, 34.0 * s) {
            // soft shadow under the cover
            if let Some(sp) = rrect(cx0 + 2.0 * s, cy0 + 8.0 * s, cs - 4.0 * s, cs - 4.0 * s, 32.0 * s) {
                fill(pm, &sp, [0, 0, 0, 38], None);
            }
            match &self.cover_big {
                Some(p) => {
                    let sh = Pattern::new(p.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, 1.0, Transform::from_translate(cx0, cy0));
                    fill_shader(pm, &path, sh, None);
                }
                None => {
                    let a = Color::from_rgba8(74, 80, 104, 255);
                    let b = Color::from_rgba8(34, 36, 50, 255);
                    if let Some(sh) = LinearGradient::new(Point::from_xy(cx0, cy0), Point::from_xy(cx0 + cs, cy0 + cs), vec![GradientStop::new(0.0, a), GradientStop::new(1.0, b)], SpreadMode::Pad, Transform::identity()) {
                        fill_shader(pm, &path, sh, None);
                    }
                    icon_note(pm, cx0 + cs / 2.0, cy0 + cs / 2.0, 78.0 * s, white(0.55));
                }
            }
            stroke(pm, &path, white(0.10), 1.0 * s, false, None);
        }

        // ---- title / artist under the cover
        let (title, artist) = if m.active {
            (if m.title.is_empty() { "Без названия".to_string() } else { m.title.clone() }, m.artist.clone())
        } else {
            ("Ничего не играет".to_string(), "Запусти музыку в любом плеере".to_string())
        };
        let t = self.fonts.fit(&title, 17.0 * s, true, 286.0 * s);
        self.fonts.draw_center(pm, &t, x(168.0), y(294.0), 17.0 * s, white(if m.active { 0.96 } else { 0.7 }), true);
        let a = self.fonts.fit(&artist, 13.5 * s, false, 286.0 * s);
        self.fonts.draw_center(pm, &a, x(168.0), y(315.0), 13.5 * s, white(0.58), false);

        // ---- progress
        {
            let th = (6.0 + 2.0 * hv[5]) * s;
            let (bx, by, bw) = (x(BAR_X), y(BAR_Y), BAR_W * s);
            if let Some(p) = rrect(bx, by - th / 2.0, bw, th, th / 2.0) {
                fill(pm, &p, white(0.18), None);
            }
            let fw = bw * frac;
            if fw > 0.5 {
                if let Some(p) = rrect(bx, by - th / 2.0, fw.max(th), th, th / 2.0) {
                    fill(pm, &p, white(0.92), None);
                }
            }
            if hv[5] > 0.02 && m.active {
                circle(pm, bx + fw, by, 5.5 * s * hv[5], WHITE);
            }
            let left = fmt_time(pos);
            let right = if m.duration_ms > 0 { format!("-{}", fmt_time(m.duration_ms as f32 - pos)) } else { "-0:00".to_string() };
            self.fonts.draw(pm, &left, bx, y(366.5), 11.5 * s, white(0.55), false);
            self.fonts.draw_right(pm, &right, bx + bw, y(366.5), 11.5 * s, white(0.55), false);
        }

        // ---- controls
        icon_skip(pm, x(PREV_C.0), y(PREV_C.1), (25.0 + 3.0 * hv[2]) * s * pp, -1.0, white(0.82 + 0.18 * hv[2]));
        icon_skip(pm, x(NEXT_C.0), y(NEXT_C.1), (25.0 + 3.0 * hv[4]) * s * pn, 1.0, white(0.82 + 0.18 * hv[4]));
        let pr = 31.0 * s * (1.0 + 0.04 * hv[3]) * pq;
        circle(pm, x(PLAY_C.0), y(PLAY_C.1), pr, white(0.95));
        if m.playing {
            icon_pause(pm, x(PLAY_C.0), y(PLAY_C.1), 26.0 * s * pq, [24, 24, 30, 255]);
        } else {
            icon_play(pm, x(PLAY_C.0) + 1.5 * s, y(PLAY_C.1), 28.0 * s * pq, [24, 24, 30, 255]);
        }

        // ---- volume
        {
            icon_speaker(pm, x(38.0), y(VOL_Y), 17.0 * s, vol, white(0.75));
            let th = (6.0 + 1.5 * hv[6]) * s;
            let (vx, vy, vw) = (x(VOL_X), y(VOL_Y), VOL_W * s);
            if let Some(p) = rrect(vx, vy - th / 2.0, vw, th, th / 2.0) {
                fill(pm, &p, white(0.18), None);
            }
            let fw = vw * vol;
            if fw > 0.5 {
                if let Some(p) = rrect(vx, vy - th / 2.0, fw.max(th), th, th / 2.0) {
                    fill(pm, &p, white(0.88), None);
                }
            }
            if hv[6] > 0.02 {
                circle(pm, vx + fw, vy, 5.5 * s * hv[6], WHITE);
            }
            let pct = format!("{}%", (vol * 100.0).round() as i32);
            self.fonts.draw_right(pm, &pct, x(311.0), y(VOL_Y + 4.5), 12.0 * s, white(0.62), false);
        }

        // ---- right card
        if let Some(p) = rrect(x(330.0), y(62.0), 303.0 * s, 436.0 * s, 28.0 * s) {
            fill(pm, &p, [0, 0, 0, 56], None);
            stroke(pm, &p, white(0.12), 1.0 * s, false, None);
        }
        let (cl, cw) = (354.0f32, 256.0f32);
        if m.active {
            let lab = theme::mix3(acc, [255, 255, 255], 0.55);
            self.fonts.draw(pm, "СЕЙЧАС ИГРАЕТ", x(cl), y(98.0), 11.0 * s, [lab[0], lab[1], lab[2], 235], true);
            let lines = self.fonts.wrap(&title, 22.0 * s, true, cw * s, 3);
            let mut by = 134.0;
            for l in &lines {
                self.fonts.draw(pm, l, x(cl), y(by), 22.0 * s, white(0.97), true);
                by += 28.0;
            }
            by += 4.0;
            if !m.artist.is_empty() {
                let a = self.fonts.fit(&m.artist, 15.0 * s, false, cw * s);
                self.fonts.draw(pm, &a, x(cl), y(by), 15.0 * s, white(0.78), false);
                by += 24.0;
            }
            if !m.album.is_empty() {
                let a = self.fonts.fit(&m.album, 13.0 * s, false, cw * s);
                self.fonts.draw(pm, &a, x(cl), y(by), 13.0 * s, white(0.66), false);
                by += 22.0;
            }
            if !m.source.is_empty() {
                let a = self.fonts.fit(&m.source, 12.0 * s, false, cw * s);
                self.fonts.draw(pm, &a, x(cl), y(by), 12.0 * s, white(0.52), false);
            }
            let note = self.fonts.wrap("Текст песен появится здесь в одном из следующих обновлений.", 12.5 * s, false, cw * s, 3);
            let mut ny = 450.0;
            for l in &note {
                self.fonts.draw(pm, l, x(cl), y(ny), 12.5 * s, white(0.52), false);
                ny += 18.0;
            }
        } else {
            let lines = self.fonts.wrap("Включи песню — текст появится здесь", 15.5 * s, false, 230.0 * s, 3);
            let mut by = 280.0 - (lines.len() as f32 - 1.0) * 11.0;
            for l in &lines {
                self.fonts.draw_center(pm, l, x(481.5), y(by), 15.5 * s, white(0.45), false);
                by += 22.0;
            }
        }
    }
}
