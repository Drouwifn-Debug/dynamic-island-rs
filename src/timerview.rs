//! What the open panel shows while a timer runs: the phase, big thin digits, pause and stop.

use crate::moreview::button;
use crate::text::Fonts;
use crate::widgets::*;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

const BIG: f32 = 72.0;
const BTN_H: f32 = 16.0 + 11.5 * LINE;
const STACK: f32 = 14.0 * LINE + 2.0 + BIG * LINE + 18.0 + BTN_H;
const TOP: f32 = (H - STACK) / 2.0;
const BIG_TOP: f32 = TOP + 14.0 * LINE + 2.0;
const BTN_Y: f32 = BIG_TOP + BIG * LINE + 18.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TimerHit {
    Pause,
    Stop,
}

#[derive(Clone, PartialEq, Eq, Hash, Default)]
struct Shown {
    secs: u32,
    title: String,
    rest: bool,
    paused: bool,
}

pub struct TimerView {
    shown: Shown,
    buttons: [Btn; 2],
    /// widths of "Пауза", "Дальше", "Стоп"
    widths: [f32; 3],
}

impl Default for TimerView {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerView {
    pub fn new() -> TimerView {
        TimerView { shown: Shown::default(), buttons: [Btn::new(); 2], widths: [78.0, 86.0, 72.0] }
    }

    pub fn prepare(&mut self, fonts: &mut Fonts) {
        for (i, w) in ["Пауза", "Дальше", "Стоп"].iter().enumerate() {
            self.widths[i] = (fonts.measure(w, 11.5, true) + 36.0).ceil();
        }
    }

    pub fn set(&mut self, secs: u32, title: &str, rest: bool, paused: bool) {
        self.shown = Shown { secs, title: title.to_string(), rest, paused };
    }

    pub fn leave(&mut self) {
        self.buttons = [Btn::new(); 2];
    }

    fn rect(&self, h: TimerHit) -> Rect4 {
        let (a, b) = (self.widths[if self.shown.paused { 1 } else { 0 }], self.widths[2]);
        let x = (W - a - 6.0 - b) / 2.0;
        match h {
            TimerHit::Pause => (x, BTN_Y, a, BTN_H),
            TimerHit::Stop => (x + a + 6.0, BTN_Y, b, BTN_H),
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<TimerHit> {
        [TimerHit::Pause, TimerHit::Stop].into_iter().find(|h| {
            let r = self.rect(*h);
            x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
        })
    }

    pub fn point(&self, h: TimerHit) -> (f32, f32) {
        let r = self.rect(h);
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    pub fn step(&mut self, dt: f32, hover: Option<TimerHit>, down: Option<TimerHit>) -> bool {
        let mut busy = false;
        for (b, h) in self.buttons.iter_mut().zip([TimerHit::Pause, TimerHit::Stop]) {
            b.update(Kind::Ico, hover == Some(h), hover == Some(h) && down == Some(h));
            busy |= b.step(dt);
        }
        busy
    }

    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.shown.hash(&mut h);
        for b in &self.buttons {
            ((b.hov.v * 512.0) as i32, (b.sc.v * 512.0) as i32).hash(&mut h);
        }
        h.finish()
    }

    pub fn draw(&self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round() as u32, (H * s).round() as u32).expect("pixmap");
        let t = &self.shown;
        let col = if t.rest { [48, 209, 88, 255] } else { [255, 159, 10, 255] };
        fonts.draw_center(&mut pm, &t.title, W / 2.0 * s, (TOP + ASC * 14.0) * s, 14.0 * s, col, true);
        let time = crate::pill::fmt_time(t.secs);
        fonts.light().draw_center(&mut pm, &time, W / 2.0 * s, (BIG_TOP + ASC * BIG) * s, BIG * s, white(1.0), false);
        let pause = if t.paused { "Дальше" } else { "Пауза" };
        button(&mut pm, fonts, s, self.rect(TimerHit::Pause), self.buttons[0], white(34.0 / 255.0), white(1.0), pause);
        button(&mut pm, fonts, s, self.rect(TimerHit::Stop), self.buttons[1], [255, 69, 58, 77], [255, 180, 171, 255], "Стоп");
        pm
    }
}
