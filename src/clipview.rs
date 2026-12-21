//! The "Буфер" tab: what was copied lately (a list of cards, the newest first), the pinned texts (a star on the right of a
//! card keeps a text at the top and in the file), a search box and the "Очистить" button.
//!
//! Platform independent. The Windows layer watches the clipboard and tells the view about every new text (`record`), writes
//! the text of a clicked card to the clipboard (`ClipEvent::Clip`) and keeps the pinned texts in a file (`pins_text` /
//! `load_pins`). The layout, the colours and the animations come from the PowerShell island (the `mClip` grid of
//! `Island.xaml`, `New-ClipRow`, `Build-Clip`, `Clip-Pin`).

use crate::draw::*;
use crate::field::{Field, FieldOut, Key, Mods, BOX_H};
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::widgets::*;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

// ---- layout (DIP, from the top left corner of the section) ----
const LABEL_H: f32 = 10.5 * LINE;
const TOP: f32 = LABEL_H + 8.0;
/// the list: under the search row (with 10 below it) down to the end of the section
const LIST_Y: f32 = TOP + BOX_H + 10.0;
const LIST_H: f32 = H - LIST_Y;
/// a card: padding 8 + a line of 12 + padding 8
const CARD_H: f32 = 16.0 + 12.0 * LINE;
/// a row is a card and 5 under it
const STEP: f32 = CARD_H + 5.0;
/// the card leaves 34 on the right for the star
const CARD_W: f32 = W - 34.0;
/// the star button, from the top of its row
const STAR: Rect4 = (W - 4.0 - 26.0, 3.0, 26.0, 26.0);
const WHEEL_STEP: f32 = 48.0;

pub const MAX_HISTORY: usize = 40;
pub const MAX_PINS: usize = 20;
const MAX_ROWS: usize = 60;
/// a longer text is cut (in characters)
pub const MAX_TEXT: usize = 20_000;
const PREVIEW: usize = 170;

const GOLD: [u8; 4] = [255, 214, 10, 255];
const STAR_OFF: [u8; 4] = [255, 255, 255, 153];
const CARD_BASE: [f32; 4] = [255.0, 255.0, 255.0, 18.0];
const CARD_PIN: [f32; 4] = [255.0, 214.0, 10.0, 38.0];
const CARD_OK: [f32; 4] = [48.0, 209.0, 88.0, 120.0];
/// the outline of the star (a 24 x 24 icon)
const STAR_PTS: [(f32, f32); 10] = [(12.0, 2.0), (15.09, 8.26), (22.0, 9.27), (17.0, 14.14), (18.18, 21.02), (12.0, 17.77), (5.82, 21.02), (7.0, 14.14), (2.0, 9.27), (8.91, 8.26)];

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// What the pointer is over in this tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClipHit {
    /// the search box
    Field,
    Clear,
    /// a card of the list (an index into the rows that are shown)
    Row(usize),
    Star(usize),
}

/// What the view asks the owner to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipEvent {
    /// put this text on the clipboard
    Clip(String),
    /// the pinned texts changed: write the file
    SavePins,
    /// Esc in an empty search box: let go of the keyboard
    Release,
}

struct Row {
    text: String,
    /// one line: the white space squeezed, cut at 170 characters
    shown: String,
    pinned: bool,
    card: Btn,
    star: Btn,
    /// 0 = the colour of the card, 1 = the green flash "copied"
    ok: Tween,
    /// seconds the flash stays green before it fades
    hold: f32,
    alpha: Tween,
    dy: Tween,
}

impl Row {
    fn new(text: &str, pinned: bool) -> Row {
        Row { text: text.to_string(), shown: preview(text), pinned, card: Btn::new(), star: Btn::new(), ok: Tween::new(0.0), hold: 0.0, alpha: Tween::new(1.0), dy: Tween::new(0.0) }
    }

    /// The row fades in and rises (`Pop-In`): one after another.
    fn pop(&mut self, i: usize) {
        let delay = (0.034 * i as f32).min(0.42);
        self.alpha.set(0.0);
        self.alpha.go_after(1.0, 0.32, delay, Ease::Linear);
        self.dy.set(7.0);
        self.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
    }

    fn colour(&self) -> [u8; 4] {
        let base = if self.pinned { CARD_PIN } else { CARD_BASE };
        let k = self.ok.v.clamp(0.0, 1.0);
        let mut c = [0u8; 4];
        for i in 0..4 {
            c[i] = (base[i] + (CARD_OK[i] - base[i]) * k).round().clamp(0.0, 255.0) as u8;
        }
        c
    }
}

/// The white space squeezed into single spaces, cut at 170 characters with an ellipsis.
pub fn preview(s: &str) -> String {
    let mut out = String::new();
    let mut n = 0;
    let mut space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            if n >= PREVIEW {
                out.push('…');
                return out;
            }
            out.push(' ');
            n += 1;
            space = false;
        }
        if n >= PREVIEW {
            out.push('…');
            return out;
        }
        out.push(c);
        n += 1;
    }
    out
}

pub struct ClipView {
    /// what was copied, the newest first (not kept in a file)
    history: Vec<String>,
    /// the pinned texts, the newest pin first (kept in a file)
    pins: Vec<String>,
    /// the text that was on the clipboard last
    last: String,
    /// the text that the view put on the clipboard itself: it does not move in the history
    own: Option<String>,
    rows: Vec<Row>,
    /// changes whenever the list of rows is made again
    rev: u64,
    input: Field,
    /// what was in the box when the rows were made
    last_q: String,
    focus: bool,
    scroll: f32,
    clear: Btn,
    clear_w: f32,
    /// "Очистить" was clicked: after this many seconds the history is forgotten and the list pops in again
    clear_at: Option<f32>,
    out: Vec<ClipEvent>,
}

impl ClipView {
    pub fn new(fonts: &mut Fonts) -> ClipView {
        let clear_w = fonts.measure("Очистить", 11.5, true) + 28.0;
        ClipView {
            history: Vec::new(),
            pins: Vec::new(),
            last: String::new(),
            own: None,
            rows: Vec::new(),
            rev: 0,
            input: Field::new(160),
            last_q: String::new(),
            focus: false,
            scroll: 0.0,
            clear: Btn::new(),
            clear_w,
            clear_at: None,
            out: Vec::new(),
        }
    }

    fn field_rect(&self) -> Rect4 {
        (0.0, TOP, W - self.clear_w - 10.0, BOX_H)
    }

    fn clear_rect(&self) -> Rect4 {
        (W - self.clear_w, TOP, self.clear_w, BOX_H)
    }

    // ------------------------------------------------------------------------------------------ the data

    /// A text appeared on the clipboard (the Windows layer reads it and calls this).
    pub fn record(&mut self, text: &str) {
        let t: String = text.chars().take(MAX_TEXT).collect();
        if t.trim().is_empty() {
            return;
        }
        let own = self.own.as_deref() == Some(t.as_str());
        if own {
            self.own = None;
        }
        if t == self.last || own {
            self.last = t;
            return;
        }
        self.last = t.clone();
        self.history.retain(|h| *h != t);
        self.history.insert(0, t);
        self.history.truncate(MAX_HISTORY);
        self.rebuild(false);
    }

    /// The pinned texts from the file: one JSON string per line.
    pub fn load_pins(&mut self, text: &str) {
        let mut pins: Vec<String> = Vec::new();
        for line in text.lines() {
            if let Ok(s) = serde_json::from_str::<String>(line.trim()) {
                if !s.trim().is_empty() && !pins.contains(&s) && pins.len() < MAX_PINS {
                    pins.push(s);
                }
            }
        }
        self.pins = pins;
        self.rebuild(false);
    }

    /// What goes into the file of the pinned texts.
    pub fn pins_text(&self) -> String {
        let mut s = String::new();
        for p in &self.pins {
            s.push_str(&serde_json::to_string(p).unwrap_or_default());
            s.push('\n');
        }
        s
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn pins(&self) -> &[String] {
        &self.pins
    }

    pub fn query(&self) -> String {
        self.input.text()
    }

    /// The full texts of the cards that are shown, from the top.
    pub fn row_texts(&self) -> Vec<(String, bool)> {
        self.rows.iter().map(|r| (r.text.clone(), r.pinned)).collect()
    }

    pub fn row_shown(&self, i: usize) -> Option<&str> {
        self.rows.get(i).map(|r| r.shown.as_str())
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Makes the list again from the history, the pins and the search box.
    fn rebuild(&mut self, animate: bool) {
        self.rev = self.rev.wrapping_add(1);
        self.last_q = self.input.text();
        let needle = self.last_q.trim().to_lowercase();
        let hit = |t: &str| needle.is_empty() || t.to_lowercase().contains(&needle);
        let mut rows: Vec<Row> = Vec::new();
        for p in &self.pins {
            if rows.len() < MAX_ROWS && hit(p) {
                rows.push(Row::new(p, true));
            }
        }
        for h in &self.history {
            if rows.len() < MAX_ROWS && !self.pins.contains(h) && hit(h) {
                rows.push(Row::new(h, false));
            }
        }
        if animate {
            for (i, r) in rows.iter_mut().enumerate() {
                r.pop(i);
            }
        }
        self.rows = rows;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    fn max_scroll(&self) -> f32 {
        (self.rows.len() as f32 * STEP - LIST_H).max(0.0)
    }

    /// A pin is added (to the top) or taken away.
    fn toggle_pin(&mut self, i: usize) {
        let Some(r) = self.rows.get(i) else { return };
        let t = r.text.clone();
        if let Some(p) = self.pins.iter().position(|x| *x == t) {
            self.pins.remove(p);
        } else {
            self.pins.insert(0, t);
            self.pins.truncate(MAX_PINS);
        }
        self.out.push(ClipEvent::SavePins);
        self.rebuild(false);
    }

    /// A card was clicked: its text goes to the clipboard and the card flashes green for a moment.
    fn copy(&mut self, i: usize) {
        let Some(r) = self.rows.get(i) else { return };
        let t = r.text.clone();
        self.own = Some(t.clone());
        self.out.push(ClipEvent::Clip(t));
        for (k, r) in self.rows.iter_mut().enumerate() {
            if k != i && (r.ok.target() > 0.0 || r.hold > 0.0) {
                r.hold = 0.0;
                r.ok.go(0.0, 0.32, Ease::Linear);
            }
        }
        let r = &mut self.rows[i];
        r.ok.go(1.0, 0.12, Ease::Linear);
        r.hold = 0.46;
    }

    pub fn take_events(&mut self) -> Vec<ClipEvent> {
        std::mem::take(&mut self.out)
    }

    // ------------------------------------------------------------------------------------------ the tab opens and closes

    /// The tab is shown: the cards pop in one after another.
    pub fn enter(&mut self) {
        self.scroll = 0.0;
        self.clear_at = None;
        self.rebuild(true);
    }

    /// The tab is left (or the island closes): the keyboard is let go. What is in the search box stays, as in the old island.
    pub fn leave(&mut self) {
        self.blur();
        if self.clear_at.take().is_some() {
            self.forget();
        }
    }

    fn forget(&mut self) {
        self.history.clear();
        self.last.clear();
        self.own = None;
        self.rebuild(false);
    }

    // ------------------------------------------------------------------------------------------ keyboard

    pub fn wants_keyboard(&self) -> bool {
        self.focus
    }

    pub fn blinking(&self) -> bool {
        self.focus
    }

    fn focus_on(&mut self, on: bool) {
        if self.focus != on {
            self.focus = on;
            self.input.set_focus(on);
        }
    }

    /// Another window got the keyboard (or the island closes): the box calms down.
    pub fn blur(&mut self) {
        self.focus_on(false);
        self.input.release();
    }

    pub fn key_down(&mut self, k: Key, m: Mods) {
        if !self.focus {
            return;
        }
        self.input.key(k, m);
        for o in self.input.take_out() {
            match o {
                FieldOut::Submit => {}
                FieldOut::Release => {
                    self.blur();
                    self.out.push(ClipEvent::Release);
                }
                FieldOut::Clip(t) => self.out.push(ClipEvent::Clip(t)),
            }
        }
        self.sync_query();
    }

    /// Typed or pasted characters.
    pub fn text(&mut self, s: &str) {
        if self.focus {
            self.input.insert(s);
            self.sync_query();
        }
    }

    /// The list follows the box: it is made again when the text changed.
    fn sync_query(&mut self) {
        if self.input.text() != self.last_q {
            self.rebuild(false);
        }
    }

    // ------------------------------------------------------------------------------------------ the pointer

    /// What is under the pointer (`x`, `y` in DIP from the corner of the section).
    pub fn hit_test(&self, x: f32, y: f32) -> Option<ClipHit> {
        if inside(self.field_rect(), x, y) {
            return Some(ClipHit::Field);
        }
        if inside(self.clear_rect(), x, y) {
            return Some(ClipHit::Clear);
        }
        if inside((0.0, LIST_Y, W, LIST_H), x, y) {
            for i in 0..self.rows.len() {
                let ry = LIST_Y + i as f32 * STEP - self.scroll;
                if ry + STEP < LIST_Y {
                    continue;
                }
                if ry > LIST_Y + LIST_H {
                    break;
                }
                if inside((STAR.0, ry + STAR.1, STAR.2, STAR.3), x, y) {
                    return Some(ClipHit::Star(i));
                }
                if inside((0.0, ry, CARD_W, CARD_H), x, y) {
                    return Some(ClipHit::Row(i));
                }
            }
        }
        None
    }

    pub fn press(&mut self, fonts: &mut Fonts, h: ClipHit, x: f32, shift: bool) {
        if h == ClipHit::Field {
            self.focus_on(true);
            self.input.press(fonts, x - self.field_rect().0, shift);
        }
    }

    pub fn dragging(&self) -> bool {
        self.input.dragging()
    }

    pub fn drag_to(&mut self, fonts: &mut Fonts, x: f32) {
        if self.input.dragging() {
            self.input.drag(fonts, x - self.field_rect().0);
        }
    }

    pub fn release(&mut self) {
        self.input.release();
    }

    /// The button went down and up on the same thing.
    pub fn click(&mut self, h: ClipHit) {
        match h {
            ClipHit::Row(i) => self.copy(i),
            ClipHit::Star(i) => self.toggle_pin(i),
            ClipHit::Clear => self.clear_at = Some(0.2),
            ClipHit::Field => {}
        }
    }

    /// The wheel over the list scrolls it. Returns false when it is not over a list that can move.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) -> bool {
        if inside((0.0, LIST_Y, W, LIST_H), x, y) && self.max_scroll() > 0.0 {
            self.scroll = (self.scroll - notches * WHEEL_STEP).clamp(0.0, self.max_scroll());
            return true;
        }
        false
    }

    // ------------------------------------------------------------------------------------------ time moves

    /// Moves the animations. `pos` is the pointer in the section, `down` what the button went down on. Returns true while
    /// something moves.
    pub fn step(&mut self, dt: f32, pos: Option<(f32, f32)>, down: Option<ClipHit>) -> bool {
        let hover = pos.and_then(|(x, y)| self.hit_test(x, y));
        let mut busy = self.input.step(dt);
        let over = hover == Some(ClipHit::Clear);
        self.clear.update(Kind::Ico, over, over && down == Some(ClipHit::Clear));
        busy |= self.clear.step(dt);
        for (i, r) in self.rows.iter_mut().enumerate() {
            let over = hover == Some(ClipHit::Row(i));
            r.card.update(Kind::Row, over, over && down == Some(ClipHit::Row(i)));
            let over = hover == Some(ClipHit::Star(i));
            r.star.update(Kind::Ico, over, over && down == Some(ClipHit::Star(i)));
            if r.hold > 0.0 {
                r.hold -= dt;
                busy = true;
                if r.hold <= 0.0 {
                    r.hold = 0.0;
                    r.ok.go(0.0, 0.32, Ease::Linear);
                }
            }
            busy |= r.card.step(dt) | r.star.step(dt);
            for t in [&mut r.ok, &mut r.alpha, &mut r.dy] {
                busy |= t.step(dt);
            }
        }
        if let Some(t) = self.clear_at {
            busy = true;
            if t - dt <= 0.0 {
                self.clear_at = None;
                self.forget();
                // the list is made again, now with only the pins, and pops in
                self.rebuild(true);
            } else {
                self.clear_at = Some(t - dt);
            }
        }
        busy
    }

    // ------------------------------------------------------------------------------------------ the picture

    /// Section coordinates of the middle of things (for the tests and the preview).
    pub fn field_point(&self) -> (f32, f32) {
        let r = self.field_rect();
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    pub fn clear_point(&self) -> (f32, f32) {
        let r = self.clear_rect();
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    pub fn row_point(&self, i: usize) -> (f32, f32) {
        (CARD_W / 2.0, LIST_Y + i as f32 * STEP - self.scroll + CARD_H / 2.0)
    }

    pub fn star_point(&self, i: usize) -> (f32, f32) {
        (STAR.0 + STAR.2 / 2.0, LIST_Y + i as f32 * STEP - self.scroll + STAR.1 + STAR.3 / 2.0)
    }

    /// What the tab looks like (it is drawn again when this changes).
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.rev, q(self.scroll / 4.0), self.input.key_state(), q(self.clear.hov.v), q(self.clear.sc.v)).hash(&mut h);
        for r in &self.rows {
            (q(r.card.hov.v), q(r.card.sc.v), q(r.star.hov.v), q(r.star.sc.v), q(r.ok.v), q(r.alpha.v), q(r.dy.v)).hash(&mut h);
        }
        h.finish()
    }

    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round().max(1.0) as u32, (H * s).round().max(1.0) as u32).expect("pixmap");
        fonts.draw(&mut pm, "БУФЕР ОБМЕНА · КЛИК — СКОПИРОВАТЬ · ЗВЁЗДОЧКА — ЗАКРЕПИТЬ", 2.0 * s, ASC * 10.5 * s, 10.5 * s, white(0.5), true);

        // the cards
        let mut list = Pixmap::new((W * s).round().max(1.0) as u32, (LIST_H * s).round().max(1.0) as u32).expect("pixmap");
        for (i, r) in self.rows.iter().enumerate() {
            // `y` of the row inside the list
            let y = i as f32 * STEP - self.scroll;
            if y + STEP < 0.0 || y > LIST_H || r.alpha.v < 0.003 {
                continue;
            }
            let a = r.alpha.v.clamp(0.0, 1.0);
            if a >= 0.997 && r.dy.v.abs() < 0.01 {
                draw_row(fonts, &mut list, s, r, y);
            } else if let Some(mut tmp) = Pixmap::new((W * s).round().max(1.0) as u32, (STEP * s).ceil().max(1.0) as u32) {
                draw_row(fonts, &mut tmp, s, r, 0.0);
                let paint = PixmapPaint { opacity: a, ..PixmapPaint::default() };
                list.draw_pixmap(0, ((y + r.dy.v) * s).round() as i32, tmp.as_ref(), &paint, Transform::identity(), None);
            }
        }
        pm.draw_pixmap(0, (LIST_Y * s).round() as i32, list.as_ref(), &PixmapPaint::default(), Transform::identity(), None);

        // nothing to show
        if self.rows.is_empty() {
            let searching = !self.input.text().trim().is_empty();
            let msg = if searching { "Ничего не нашлось" } else { "Пока пусто — скопируй что-нибудь" };
            let icon_h = 38.0 * LINE;
            let total = icon_h + 6.0 + 12.0 * LINE;
            let top = LIST_Y + (LIST_H - total) / 2.0;
            let cx = W / 2.0;
            draw_joined_squares(&mut pm, s, cx, top + icon_h / 2.0, white(48.0 / 255.0));
            fonts.draw_center(&mut pm, msg, cx * s, (top + icon_h + 6.0 + ASC * 12.0) * s, 12.0 * s, white(0.5), false);
        }

        // the search row
        let fr = self.field_rect();
        self.input.draw(&mut pm, fonts, s, fr, "Поиск по буферу");
        let cr = self.clear_rect();
        icon_button(&mut pm, s, cr, self.clear, 34.0 / 255.0, 12.0);
        let k = self.clear.sc.v;
        let (cx, cy) = (cr.0 + cr.2 / 2.0, cr.1 + cr.3 / 2.0);
        fonts.draw_center(&mut pm, "Очистить", cx * s, (cy + (ASC * 11.5 - 11.5 * LINE / 2.0) * k) * s, 11.5 * k * s, [255, 255, 255, 255], true);
        pm
    }
}

/// One card with its star. `y0` is the top of the row (DIP) in `pm`.
fn draw_row(fonts: &mut Fonts, pm: &mut Pixmap, s: f32, r: &Row, y0: f32) {
    // the card swells and shrinks around the middle of its row (the card and the 5 under it)
    let k = r.card.sc.v;
    let (cx, cy) = (CARD_W / 2.0, y0 + STEP / 2.0);
    let (x, y, w, h) = (cx + (0.0 - cx) * k, cy + (y0 - cy) * k, CARD_W * k, CARD_H * k);
    if let Some(p) = rrect(x * s, y * s, w * s, h * s, 12.0 * k * s) {
        fill(pm, &p, r.colour(), None);
        if r.card.hov.v > 0.003 {
            fill(pm, &p, white(r.card.hov.v), None);
        }
    }
    let px = 12.0 * k * s;
    let text = fonts.fit(&r.shown, px, false, (CARD_W - 24.0) * k * s);
    fonts.draw(pm, &text, (x + 12.0 * k) * s, (y + (8.0 + ASC * 12.0) * k) * s, px, [255, 255, 255, 224], false);

    // the star
    let sr = (STAR.0, y0 + STAR.1, STAR.2, STAR.3);
    icon_button(pm, s, sr, r.star, 0.0, 12.0);
    let f = 15.0 / 24.0 * r.star.sc.v;
    let (sx, sy) = (sr.0 + sr.2 / 2.0, sr.1 + sr.3 / 2.0);
    let mut pb = PathBuilder::new();
    for (i, (px, py)) in STAR_PTS.iter().enumerate() {
        let (ux, uy) = ((sx + (px - 12.0) * f) * s, (sy + (py - 12.0) * f) * s);
        if i == 0 {
            pb.move_to(ux, uy);
        } else {
            pb.line_to(ux, uy);
        }
    }
    pb.close();
    if let Some(p) = pb.finish() {
        if r.pinned {
            fill(pm, &p, GOLD, None);
        }
        stroke(pm, &p, if r.pinned { GOLD } else { STAR_OFF }, 1.8 * f * s, true, None);
    }
}

/// The big pale icon of the empty list: two squares that overlap (the glyph "⧉").
fn draw_joined_squares(pm: &mut Pixmap, s: f32, cx: f32, cy: f32, c: [u8; 4]) {
    let side = 15.0;
    let (fx, fy) = (cx - 11.0, cy - 4.0);
    let (bx, by) = (cx - 4.0, cy - 11.0);
    if let Some(p) = rrect(fx * s, fy * s, side * s, side * s, 1.5 * s) {
        stroke(pm, &p, c, 2.2 * s, true, None);
    }
    let mut pb = PathBuilder::new();
    pb.move_to(bx * s, fy * s);
    pb.line_to(bx * s, by * s);
    pb.line_to((bx + side) * s, by * s);
    pb.line_to((bx + side) * s, (by + side) * s);
    pb.line_to((fx + side) * s, (by + side) * s);
    if let Some(p) = pb.finish() {
        stroke(pm, &p, c, 2.2 * s, true, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    fn view() -> Option<ClipView> {
        let mut f = fonts()?;
        Some(ClipView::new(&mut f))
    }

    fn texts(v: &ClipView) -> Vec<String> {
        v.row_texts().into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn the_preview_squeezes_the_white_space_and_cuts_at_170() {
        assert_eq!(preview("  привет \n\t мир  "), "привет мир");
        assert_eq!(preview(""), "");
        let long = "а".repeat(171);
        assert_eq!(preview(&long), format!("{}…", "а".repeat(170)));
        assert_eq!(preview(&"б".repeat(170)), "б".repeat(170));
        // lines of code that begin with a lot of white space
        let code = format!("{}fn main() {{}}", "\n    ".repeat(500));
        assert_eq!(preview(&code), "fn main() {}");
    }

    #[test]
    fn the_history_keeps_the_newest_first_without_repeats() {
        let Some(mut v) = view() else { return };
        v.record("один");
        v.record("два");
        v.record("   \n ");
        v.record("один");
        assert_eq!(v.history(), ["один", "два"]);
        v.record("один");
        assert_eq!(v.history(), ["один", "два"], "the same text twice in a row changes nothing");
        for i in 0..50 {
            v.record(&format!("запись {}", i));
        }
        assert_eq!(v.history().len(), MAX_HISTORY);
        assert_eq!(v.history()[0], "запись 49");
        assert_eq!(v.row_count(), MAX_HISTORY);
    }

    #[test]
    fn a_text_that_the_view_wrote_does_not_move_in_the_history() {
        let Some(mut v) = view() else { return };
        v.record("первое");
        v.record("второе");
        v.record("третье");
        assert_eq!(texts(&v), ["третье", "второе", "первое"]);
        v.click(ClipHit::Row(2));
        assert_eq!(v.take_events(), vec![ClipEvent::Clip("первое".into())]);
        // the clipboard changed because of the click: the Windows layer reports it
        v.record("первое");
        assert_eq!(texts(&v), ["третье", "второе", "первое"], "the order stays");
        // a copy of the same text from somewhere else is a real copy
        v.record("второе");
        v.record("первое");
        assert_eq!(texts(&v), ["первое", "второе", "третье"]);
        // the mark is used up: the top card clicked and reported, then copied again by hand
        v.click(ClipHit::Row(0));
        v.record("первое");
        v.record("третье");
        v.record("первое");
        assert_eq!(texts(&v)[0], "первое");
    }

    #[test]
    fn pins_go_to_the_top_and_to_the_file() {
        let Some(mut v) = view() else { return };
        for t in ["a", "b", "c", "d"] {
            v.record(t);
        }
        assert_eq!(texts(&v), ["d", "c", "b", "a"]);
        v.click(ClipHit::Star(3));
        assert_eq!(v.take_events(), vec![ClipEvent::SavePins]);
        assert_eq!(v.row_texts()[0], ("a".to_string(), true));
        v.click(ClipHit::Star(2));
        assert_eq!(texts(&v), ["c", "a", "d", "b"], "the newest pin is first, then the history without the pinned ones");
        assert_eq!(v.pins(), ["c", "a"]);
        // the file: texts with new lines and quotes survive
        v.record("строка 1\nстрока \"2\"\t");
        v.click(ClipHit::Star(2));
        let file = v.pins_text();
        assert_eq!(file.lines().count(), 3);
        let mut w = view().unwrap();
        w.load_pins(&format!("{}\nне json\n\"a\"\n", file));
        assert_eq!(w.pins(), ["строка 1\nстрока \"2\"\t", "c", "a"]);
        assert_eq!(w.row_count(), 3);
        // a pin that is not in the history is still shown; taking it away removes it
        w.click(ClipHit::Star(1));
        assert_eq!(w.pins().len(), 2);
        assert_eq!(w.row_count(), 2);
    }

    #[test]
    fn at_most_twenty_pins() {
        let Some(mut v) = view() else { return };
        for i in 0..25 {
            v.record(&format!("t{}", i));
            // the newest text is the first card under the pinned ones
            v.click(ClipHit::Star(v.pins().len().min(MAX_PINS)));
        }
        assert_eq!(v.pins().len(), MAX_PINS);
        assert_eq!(v.pins()[0], "t24");
        assert_eq!(v.pins()[MAX_PINS - 1], "t5", "the oldest pins fall off");
    }

    #[test]
    fn search_ignores_the_case_and_the_ends_of_the_query() {
        let Some(mut v) = view() else { return };
        for t in ["Привет, МИР", "hello world", "другое"] {
            v.record(t);
        }
        v.click(ClipHit::Star(2));
        v.press(&mut fonts().unwrap(), ClipHit::Field, 5.0, false);
        v.text("  мир ");
        assert_eq!(texts(&v), ["Привет, МИР"]);
        v.key_down(Key::SelectAll, Mods::default());
        v.text("WORLD");
        assert_eq!(texts(&v), ["hello world"]);
        v.key_down(Key::SelectAll, Mods::default());
        v.text("нет такого");
        assert_eq!(v.row_count(), 0);
        // Esc clears the box and the list is whole again, a second Esc lets go
        v.key_down(Key::Escape, Mods::default());
        assert_eq!(v.row_count(), 3);
        assert!(v.wants_keyboard());
        v.key_down(Key::Escape, Mods::default());
        assert!(!v.wants_keyboard());
        assert_eq!(v.take_events().last(), Some(&ClipEvent::Release));
    }

    #[test]
    fn clear_forgets_the_history_but_not_the_pins() {
        let Some(mut v) = view() else { return };
        for t in ["a", "b", "c"] {
            v.record(t);
        }
        v.click(ClipHit::Star(0));
        v.click(ClipHit::Clear);
        assert_eq!(v.row_count(), 3, "the list stays for a moment");
        for _ in 0..20 {
            v.step(0.016, None, None);
        }
        assert_eq!(v.history().len(), 0);
        assert_eq!(texts(&v), ["c"]);
        // the text that was on the clipboard can be copied again and shows up again
        v.record("c");
        v.record("b");
        assert_eq!(v.history(), ["b", "c"]);
        // leaving the tab at once does the same
        v.click(ClipHit::Clear);
        v.leave();
        assert_eq!(v.history().len(), 0);
    }

    #[test]
    fn the_wheel_scrolls_only_a_list_that_is_longer_than_the_view() {
        let Some(mut v) = view() else { return };
        v.record("один");
        assert!(!v.wheel(100.0, LIST_Y + 20.0, -1.0), "nothing to scroll: the wheel goes elsewhere");
        for i in 0..30 {
            v.record(&format!("запись {}", i));
        }
        assert!(v.wheel(100.0, LIST_Y + 20.0, -1.0));
        assert!((v.scroll - WHEEL_STEP).abs() < 0.01);
        assert!(!v.wheel(100.0, 5.0, -1.0), "over the label it is not the list");
        for _ in 0..100 {
            v.wheel(100.0, LIST_Y + 20.0, -1.0);
        }
        assert!((v.scroll - v.max_scroll()).abs() < 0.01);
        // what is under the pointer follows the scroll
        let (x, y) = v.row_point(25);
        assert_eq!(v.hit_test(x, y), Some(ClipHit::Row(25)));
        let (x, y) = v.star_point(25);
        assert_eq!(v.hit_test(x, y), Some(ClipHit::Star(25)));
    }

    #[test]
    fn a_click_flashes_the_card_green_and_it_fades_back() {
        let Some(mut v) = view() else { return };
        v.record("текст");
        let base = v.rows[0].colour();
        v.click(ClipHit::Row(0));
        for _ in 0..12 {
            v.step(0.016, None, None);
        }
        let flash = v.rows[0].colour();
        assert!(flash[0] < base[0] && flash[3] > base[3], "green: {:?} -> {:?}", base, flash);
        for _ in 0..80 {
            v.step(0.016, None, None);
        }
        assert_eq!(v.rows[0].colour(), base);
    }

    #[test]
    fn it_draws_the_list_the_empty_state_and_the_search() {
        let (Some(mut v), Some(mut f)) = (view(), fonts()) else { return };
        let empty = v.draw(&mut f, 1.0);
        assert_eq!((empty.width(), empty.height()), (608, 436));
        v.record("первая запись, довольно длинный текст, который не поместится в одну строку карточки и будет обрезан многоточием, потому что карточка не такая уж широкая");
        v.record("вторая");
        v.click(ClipHit::Star(1));
        let k1 = v.key();
        let full = v.draw(&mut f, 1.0);
        assert_ne!(empty.data(), full.data());
        v.step(0.016, Some(v.row_point(0)), None);
        for _ in 0..30 {
            v.step(0.016, Some(v.row_point(0)), None);
        }
        assert_ne!(v.key(), k1, "hover changes the picture");
        let _ = v.draw(&mut f, 2.0);
    }
}
