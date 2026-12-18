//! The lyrics card of the music tab: asking for the text of the playing song, the lines that glide and light up in time with
//! the music, the message when there is no text. Moves like the old island: the current line is white and big, the ones
//! around it fade, the text scrolls so that the current line stays at 40 % of the height; the mouse wheel scrolls it by hand
//! (it returns to the song after 3.5 s); the top and the bottom of the card fade out.

use crate::draw::{blur_alpha, fill, rrect, stroke};
use crate::lyrics::{LyrRequest, LyrResult, LyrState};
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

/// The card in DIP.
pub const CARD_W: f32 = 304.0;
pub const CARD_H: f32 = 436.0;
const VIEW_H: f32 = CARD_H - 2.0;
const HOST_X: f32 = 22.0;
const HOST_W: f32 = 264.0;
const SYNC_PX: f32 = 18.5;
const PLAIN_PX: f32 = 14.5;
const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

fn white(a: f32) -> [u8; 4] {
    [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8]
}

/// One line of the text drawn once (and its soft shadow when it is needed).
struct Img {
    scale: u32,
    pad: f32,
    text: Pixmap,
    shadow: Option<Pixmap>,
}

struct Line {
    rows: Vec<String>,
    px: f32,
    bold: bool,
    top: f32,
    h: f32,
    op: Tween,
    sc: Tween,
    /// the current line and its neighbours get a soft shadow, so that the white text stays clear on a light glass
    near: bool,
    img: Option<Img>,
}

pub struct LyrView {
    // the lookup
    req_key: String,
    pend_key: String,
    pend_at: Option<Instant>,
    gap_at: Option<Instant>,
    err_at: Option<Instant>,
    cache: HashMap<String, (LyrResult, Instant)>,
    // what is shown
    lines: Vec<Line>,
    synced: bool,
    times: Vec<f32>,
    idx: i32,
    text_h: f32,
    msg: String,
    scroll: Tween,
    host_a: Tween,
    empty_a: Tween,
    user_until: Option<Instant>,
    last_pos: f32,
    /// the card has just appeared: nothing to wait for, a missing track is shown at once
    fresh: bool,
    dirty: bool,
}

impl Default for LyrView {
    fn default() -> Self {
        LyrView::new()
    }
}

impl LyrView {
    pub fn new() -> LyrView {
        LyrView {
            req_key: String::new(),
            pend_key: String::new(),
            pend_at: None,
            gap_at: None,
            err_at: None,
            cache: HashMap::new(),
            lines: Vec::new(),
            synced: false,
            times: Vec::new(),
            idx: -2,
            text_h: 0.0,
            msg: "Текст песни появится здесь".to_string(),
            scroll: Tween::new(0.0),
            host_a: Tween::new(0.0),
            empty_a: Tween::new(1.0),
            user_until: None,
            last_pos: 0.0,
            fresh: true,
            dirty: true,
        }
    }

    /// There is text on the card (the wheel scrolls it).
    pub fn has_text(&self) -> bool {
        !self.lines.is_empty()
    }

    /// The text is synchronised and shown: the interface has to look at the clock often.
    pub fn follows(&self) -> bool {
        self.synced && !self.lines.is_empty()
    }

    /// The card has to be drawn again (and the flag is cleared).
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn busy(&self) -> bool {
        self.scroll.active() || self.host_a.active() || self.empty_a.active() || self.lines.iter().any(|l| l.op.active() || l.sc.active())
    }

    // ------------------------------------------------------------------ what the card says

    fn show(&mut self, msg: &str) {
        self.msg = msg.to_string();
        self.empty_a.go(1.0, 0.24, Ease::Linear);
        self.host_a.go(0.0, 0.16, Ease::Linear);
        self.dirty = true;
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.times.clear();
        self.idx = -2;
        self.synced = false;
        self.text_h = 0.0;
        self.user_until = None;
        self.dirty = true;
    }

    /// Shows a finished lookup (fresh from the thread or from the cache).
    fn apply(&mut self, fonts: &mut Fonts, res: &LyrResult) {
        match res.state {
            LyrState::Ok => self.build(fonts, res),
            LyrState::Err => {
                self.err_at = Some(Instant::now());
                self.show("Не удалось загрузить текст. Проверь интернет");
            }
            LyrState::None => self.show("Для этой песни текста не нашлось"),
        }
    }

    fn build(&mut self, fonts: &mut Fonts, res: &LyrResult) {
        self.clear();
        self.synced = res.synced;
        if res.synced {
            self.times = res.times.clone();
        }
        let mut top = 0.0;
        for t in &res.texts {
            let blank = t.trim().is_empty();
            let (px, bold, margin) = if res.synced { (SYNC_PX, true, 16.0) } else { (PLAIN_PX, false, if blank { 12.0 } else { 6.0 }) };
            let rows = if blank { Vec::new() } else { fonts.wrap(t, px, bold, HOST_W, 12) };
            // an empty line is as high as a line of text
            let h = rows.len().max(1) as f32 * px * LINE;
            self.lines.push(Line {
                rows,
                px,
                bold,
                top,
                h,
                op: Tween::new(if res.synced { 0.42 } else { 0.95 }),
                sc: Tween::new(if res.synced { 0.9 } else { 1.0 }),
                near: false,
                img: None,
            });
            top += h + margin;
        }
        self.text_h = self.lines.last().map(|l| l.top + l.h).unwrap_or(0.0);
        self.scroll.set(if res.synced { VIEW_H * 0.4 } else { 24.0 });
        self.host_a.set(0.0);
        self.host_a.go(1.0, 0.34, Ease::Linear);
        self.empty_a.go(0.0, 0.20, Ease::Linear);
        self.dirty = true;
        if res.synced {
            self.follow(self.last_pos);
        }
    }

    // ------------------------------------------------------------------ asking for the text

    /// Called often while the Music tab is open. Returns the question for the internet thread when one is needed.
    /// `want` = the text is switched on and the tab is visible, `track` = (artist, title, length in seconds).
    pub fn sync(&mut self, fonts: &mut Fonts, want: bool, track: Option<(&str, &str, f32)>) -> Option<LyrRequest> {
        if !want {
            return None;
        }
        let now = Instant::now();
        let (artist, title, len) = match track {
            Some((a, t, l)) if !t.is_empty() => (a, t, l),
            _ => {
                // a short gap (the player flaps between tracks) keeps the text on screen
                let g = *self.gap_at.get_or_insert(now);
                if (self.fresh || now - g > Duration::from_secs(3)) && self.req_key != "#none" {
                    self.req_key = "#none".to_string();
                    self.clear();
                    self.show("Включи песню — текст появится здесь");
                }
                self.fresh = false;
                return None;
            }
        };
        self.gap_at = None;
        self.fresh = false;
        let key = format!("{}|{}", artist, title).to_lowercase();
        if key == self.req_key {
            // a failed lookup is tried again after a while
            match self.err_at {
                Some(e) if now - e > Duration::from_secs(15) => self.err_at = None,
                _ => return None,
            }
        } else {
            // a new track: wait a moment until the player has published the real length of the track (it makes the match exact)
            let cached = self.cache.contains_key(&key);
            if key != self.pend_key {
                self.pend_key = key.clone();
                self.pend_at = Some(now);
                if !cached {
                    self.clear();
                    self.show("Ищу текст…");
                }
            }
            if !cached {
                let waited = now - self.pend_at.unwrap_or(now);
                if waited < Duration::from_millis(700) {
                    return None;
                }
                if len < 1.0 && waited < Duration::from_secs(2) {
                    return None;
                }
            }
        }
        self.req_key = key.clone();
        self.clear();
        if let Some((res, at)) = self.cache.get(&key).cloned() {
            if res.state == LyrState::Ok || now - at < Duration::from_secs(600) {
                self.apply(fonts, &res);
                return None;
            }
        }
        self.show("Ищу текст…");
        Some(LyrRequest { key, title: title.to_string(), artist: artist.to_string(), dur: len })
    }

    /// The answer of the internet thread.
    pub fn receive(&mut self, fonts: &mut Fonts, res: LyrResult) {
        if res.key != self.req_key {
            return;
        }
        if res.state != LyrState::Err {
            if self.cache.len() > 30 {
                self.cache.clear();
            }
            self.cache.insert(res.key.clone(), (res.clone(), Instant::now()));
        }
        self.apply(fonts, &res);
    }

    // ------------------------------------------------------------------ time

    /// The index of the line that is sung at `pos` seconds (-1 = before the first one).
    fn line_at(&self, pos: f32) -> i32 {
        let p = pos + 0.3;
        self.times.partition_point(|t| *t <= p) as i32 - 1
    }

    fn follow(&mut self, pos: f32) {
        let idx = self.line_at(pos);
        self.activate(idx);
    }

    fn scroll_to(&mut self, instant: bool) {
        if self.lines.is_empty() {
            return;
        }
        let r = self.idx.clamp(0, self.lines.len() as i32 - 1) as usize;
        let l = &self.lines[r];
        let ty = VIEW_H * 0.4 - (l.top + l.h / 2.0);
        if instant {
            self.scroll.set(ty);
        } else {
            self.scroll.go(ty, 0.62, Ease::CubicOut);
        }
        self.dirty = true;
    }

    /// `new` is the line that is sung now: the lines around it light up, the others fade, the text scrolls.
    fn activate(&mut self, new: i32) {
        let old = self.idx;
        self.idx = new;
        let n = self.lines.len() as i32;
        if n == 0 {
            return;
        }
        let (lo, hi) = if old == -2 {
            (0, n - 1)
        } else {
            let o = if old < 0 { new } else { old };
            ((o.min(new) - 3).max(0), (o.max(new) + 3).min(n - 1))
        };
        for i in lo..=hi {
            let d = if new < 0 { 9 } else { (i - new).abs() };
            let op = match d {
                0 => 1.0,
                1 => 0.72,
                2 => 0.55,
                _ => 0.42,
            };
            let sc = if d == 0 { 1.0 } else { 0.9 };
            let l = &mut self.lines[i as usize];
            l.near = d <= 2;
            if old == -2 {
                l.op.set(op);
                l.sc.set(sc);
            } else {
                l.op.go(op, 0.32, Ease::CubicOut);
                l.sc.go(sc, 0.36, Ease::CubicOut);
            }
        }
        if self.user_until.map(|u| Instant::now() >= u).unwrap_or(true) {
            self.scroll_to(old == -2);
        }
        self.dirty = true;
    }

    /// Moves the animations; `pos` = where the song is (seconds), `active` = the text is switched on and on screen.
    /// Returns true while something moves.
    pub fn tick(&mut self, dt: f32, pos: f32, active: bool) -> bool {
        self.last_pos = pos;
        if active && self.synced && !self.lines.is_empty() {
            let idx = self.line_at(pos);
            if idx != self.idx {
                self.activate(idx);
            } else if let Some(u) = self.user_until {
                if Instant::now() >= u {
                    self.user_until = None;
                    self.scroll_to(false);
                }
            }
        }
        let mut moved = false;
        let mut step = |t: &mut Tween| {
            let was = t.active();
            t.step(dt);
            moved |= was;
        };
        step(&mut self.scroll);
        step(&mut self.host_a);
        step(&mut self.empty_a);
        for l in self.lines.iter_mut() {
            step(&mut l.op);
            step(&mut l.sc);
        }
        if moved {
            self.dirty = true;
        }
        self.busy()
    }

    /// The Music tab appears: put the lines exactly where the song is NOW (no jump from the old state).
    pub fn resume(&mut self, pos: f32) {
        self.last_pos = pos;
        self.fresh = true;
        if self.lines.is_empty() {
            return;
        }
        self.user_until = None;
        if self.synced {
            self.idx = -2;
            self.follow(pos);
        }
        self.dirty = true;
    }

    /// The mouse wheel scrolls the text by hand; after 3.5 s it goes back to the song.
    pub fn wheel(&mut self, notches: f32) {
        if self.lines.is_empty() {
            return;
        }
        let cur = self.scroll.v;
        let mut ny = cur + notches * 52.0;
        if !self.synced {
            // plain text: the limit is the real height of the text, so it can always be read to the very end
            let min_y = (24.0f32).min(VIEW_H - self.text_h - 24.0);
            ny = ny.clamp(min_y, 24.0);
        }
        self.scroll.set(cur);
        self.scroll.go(ny, 0.2, Ease::CubicOut);
        self.user_until = Some(Instant::now() + Duration::from_millis(3500));
        self.dirty = true;
    }

    // ------------------------------------------------------------------ drawing

    /// The card at scale `s`: the see-through plate with its border, the message or the lines.
    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let (w, h) = ((CARD_W * s).round().max(1.0) as u32, (CARD_H * s).round().max(1.0) as u32);
        let mut card = Pixmap::new(w, h).expect("card");
        if let Some(p) = rrect(0.0, 0.0, CARD_W * s, CARD_H * s, 26.0 * s) {
            fill(&mut card, &p, white(0.0627), None);
        }
        if let Some(p) = rrect(0.5 * s, 0.5 * s, (CARD_W - 1.0) * s, (CARD_H - 1.0) * s, 25.5 * s) {
            stroke(&mut card, &p, white(0.086), 1.0 * s, false, None);
        }
        if self.empty_a.v > 0.004 {
            self.draw_empty(&mut card, fonts, s);
        }
        if self.host_a.v > 0.004 && !self.lines.is_empty() {
            let (iw, ih) = (((CARD_W - 2.0) * s).round().max(1.0) as u32, ((CARD_H - 2.0) * s).round().max(1.0) as u32);
            let mut lp = Pixmap::new(iw, ih).expect("lines");
            self.draw_lines(&mut lp, fonts, s);
            fade_edges(&mut lp);
            let paint = PixmapPaint { opacity: self.host_a.v.clamp(0.0, 1.0), ..PixmapPaint::default() };
            card.draw_pixmap(s.round() as i32, s.round() as i32, lp.as_ref(), &paint, Transform::identity(), None);
        }
        card
    }

    fn draw_empty(&self, card: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        let a = self.empty_a.v.clamp(0.0, 1.0);
        let lines = fonts.wrap(&self.msg, 12.5 * s, false, 220.0 * s, 3);
        let h_stack = 44.0 * LINE + 8.0 + lines.len() as f32 * 12.5 * LINE;
        let top = CARD_H / 2.0 - h_stack / 2.0;
        let cx = CARD_W / 2.0;
        fonts.draw_center(card, "♪", cx * s, (top + ASC * 44.0) * s, 44.0 * s, white(0.19 * a), false);
        let mut ty = top + 44.0 * LINE + 8.0;
        for l in &lines {
            fonts.draw_center(card, l, cx * s, (ty + ASC * 12.5) * s, 12.5 * s, white(0.5 * a), false);
            ty += 12.5 * LINE;
        }
    }

    fn draw_lines(&mut self, lp: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        let scroll = self.scroll.v;
        for ln in self.lines.iter_mut() {
            let top = ln.top + scroll;
            let bottom = top + ln.h;
            if bottom < -30.0 || top > VIEW_H + 30.0 {
                if bottom < -600.0 || top > VIEW_H + 600.0 {
                    ln.img = None;
                }
                continue;
            }
            let op = ln.op.v.clamp(0.0, 1.0);
            if ln.rows.is_empty() || op < 0.004 {
                continue;
            }
            if !matches!(&ln.img, Some(i) if i.scale == s.to_bits()) {
                ln.img = Some(render_line(fonts, ln, s));
            }
            let sc = ln.sc.v;
            let img = ln.img.as_mut().expect("line image");
            // the line grows around the left end of its middle
            let (ox, oy) = (HOST_X * s, (top + ln.h / 2.0) * s);
            let (px0, py0) = (img.pad, img.pad + ln.h * s / 2.0);
            let (mut tx, mut ty) = (ox - sc * px0, oy - sc * py0);
            if (sc - 1.0).abs() < 0.001 {
                // a line of full size lands on whole pixels: crisp letters
                tx = tx.round();
                ty = ty.round();
            }
            let paint = |o: f32| PixmapPaint { opacity: o, quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
            if ln.near {
                if img.shadow.is_none() {
                    img.shadow = Some(shadow_of(&img.text, s));
                }
                if let Some(sh) = &img.shadow {
                    // a soft shadow, 1 px down, 40 %
                    lp.draw_pixmap(0, 0, sh.as_ref(), &paint(op * 0.4), Transform::from_row(sc, 0.0, 0.0, sc, tx, ty + s), None);
                }
            }
            lp.draw_pixmap(0, 0, img.text.as_ref(), &paint(op), Transform::from_row(sc, 0.0, 0.0, sc, tx, ty), None);
        }
    }
}

fn render_line(fonts: &mut Fonts, ln: &Line, s: f32) -> Img {
    let pad = (9.0 * s).ceil();
    let w = (HOST_W * s + 2.0 * pad).ceil().max(1.0) as u32;
    let h = (ln.h * s + 2.0 * pad).ceil().max(1.0) as u32;
    let mut p = Pixmap::new(w, h).expect("line");
    for (k, row) in ln.rows.iter().enumerate() {
        let base = pad + (ASC * ln.px + k as f32 * ln.px * LINE) * s;
        fonts.draw(&mut p, row, pad, base, ln.px * s, [255, 255, 255, 255], ln.bold);
    }
    Img { scale: s.to_bits(), pad, text: p, shadow: None }
}

fn shadow_of(text: &Pixmap, s: f32) -> Pixmap {
    let mut p = text.clone();
    blur_alpha(&mut p, (2.3 * s).round().max(1.0) as usize);
    p
}

/// The top and the bottom of the text fade out (the opacity mask of the old card: 0 -> 1 over the first 17 %, 1 -> 0 over the last 17 %).
fn fade_edges(p: &mut Pixmap) {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let data = p.data_mut();
    for y in 0..h {
        let f = (y as f32 + 0.5) / h as f32;
        let k = if f < 0.17 {
            f / 0.17
        } else if f > 0.83 {
            (1.0 - f) / 0.17
        } else {
            continue;
        };
        let k = (k.clamp(0.0, 1.0) * 256.0) as u32;
        for px in data[y * w * 4..(y + 1) * w * 4].iter_mut() {
            *px = ((*px as u32 * k) >> 8) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res(synced: bool, n: usize) -> LyrResult {
        LyrResult { key: "k".into(), state: LyrState::Ok, synced, times: (0..n).map(|i| i as f32 * 5.0).collect(), texts: (0..n).map(|i| format!("Line number {}", i)).collect() }
    }

    #[test]
    fn follows_the_song() {
        let mut v = LyrView::new();
        v.last_pos = 0.0;
        v.line_at(0.0);
        v.times = vec![5.0, 10.0, 20.0];
        assert_eq!(v.line_at(0.0), -1);
        assert_eq!(v.line_at(4.8), 0); // 0.3 s ahead
        assert_eq!(v.line_at(12.0), 1);
        assert_eq!(v.line_at(99.0), 2);
    }

    #[test]
    fn asks_once_per_track_and_waits_for_the_length() {
        let Some(mut fonts) = crate::text::Fonts::system().or_else(test_fonts) else { return };
        let mut v = LyrView::new();
        // no track for a moment: nothing happens
        assert!(v.sync(&mut fonts, true, None).is_none());
        // a new track: the first look only starts the wait
        assert!(v.sync(&mut fonts, true, Some(("A", "T", 200.0))).is_none());
        assert_eq!(v.msg, "Ищу текст…");
        v.pend_at = Some(Instant::now() - Duration::from_millis(800));
        let r = v.sync(&mut fonts, true, Some(("A", "T", 200.0))).expect("a question");
        assert_eq!(r.key, "a|t");
        // the same track again: no new question
        assert!(v.sync(&mut fonts, true, Some(("A", "T", 200.0))).is_none());
        // the answer for another key is ignored
        let mut other = res(true, 3);
        other.key = "x".into();
        v.receive(&mut fonts, other);
        assert!(!v.has_text());
        let mut mine = res(true, 3);
        mine.key = "a|t".into();
        v.receive(&mut fonts, mine);
        assert!(v.has_text() && v.follows());
    }

    #[test]
    fn an_old_text_goes_when_the_panel_opens_without_a_track() {
        let Some(mut fonts) = test_fonts() else { return };
        let mut v = LyrView::new();
        v.req_key = "k".into();
        v.receive(&mut fonts, res(true, 5));
        assert!(v.has_text());
        // the panel is opened again, nothing plays: the old text must not stay
        v.resume(0.0);
        assert!(v.sync(&mut fonts, true, None).is_none());
        assert!(!v.has_text());
        assert_eq!(v.msg, "Включи песню — текст появится здесь");
    }

    fn test_fonts() -> Option<crate::text::Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        crate::text::Fonts::from_data(vec![data.clone()], vec![data])
    }

    #[test]
    fn draws_a_card() {
        let Some(mut fonts) = test_fonts() else { return };
        let mut v = LyrView::new();
        v.req_key = "k".into();
        v.receive(&mut fonts, res(true, 30));
        v.tick(0.5, 12.0, true);
        for _ in 0..60 {
            v.tick(0.02, 12.0, true);
        }
        let p = v.draw(&mut fonts, 1.0);
        assert_eq!((p.width(), p.height()), (304, 436));
        // something bright was drawn in the middle
        let mid = &p.data()[(218 * 304 * 4)..(219 * 304 * 4)];
        assert!(mid.chunks_exact(4).any(|px| px[3] > 150));
    }
}
