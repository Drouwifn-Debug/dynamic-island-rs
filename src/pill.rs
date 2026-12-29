//! The collapsed island (the "pill"): what it shows in each situation, how wide it is and how it is drawn.
//!
//! Ported from the PowerShell version. In rest it shows a clock / date (or nothing until the pointer comes), with a song
//! it shows the cover, the title and an equalizer (a pause mark when paused), and for a moment it can show the volume,
//! charging / low battery, a timer, "done" or an event. Platform independent: the platform feeds the data in.

use crate::draw::{fill, fill_shader, icon_note, rrect, stroke};
use crate::spring::lerp;
use crate::text::Fonts;
use tiny_skia::*;

/// Height of the pill in DIP.
pub const H: f32 = 34.0;
/// Width of the pill at rest in DIP.
pub const REST_W: f32 = 116.0;
/// the pill with a check mark: its usual and its largest width
const DONE_W: f32 = 210.0;
const DONE_MAX_W: f32 = 300.0;

const DAYS: [&str; 7] = ["вс", "пн", "вт", "ср", "чт", "пт", "сб"];
const MONTHS: [&str; 12] = ["янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек"];

/// the accent of the old island (the user setting, default F2F2F2): equalizer bars, progress. It does not follow the cover.
pub const ACCENT: [u8; 3] = [0xF2, 0xF2, 0xF2];
const GREEN: [u8; 3] = [0x30, 0xD1, 0x58];
const RED: [u8; 3] = [0xFF, 0x45, 0x3A];
const ORANGE: [u8; 3] = [0xFF, 0x9F, 0x0A];
/// the letters on a light pill
const DARK: [u8; 3] = [22, 22, 28];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Mode {
    Idle,
    Music,
    Timer,
    Charge,
    Done,
    Event,
    Vol,
}

/// What the pill says about a song.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MusicText {
    Title,
    Artist,
    Both,
}

/// What the pill says in rest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdleText {
    /// nothing, the time appears when the pointer is on the pill
    Hover,
    Clock,
    Date,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub music_text: MusicText,
    pub idle_text: IdleText,
    /// the pill grows and shows the time when the pointer is on it (only with `IdleText::Hover`)
    pub hover_clock: bool,
    /// moving bars instead of a still picture
    pub equalizer: bool,
    /// show charging / low battery
    pub charge_alerts: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { music_text: MusicText::Title, idle_text: IdleText::Hover, hover_clock: true, equalizer: true, charge_alerts: true }
    }
}

/// Local time, as much as the pill needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Clock {
    pub hour: u8,
    pub minute: u8,
    /// 0 = Sunday
    pub weekday: u8,
    pub day: u8,
    /// 1..12
    pub month: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Battery {
    pub percent: u8,
    /// the charger is plugged in
    pub charging: bool,
}

pub struct Pill {
    pub opts: Options,
    /// the colour of the equalizer
    accent: [u8; 3],
    /// the pill is light (it has a colour of its own): the letters are dark
    dark: bool,
    /// seconds since the start (only counts while the interface ticks): all the "until" times use it
    now: f64,
    shown: Mode,
    /// 0 -> 1: the new content fades and grows in
    swap: f32,

    music_on: bool,
    title: String,
    artist: String,
    text: String,
    music_w: f32,
    /// the pill with a check mark is as wide as its line needs
    done_w: f32,
    /// 0 -> 1: a new title fades in
    pop: f32,
    playing: bool,
    /// 0 = paused (pause mark), 1 = playing (equalizer)
    play_t: f32,
    wave: f32,

    vol: f32,
    muted: bool,
    vol_until: f64,

    batt: Option<Battery>,
    last_charging: Option<bool>,
    low: bool,
    low_shown: bool,
    charge_until: f64,

    timer: Option<u32>,
    /// "Фокус " / "Отдых " of a pomodoro
    timer_prefix: &'static str,
    done: (String, f64),
    event: (String, f64),

    clock: Clock,
    /// visibility of the text in rest (the clock on hover fades in and out)
    text_a: f32,
}

impl Default for Pill {
    fn default() -> Self {
        Self::new()
    }
}

impl Pill {
    pub fn new() -> Pill {
        Pill {
            opts: Options::default(),
            accent: ACCENT,
            dark: false,
            now: 0.0,
            shown: Mode::Idle,
            swap: 1.0,
            music_on: false,
            title: String::new(),
            artist: String::new(),
            text: String::new(),
            music_w: 248.0,
            done_w: DONE_W,
            pop: 1.0,
            playing: false,
            play_t: 0.0,
            wave: 0.0,
            vol: 0.5,
            muted: false,
            vol_until: 0.0,
            batt: None,
            last_charging: None,
            low: false,
            low_shown: false,
            charge_until: 0.0,
            timer: None,
            timer_prefix: "",
            done: (String::new(), 0.0),
            event: (String::new(), 0.0),
            clock: Clock::default(),
            text_a: 0.0,
        }
    }

    // ------------------------------------------------------------------ input

    pub fn set_options(&mut self, fonts: &mut Fonts, o: Options) {
        self.opts = o;
        self.refresh_text(fonts);
    }

    pub fn set_accent(&mut self, c: [u8; 3]) {
        self.accent = c;
    }

    /// Dark letters for a light pill. Returns true when that changes the picture.
    pub fn set_dark(&mut self, dark: bool) -> bool {
        std::mem::replace(&mut self.dark, dark) != dark
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    /// A song (or no song). Cheap to call again with the same data.
    pub fn set_music(&mut self, fonts: &mut Fonts, active: bool, title: &str, artist: &str) {
        self.music_on = active;
        if title != self.title || artist != self.artist {
            if !self.title.is_empty() && title != self.title {
                self.pop = 0.0;
            }
            self.title = title.to_string();
            self.artist = artist.to_string();
            self.refresh_text(fonts);
        }
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    /// The system volume. `flash` = show the volume bar for a moment.
    pub fn show_volume(&mut self, vol: f32, muted: bool, flash: bool) {
        self.vol = vol.clamp(0.0, 1.0);
        self.muted = muted;
        if flash {
            self.vol_until = self.now + 1.7;
        }
    }

    /// Returns true when the picture changes.
    pub fn set_clock(&mut self, c: Clock) -> bool {
        if c == self.clock {
            return false;
        }
        self.clock = c;
        self.shown == Mode::Idle && self.text_a > 0.0
    }

    /// `None` = no battery (a desktop PC). Returns true when the picture changes.
    pub fn set_battery(&mut self, b: Option<Battery>) -> bool {
        if b == self.batt {
            return false;
        }
        self.batt = b;
        if let Some(b) = b {
            let chg = b.charging;
            match self.last_charging {
                None => {}
                Some(was) => {
                    if chg && !was && self.opts.charge_alerts {
                        self.low = false;
                        self.charge_until = self.now + 4.2;
                    }
                }
            }
            self.last_charging = Some(chg);
            if !chg && b.percent <= 15 && !self.low_shown && self.opts.charge_alerts {
                self.low_shown = true;
                self.low = true;
                self.charge_until = self.now + 5.2;
            }
            if chg || b.percent > 20 {
                self.low_shown = false;
            }
        }
        self.shown == Mode::Charge
    }

    /// Seconds left on the timer; `None` or 0 = no timer.
    pub fn set_timer(&mut self, secs: Option<u32>) {
        self.timer = secs.filter(|s| *s > 0);
    }

    pub fn set_timer_prefix(&mut self, p: &'static str) {
        self.timer_prefix = p;
    }

    /// A green check with a word ("Готово") for `secs` seconds.
    pub fn flash_done(&mut self, fonts: &mut Fonts, text: &str, secs: f32) {
        // the check mark takes 21, the sides 15 each
        self.done_w = (fonts.measure(text, 12.5, true) + 51.0).ceil().clamp(DONE_W, DONE_MAX_W);
        self.done = (text.to_string(), self.now + secs as f64);
    }

    /// A bell with a line of text (an event of the calendar, a reminder) for `secs` seconds.
    pub fn flash_event(&mut self, text: &str, secs: f32) {
        self.event = (text.to_string(), self.now + secs as f64);
    }

    // ------------------------------------------------------------------ state

    fn music_string(&self) -> String {
        let t = self.title.trim();
        let a = self.artist.trim();
        match self.opts.music_text {
            _ if t.is_empty() => a.to_string(),
            MusicText::Artist if !a.is_empty() => a.to_string(),
            MusicText::Both if !a.is_empty() => format!("{} — {}", a, t),
            _ => t.to_string(),
        }
    }

    /// Short text = narrow pill, long text = wide pill.
    fn refresh_text(&mut self, fonts: &mut Fonts) {
        self.text = self.music_string();
        let tw = fonts.measure(&self.text, 11.5, true);
        self.music_w = (83.0 + tw).ceil().clamp(120.0, 340.0);
    }

    /// What the pill should show now (the most important thing wins).
    pub fn mode(&self) -> Mode {
        if self.now < self.done.1 {
            Mode::Done
        } else if self.now < self.event.1 {
            Mode::Event
        } else if self.now < self.vol_until {
            Mode::Vol
        } else if self.now < self.charge_until {
            Mode::Charge
        } else if self.timer.is_some() {
            Mode::Timer
        } else if self.music_on {
            Mode::Music
        } else {
            Mode::Idle
        }
    }

    pub fn shown(&self) -> Mode {
        self.shown
    }

    /// Nothing is written on the pill: at rest, and the time is not asked for.
    pub fn bare(&self) -> bool {
        self.shown == Mode::Idle && self.text_a < 0.01
    }

    /// Moves the animations. `visible` = the pill is on the screen (not hidden behind the open panel).
    /// Returns true while something moves in the picture.
    pub fn update(&mut self, dt: f32, visible: bool, hover: bool) -> bool {
        self.now += dt as f64;
        let m = self.mode();
        if m != self.shown {
            self.shown = m;
            self.swap = if visible { 0.0 } else { 1.0 };
        }
        let mut busy = false;
        if self.swap < 1.0 {
            self.swap = (self.swap + dt / 0.19).min(1.0);
            busy = true;
        }
        if self.pop < 1.0 {
            self.pop = (self.pop + dt / 0.24).min(1.0);
            busy = true;
        }
        let want = if self.playing { 1.0 } else { 0.0 };
        let d = want - self.play_t;
        if d.abs() > 0.004 {
            self.play_t += d * (1.0 - (-dt * 14.0).exp());
            busy = true;
        } else {
            self.play_t = want;
        }
        if self.playing && self.shown == Mode::Music {
            self.wave += dt;
        }
        let want = match self.opts.idle_text {
            IdleText::Hover => {
                if hover && self.opts.hover_clock {
                    1.0
                } else {
                    0.0
                }
            }
            _ => 1.0,
        };
        let step = if want > self.text_a { dt / 0.22 } else { dt / 0.15 };
        if (want - self.text_a).abs() > 0.001 {
            self.text_a = if want > self.text_a { (self.text_a + step).min(want) } else { (self.text_a - step).max(want) };
            busy = true;
        } else {
            self.text_a = want;
        }
        busy && visible
    }

    /// The equalizer is moving: the picture changes with every frame.
    pub fn animating(&self) -> bool {
        self.shown == Mode::Music && self.playing && self.opts.equalizer
    }

    /// Something is going to end by itself (the volume bar, the charge sign ...): the interface has to look again soon.
    pub fn pending(&self) -> bool {
        let end = self.done.1.max(self.event.1).max(self.vol_until).max(self.charge_until);
        self.now < end + 0.05
    }

    /// Size (DIP) the pill wants to have.
    pub fn size(&self, hover: bool, pressed: bool) -> (f32, f32) {
        let grow = self.shown == Mode::Idle && hover && self.opts.hover_clock && self.opts.idle_text == IdleText::Hover;
        let mut w = match self.shown {
            Mode::Idle => {
                if grow {
                    152.0
                } else {
                    REST_W
                }
            }
            Mode::Music => self.music_w,
            Mode::Timer => 176.0,
            Mode::Charge => 150.0,
            Mode::Done => self.done_w,
            Mode::Event => 260.0,
            Mode::Vol => 220.0,
        };
        let mut h = H;
        if pressed {
            w *= 0.93;
            h *= 0.88;
        } else if hover && !grow {
            w += 8.0;
            h += 2.0;
        }
        (w, h)
    }

    // ------------------------------------------------------------------ drawing

    fn idle_string(&self) -> String {
        let c = self.clock;
        match self.opts.idle_text {
            IdleText::Date => format!("{}, {} {}", DAYS[(c.weekday % 7) as usize], c.day, MONTHS[((c.month.max(1) - 1) % 12) as usize]),
            _ => format!("{:02}:{:02}", c.hour, c.minute),
        }
    }

    fn bar(&self, i: usize) -> f32 {
        if !self.opts.equalizer {
            return [9.0, 14.0, 6.0, 12.0, 8.0][i];
        }
        let d = 0.5 + 0.09 * i as f32;
        let t = (self.wave - 0.07 * i as f32).max(0.0);
        let ph = (t / d) % 2.0;
        let tri = if ph < 1.0 { ph } else { 2.0 - ph };
        3.5 + 10.5 * tri
    }

    /// The pill content on its own transparent layer. Like in the old XAML it sits in the top 34 DIP of the island, centred
    /// sideways. Returns the layer and where its top left corner goes in the frame, `None` when there is nothing to see.
    /// Opacity of the whole layer is up to the caller; the fade and the growth of a new content are drawn here.
    pub fn layer(&self, fonts: &mut Fonts, s: f32, ix: f32, iy: f32, w: f32, cover: Option<&Pixmap>) -> Option<(Pixmap, i32, i32)> {
        let ca = self.swap;
        if ca <= 0.003 {
            return None;
        }
        let lw = (w.min(380.0 * s).ceil() as u32 + 8).max(8);
        let lh = (40.0 * s).ceil() as u32 + 4;
        let mut layer = Pixmap::new(lw, lh)?;
        let (cxf, cyf) = (ix + w / 2.0, iy + 17.0 * s);
        let (ox, oy) = ((cxf - lw as f32 / 2.0).floor() as i32, (cyf - lh as f32 / 2.0).floor() as i32);
        let z = lerp(0.88, 1.0, ease_out(self.swap));
        self.content(&mut layer, fonts, cxf - ox as f32, cyf - oy as f32, s, z, ca, self.accent, cover);
        Some((layer, ox, oy))
    }

    /// The content comes back (the panel has closed): it fades and grows in again.
    pub fn reveal(&mut self) {
        self.swap = 0.0;
    }

    #[allow(clippy::too_many_arguments)]
    fn content(&self, pm: &mut Pixmap, fonts: &mut Fonts, cx: f32, cy: f32, s: f32, z: f32, a: f32, accent: [u8; 3], cover: Option<&Pixmap>) {
        let k = s * z;
        let al = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        // the letters: white, dark on a light pill
        let paper = if self.dark { DARK } else { [255; 3] };
        let ink = |v: f32| [paper[0], paper[1], paper[2], al(v * a)];
        let rgb = |c: [u8; 3], v: f32| [c[0], c[1], c[2], al(v * a)];
        // a line of text that is vertically centred on the pill
        let base = |px: f32| cy + 0.38 * px;
        match self.shown {
            Mode::Idle => {
                let v = self.text_a * 0.90;
                if v > 0.01 {
                    let px = 12.5 * k;
                    fonts.draw_center(pm, &self.idle_string(), cx, base(px), px, ink(v), true);
                }
            }
            Mode::Music => {
                let cw = self.music_w;
                let left = cx - cw / 2.0 * k;
                // cover (or a note in a pale tile)
                let (tx, ty, ts) = (left + 7.0 * k, cy - 11.0 * k, 22.0 * k);
                if let Some(p) = rrect(tx, ty, ts, ts, 7.0 * k) {
                    fill(pm, &p, ink(0.133), None);
                    match cover {
                        Some(c) => {
                            let sh = Pattern::new(c.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, a, Transform::from_row(z, 0.0, 0.0, z, tx, ty));
                            fill_shader(pm, &p, sh, None);
                        }
                        None => icon_note(pm, tx + ts / 2.0, ty + ts / 2.0, 13.0 * k, ink(0.40)),
                    }
                }
                // title
                let px = 11.5 * k;
                let ta = lerp(0.6, 1.0, self.play_t) * self.pop;
                let shown = fonts.fit(&self.text, px, true, (cw - 78.6) * k);
                fonts.draw(pm, &shown, left + 38.0 * k, base(px), px, ink(ta), true);
                // equalizer / pause mark live at the same place, one fades into the other
                let x0 = left + (cw - 32.6) * k;
                let (bw, gap) = (2.6 * k, 2.4 * k);
                let wa = if self.opts.equalizer { self.play_t } else { 1.0 };
                if wa > 0.01 {
                    for i in 0..5 {
                        let bh = self.bar(i) * k;
                        if let Some(p) = rrect(x0 + i as f32 * (bw + gap), cy - bh / 2.0, bw, bh, bw / 2.0) {
                            let pale = self.dark && 299 * accent[0] as u32 + 587 * accent[1] as u32 + 114 * accent[2] as u32 > 150_000;
                            fill(pm, &p, rgb(if pale { DARK } else { accent }, 0.95 * wa), None);
                        }
                    }
                }
                let pa = 1.0 - wa;
                if pa > 0.01 {
                    let xc = x0 + 11.3 * k;
                    for dx in [-4.5, 1.5] {
                        if let Some(p) = rrect(xc + dx * k, cy - 5.5 * k, 3.0 * k, 11.0 * k, 1.2 * k) {
                            fill(pm, &p, ink(0.90 * pa), None);
                        }
                    }
                }
            }
            Mode::Timer => {
                let px = 12.5 * k;
                let text = format!("{}{}", self.timer_prefix, fmt_time(self.timer.unwrap_or(0)));
                let tw = fonts.measure(&text, 12.5, true);
                let x = cx - (16.0 + 7.0 + tw) / 2.0 * k;
                let o = rgb(ORANGE, 1.0);
                // a stopwatch drawn on a 16 x 16 canvas
                let (ux, uy) = (x, cy - 8.0 * k);
                if let Some(p) = PathBuilder::from_circle(ux + 8.0 * k, uy + 9.0 * k, 6.1 * k) {
                    stroke(pm, &p, o, 1.8 * k, true, None);
                }
                let mut pb = PathBuilder::new();
                pb.move_to(ux + 8.0 * k, uy + 5.5 * k);
                pb.line_to(ux + 8.0 * k, uy + 9.0 * k);
                pb.line_to(ux + 10.5 * k, uy + 10.5 * k);
                pb.move_to(ux + 5.5 * k, uy + 1.0 * k);
                pb.line_to(ux + 10.5 * k, uy + 1.0 * k);
                if let Some(p) = pb.finish() {
                    stroke(pm, &p, o, 1.8 * k, true, None);
                }
                fonts.draw(pm, &text, x + 23.0 * k, base(px), px, ink(1.0), true);
            }
            Mode::Charge => {
                let px = 12.5 * k;
                let text = format!("{}%", self.batt.map(|b| b.percent).unwrap_or(0));
                let tw = fonts.measure(&text, 12.5, true);
                let x = cx - (12.0 + 7.0 + tw) / 2.0 * k;
                // a lightning bolt: 11 x 16 shape fitted to 12 px wide
                let f = 12.0 / 11.0 * k;
                let (bx, by) = (x - 2.5 * f, cy - 8.0 * f);
                let pts = [(9.0, 0.0), (2.5, 9.0), (6.5, 9.0), (6.0, 16.0), (13.5, 6.0), (9.5, 6.0)];
                let mut pb = PathBuilder::new();
                for (i, (px_, py_)) in pts.iter().enumerate() {
                    if i == 0 {
                        pb.move_to(bx + px_ * f, by + py_ * f);
                    } else {
                        pb.line_to(bx + px_ * f, by + py_ * f);
                    }
                }
                pb.close();
                if let Some(p) = pb.finish() {
                    fill(pm, &p, rgb(if self.low { RED } else { GREEN }, 1.0), None);
                }
                fonts.draw(pm, &text, x + 19.0 * k, base(px), px, ink(1.0), true);
            }
            Mode::Done => {
                let px = 12.5 * k;
                let text = if self.done.0.is_empty() { "Готово" } else { self.done.0.as_str() };
                let text = &fonts.fit(text, 12.5, true, DONE_MAX_W - 51.0);
                let tw = fonts.measure(text, 12.5, true);
                let x = cx - (14.0 + 7.0 + tw) / 2.0 * k;
                // a check mark, 12.5 x 9.5 fitted to 14 px wide
                let f = 14.0 / 12.5 * k;
                let (bx, by) = (x - 2.0 * f, cy - 7.75 * f);
                let mut pb = PathBuilder::new();
                pb.move_to(bx + 2.0 * f, by + 8.0 * f);
                pb.line_to(bx + 6.5 * f, by + 12.5 * f);
                pb.line_to(bx + 14.5 * f, by + 3.0 * f);
                if let Some(p) = pb.finish() {
                    stroke(pm, &p, rgb(GREEN, 1.0), 2.6 * k, true, None);
                }
                fonts.draw(pm, text, x + 21.0 * k, base(px), px, ink(1.0), true);
            }
            Mode::Event => {
                let px = 12.0 * k;
                let text = fonts.fit(&self.event.0, 12.0, true, 216.0);
                let tw = fonts.measure(&text, 12.0, true);
                let x = cx - (15.0 + 8.0 + tw) / 2.0 * k;
                // a bell on a 24 x 24 view box shown 15 px big
                let f = 15.0 / 24.0 * k;
                let (ux, uy) = (x, cy - 7.5 * k);
                let p = |vx: f32, vy: f32| (ux + vx * f, uy + vy * f);
                let mut pb = PathBuilder::new();
                let (a0, a1) = (p(18.0, 8.0), p(18.0, 4.686));
                pb.move_to(a0.0, a0.1);
                pb.cubic_to(a1.0, a1.1, p(15.314, 2.0).0, p(15.314, 2.0).1, p(12.0, 2.0).0, p(12.0, 2.0).1);
                pb.cubic_to(p(8.686, 2.0).0, p(8.686, 2.0).1, p(6.0, 4.686).0, p(6.0, 4.686).1, p(6.0, 8.0).0, p(6.0, 8.0).1);
                pb.cubic_to(p(6.0, 15.0).0, p(6.0, 15.0).1, p(3.0, 17.0).0, p(3.0, 17.0).1, p(3.0, 17.0).0, p(3.0, 17.0).1);
                pb.line_to(p(21.0, 17.0).0, p(21.0, 17.0).1);
                pb.cubic_to(p(21.0, 17.0).0, p(21.0, 17.0).1, p(18.0, 15.0).0, p(18.0, 15.0).1, p(18.0, 8.0).0, p(18.0, 8.0).1);
                pb.move_to(p(13.73, 21.0).0, p(13.73, 21.0).1);
                pb.quad_to(p(12.0, 23.0).0, p(12.0, 23.0).1, p(10.27, 21.0).0, p(10.27, 21.0).1);
                if let Some(path) = pb.finish() {
                    stroke(pm, &path, rgb(ORANGE, 1.0), 2.0 * f, true, None);
                }
                fonts.draw(pm, &text, x + 23.0 * k, base(px), px, ink(1.0), true);
            }
            Mode::Vol => {
                let x = cx - (16.0 + 9.0 + 130.0) / 2.0 * k;
                // a speaker on a 24 x 24 view box shown 16 px big
                let f = 16.0 / 24.0 * k;
                let (ux, uy) = (x, cy - 8.0 * k);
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
                    fill(pm, &path, ink(1.0), None);
                }
                let mut pb = PathBuilder::new();
                if self.muted {
                    pb.move_to(p(15.0, 9.5).0, p(15.0, 9.5).1);
                    pb.line_to(p(20.0, 14.5).0, p(20.0, 14.5).1);
                    pb.move_to(p(20.0, 9.5).0, p(20.0, 9.5).1);
                    pb.line_to(p(15.0, 14.5).0, p(15.0, 14.5).1);
                } else {
                    pb.move_to(p(15.5, 8.5).0, p(15.5, 8.5).1);
                    pb.quad_to(p(18.36, 12.0).0, p(18.36, 12.0).1, p(15.5, 15.5).0, p(15.5, 15.5).1);
                    pb.move_to(p(18.5, 5.5).0, p(18.5, 5.5).1);
                    pb.quad_to(p(24.05, 12.0).0, p(24.05, 12.0).1, p(18.5, 18.5).0, p(18.5, 18.5).1);
                }
                if let Some(path) = pb.finish() {
                    let col = if self.muted { rgb(RED, 1.0) } else { ink(1.0) };
                    stroke(pm, &path, col, 2.0 * f, true, None);
                }
                // the bar
                let (bx, bw, bh) = (x + 25.0 * k, 130.0 * k, 5.0 * k);
                if let Some(p) = rrect(bx, cy - bh / 2.0, bw, bh, bh / 2.0) {
                    fill(pm, &p, ink(0.20), None);
                }
                let fw = if self.muted { 0.0 } else { bw * self.vol };
                if fw > 0.5 {
                    if let Some(p) = rrect(bx, cy - bh / 2.0, fw.max(bh), bh, bh / 2.0) {
                        fill(pm, &p, ink(0.96), None);
                    }
                }
            }
        }
    }
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// "m:ss" (no hours: a timer longer than an hour just shows many minutes, like the PowerShell version).
pub(crate) fn fmt_time(sec: u32) -> String {
    format!("{}:{:02}", sec / 60, sec % 60)
}
