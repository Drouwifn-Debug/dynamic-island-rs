//! A line of text the user types into (the glass text boxes of the "Дела" tab): caret, selection, words, the mouse, the glow
//! when it has the keyboard. Platform independent: the Windows layer turns key presses into `Key`s and characters.
//! The look comes from the `GlassBox` style of the PowerShell island.

use crate::draw::*;
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::widgets::Rect4;
use tiny_skia::*;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;
pub const FONT: f32 = 13.0;
/// the height of a box: border 1 + padding 8 + one line + padding 8 + border 1
pub const BOX_H: f32 = 2.0 + 16.0 + FONT * LINE;
/// from the left edge of the box to the text: border 1 + padding 12
const PAD_X: f32 = 13.0;

/// Keys the field understands (letters come as text, not as keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
    /// the field does nothing with it: the owner moves the keyboard to the next box
    Tab,
    SelectAll,
    Copy,
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
}

/// What the field wants the owner to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldOut {
    /// Enter
    Submit,
    /// Escape on an empty box: let go of the keyboard
    Release,
    /// text for the clipboard (Ctrl+C, Ctrl+X)
    Clip(String),
}

pub struct Field {
    chars: Vec<char>,
    caret: usize,
    anchor: Option<usize>,
    max: usize,
    /// 0 = quiet, 1 = has the keyboard (brighter frame and background)
    focus: Tween,
    focused: bool,
    /// seconds since the caret last moved or the text changed: the caret blinks after it
    idle: f32,
    last_phase: bool,
    /// how far the text is shifted to the left (DIP)
    scroll: f32,
    dragging: bool,
    out: Vec<FieldOut>,
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Field {
    pub fn new(max: usize) -> Field {
        Field { chars: Vec::new(), caret: 0, anchor: None, max, focus: Tween::new(0.0), focused: false, idle: 0.0, last_phase: true, scroll: 0.0, dragging: false, out: Vec::new() }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.caret = 0;
        self.anchor = None;
        self.scroll = 0.0;
        self.touch();
    }

    pub fn has_focus(&self) -> bool {
        self.focused
    }

    pub fn dragging(&self) -> bool {
        self.dragging
    }

    pub fn set_focus(&mut self, on: bool) {
        if on == self.focused {
            return;
        }
        self.focused = on;
        if on {
            self.focus.go(1.0, 0.18, Ease::Linear);
            self.touch();
        } else {
            self.focus.go(0.0, 0.25, Ease::Linear);
            self.anchor = None;
            self.dragging = false;
        }
    }

    pub fn take_out(&mut self) -> Vec<FieldOut> {
        std::mem::take(&mut self.out)
    }

    fn touch(&mut self) {
        self.idle = 0.0;
        self.last_phase = true;
    }

    fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.caret {
            None
        } else {
            Some((a.min(self.caret), a.max(self.caret)))
        }
    }

    pub fn selected(&self) -> Option<String> {
        self.selection().map(|(a, b)| self.chars[a..b].iter().collect())
    }

    fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.chars.drain(a..b);
                self.caret = a;
                self.anchor = None;
                true
            }
            None => {
                self.anchor = None;
                false
            }
        }
    }

    /// Typed or pasted text (line breaks and other control characters become spaces or vanish).
    pub fn insert(&mut self, s: &str) {
        let clean: Vec<char> = s.chars().filter_map(|c| if c == '\n' || c == '\r' || c == '\t' { Some(' ') } else if c.is_control() { None } else { Some(c) }).collect();
        if clean.is_empty() {
            return;
        }
        self.delete_selection();
        let room = self.max.saturating_sub(self.chars.len());
        let take: Vec<char> = clean.into_iter().take(room).collect();
        if take.is_empty() {
            return;
        }
        let n = take.len();
        self.chars.splice(self.caret..self.caret, take);
        self.caret += n;
        self.touch();
    }

    fn move_to(&mut self, pos: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.caret);
            }
        } else {
            self.anchor = None;
        }
        self.caret = pos.min(self.chars.len());
        self.touch();
    }

    fn word_left(&self) -> usize {
        let mut i = self.caret;
        while i > 0 && !word_char(self.chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && word_char(self.chars[i - 1]) {
            i -= 1;
        }
        i
    }

    fn word_right(&self) -> usize {
        let n = self.chars.len();
        let mut i = self.caret;
        while i < n && word_char(self.chars[i]) {
            i += 1;
        }
        while i < n && !word_char(self.chars[i]) {
            i += 1;
        }
        i
    }

    pub fn key(&mut self, k: Key, m: Mods) {
        match k {
            Key::Backspace => {
                if !self.delete_selection() && self.caret > 0 {
                    let from = if m.ctrl { self.word_left() } else { self.caret - 1 };
                    self.chars.drain(from..self.caret);
                    self.caret = from;
                }
                self.touch();
            }
            Key::Delete => {
                if !self.delete_selection() && self.caret < self.chars.len() {
                    let to = if m.ctrl { self.word_right() } else { self.caret + 1 };
                    self.chars.drain(self.caret..to);
                }
                self.touch();
            }
            Key::Left => {
                // without Shift a selection collapses to its left end
                match (self.selection(), m.shift) {
                    (Some((a, _)), false) => self.move_to(a, false),
                    _ => {
                        let to = if m.ctrl { self.word_left() } else { self.caret.saturating_sub(1) };
                        self.move_to(to, m.shift);
                    }
                }
            }
            Key::Right => match (self.selection(), m.shift) {
                (Some((_, b)), false) => self.move_to(b, false),
                _ => {
                    let to = if m.ctrl { self.word_right() } else { self.caret + 1 };
                    self.move_to(to, m.shift);
                }
            },
            Key::Home => self.move_to(0, m.shift),
            Key::End => self.move_to(self.chars.len(), m.shift),
            Key::SelectAll => {
                self.anchor = Some(0);
                self.caret = self.chars.len();
                self.touch();
            }
            Key::Copy => {
                if let Some(t) = self.selected() {
                    self.out.push(FieldOut::Clip(t));
                }
            }
            Key::Cut => {
                if let Some(t) = self.selected() {
                    self.out.push(FieldOut::Clip(t));
                    self.delete_selection();
                    self.touch();
                }
            }
            Key::Enter => self.out.push(FieldOut::Submit),
            Key::Tab => {}
            // Esc clears the box first, then lets go of the keyboard
            Key::Escape => {
                if self.chars.is_empty() {
                    self.out.push(FieldOut::Release);
                } else {
                    self.clear();
                }
            }
        }
    }

    // ------------------------------------------------------------------ the mouse

    /// x in DIP from the left edge of the box.
    fn index_at(&self, fonts: &mut Fonts, x: f32) -> usize {
        let target = x - PAD_X + self.scroll;
        let mut pen = 0.0;
        for (i, c) in self.chars.iter().enumerate() {
            let a = fonts.measure(&c.to_string(), FONT, false);
            if target < pen + a / 2.0 {
                return i;
            }
            pen += a;
        }
        self.chars.len()
    }

    pub fn press(&mut self, fonts: &mut Fonts, x: f32, shift: bool) {
        let i = self.index_at(fonts, x);
        self.move_to(i, shift);
        if !shift {
            self.anchor = Some(i);
        }
        self.dragging = true;
    }

    pub fn drag(&mut self, fonts: &mut Fonts, x: f32) {
        if self.dragging {
            let i = self.index_at(fonts, x);
            self.caret = i;
            self.touch();
        }
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    // ------------------------------------------------------------------ time and drawing

    /// Returns true when something has to be redrawn (the glow moves, the caret blinks).
    pub fn step(&mut self, dt: f32) -> bool {
        let mut changed = self.focus.step(dt);
        if self.focused {
            self.idle += dt;
            let phase = (self.idle % 1.06) < 0.53;
            if phase != self.last_phase {
                self.last_phase = phase;
                changed = true;
            }
        }
        changed
    }

    pub fn busy(&self) -> bool {
        self.focus.active()
    }

    /// What a picture of the box depends on.
    pub fn key_state(&self) -> u64 {
        let mut h = (self.caret as u64) << 8 | (self.chars.len() as u64) << 24;
        h ^= (self.focus.v * 255.0) as u64;
        if let Some((a, b)) = self.selection() {
            h ^= ((a as u64) << 40) ^ ((b as u64) << 48);
        }
        h ^= ((self.focused && self.last_phase) as u64) << 60;
        for c in &self.chars {
            h = h.wrapping_mul(0x100000001b3) ^ *c as u64;
        }
        h
    }

    fn caret_x(&self, fonts: &mut Fonts) -> f32 {
        let pre: String = self.chars[..self.caret].iter().collect();
        fonts.measure(&pre, FONT, false)
    }

    /// Draws the box at `r` (DIP, the height is `BOX_H`); `hint` is the grey text of an empty box.
    pub fn draw(&mut self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, hint: &str) {
        let f = self.focus.v.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * f;
        if let Some(p) = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, 12.0 * s) {
            fill(pm, &p, [255, 255, 255, lerp(30.0, 44.0).round() as u8], None);
        }
        if let Some(p) = rrect((r.0 + 0.5) * s, (r.1 + 0.5) * s, (r.2 - 1.0) * s, (r.3 - 1.0) * s, 11.5 * s) {
            stroke(pm, &p, [255, 255, 255, lerp(38.0, 160.0).round() as u8], s, false, None);
        }
        let view_w = r.2 - 2.0 * PAD_X;
        // keep the caret in view
        let cx = self.caret_x(fonts);
        if cx - self.scroll > view_w - 1.0 {
            self.scroll = cx - view_w + 1.0;
        }
        if cx - self.scroll < 0.0 {
            self.scroll = cx;
        }
        let total = fonts.measure(&self.text(), FONT, false);
        if total <= view_w {
            self.scroll = 0.0;
        } else {
            self.scroll = self.scroll.min(total - view_w + 1.0).max(0.0);
        }
        let base = r.1 + 1.0 + 8.0 + ASC * FONT;
        if self.chars.is_empty() {
            fonts.draw(pm, hint, (r.0 + PAD_X) * s, base * s, FONT * s, [255, 255, 255, 160], false);
        } else {
            // the text lives in a window of its own so that it is cut at the padding
            let (vw, vh) = ((view_w * s).round().max(1.0) as u32, (FONT * LINE * s).ceil().max(1.0) as u32);
            if let Some(mut win) = Pixmap::new(vw, vh) {
                if let Some((a, b)) = self.selection() {
                    let xa = fonts.measure(&self.chars[..a].iter().collect::<String>(), FONT, false) - self.scroll;
                    let xb = fonts.measure(&self.chars[..b].iter().collect::<String>(), FONT, false) - self.scroll;
                    if let Some(p) = rrect(xa * s, 0.0, (xb - xa).max(1.0) * s, FONT * LINE * s, 2.0 * s) {
                        fill(&mut win, &p, [10, 132, 255, 119], None);
                    }
                }
                fonts.draw(&mut win, &self.text(), -self.scroll * s, ASC * FONT * s, FONT * s, [255, 255, 255, 255], false);
                pm.draw_pixmap(((r.0 + PAD_X) * s).round() as i32, ((r.1 + 9.0) * s).round() as i32, win.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
        }
        if self.focused && self.last_phase {
            let x = (r.0 + PAD_X + cx - self.scroll) * s;
            let (y0, y1) = ((r.1 + 9.0) * s, (r.1 + 9.0 + FONT * LINE) * s);
            if let Some(p) = rrect(x.floor(), y0.round(), s.max(1.0).round(), (y1 - y0).round(), 0.0) {
                fill(pm, &p, [255, 255, 255, 255], None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Field {
        let mut f = Field::new(20);
        f.set_focus(true);
        f.insert(s);
        f
    }
    const NONE: Mods = Mods { shift: false, ctrl: false };
    const SHIFT: Mods = Mods { shift: true, ctrl: false };
    const CTRL: Mods = Mods { shift: false, ctrl: true };

    #[test]
    fn typing_and_deleting() {
        let mut f = typed("привет");
        assert_eq!(f.text(), "привет");
        f.key(Key::Backspace, NONE);
        f.key(Key::Left, NONE);
        f.key(Key::Delete, NONE);
        assert_eq!(f.text(), "прив");
        f.key(Key::Home, NONE);
        f.insert("!");
        assert_eq!(f.text(), "!прив");
        f.key(Key::End, NONE);
        f.insert(" мир");
        assert_eq!(f.text(), "!прив мир");
    }

    #[test]
    fn selection_replace_and_clipboard() {
        let mut f = typed("раз два три");
        f.key(Key::Home, NONE);
        for _ in 0..3 {
            f.key(Key::Right, SHIFT);
        }
        assert_eq!(f.selected().as_deref(), Some("раз"));
        f.key(Key::Copy, NONE);
        f.key(Key::Cut, NONE);
        assert_eq!(f.take_out(), vec![FieldOut::Clip("раз".into()), FieldOut::Clip("раз".into())]);
        assert_eq!(f.text(), " два три");
        f.key(Key::SelectAll, NONE);
        f.insert("всё");
        assert_eq!(f.text(), "всё");
        // Left collapses the selection to its left end
        f.key(Key::SelectAll, NONE);
        f.key(Key::Left, NONE);
        assert_eq!(f.caret(), 0);
    }

    #[test]
    fn words() {
        let mut f = typed("купить молоко  и хлеб");
        f.key(Key::Backspace, CTRL);
        assert_eq!(f.text(), "купить молоко  и ");
        f.key(Key::Home, NONE);
        f.key(Key::Right, CTRL);
        assert_eq!(f.caret(), 7);
        f.key(Key::Delete, CTRL);
        assert_eq!(f.text(), "купить и ");
    }

    #[test]
    fn limit_and_control_characters() {
        let mut f = Field::new(5);
        f.insert("абвгдежз");
        assert_eq!(f.text(), "абвгд");
        let mut g = Field::new(20);
        g.insert("a\r\nb\t\u{8}c");
        assert_eq!(g.text(), "a  b c");
    }

    #[test]
    fn escape_clears_then_lets_go() {
        let mut f = typed("abc");
        f.key(Key::Escape, NONE);
        assert!(f.is_empty());
        assert!(f.take_out().is_empty());
        f.key(Key::Escape, NONE);
        assert_eq!(f.take_out(), vec![FieldOut::Release]);
        f.key(Key::Enter, NONE);
        assert_eq!(f.take_out(), vec![FieldOut::Submit]);
    }

    #[test]
    fn the_caret_blinks_only_with_the_keyboard() {
        let mut f = Field::new(10);
        assert!(!f.step(0.6));
        f.set_focus(true);
        let mut flips = 0;
        for _ in 0..20 {
            if f.step(0.1) {
                flips += 1;
            }
        }
        assert!(flips >= 2);
    }
}
