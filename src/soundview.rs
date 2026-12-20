//! The "Звук" tab: the volume of Windows and one slider for every program that makes sound (the Windows volume mixer).
//!
//! Platform independent: the Windows layer sends the list of programs (`MixItem`) every 700 ms while the tab is open and
//! carries out the `MixCmd`s this module produces. The layout, the colours, the animations (rows that pop in and slide out,
//! sliders that thicken, the muted look) come from the PowerShell island.

use crate::draw::*;
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::widgets::*;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

/// The area of the tab (DIP): the section of the old island (margin 26, 62, 26, 22 in a panel of 660 x 520).
pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

// Segoe UI as WPF lays it out
const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

// ---- layout, from the top left corner of the section ----
const LABEL_H: f32 = 10.5 * LINE;
const MASTER_Y: f32 = LABEL_H + 8.0;
const MASTER_H: f32 = 66.0;
const LABEL2_Y: f32 = MASTER_Y + MASTER_H + 14.0;
const LIST_Y: f32 = LABEL2_Y + LABEL_H + 8.0;
const LIST_H: f32 = H - LIST_Y;
const ROW_H: f32 = 56.0;
/// a row and the gap under it
const ROW_STEP: f32 = ROW_H + 8.0;
/// how far a notch of the wheel scrolls the list (WPF: three lines of 16)
const WHEEL_STEP: f32 = 48.0;

/// the mute button and the slider of the Windows volume
const M_BTN: Rect4 = (15.0, MASTER_Y + 13.0, 40.0, 40.0);
const M_SLIDER: Rect4 = (93.0, MASTER_Y + 19.0, 420.0, 28.0);
const M_PCT_RIGHT: f32 = 589.0;

/// inside a row: the plate with the letter, the texts, the slider, the percent, the mute button
const R_PLATE: Rect4 = (13.0, 10.0, 36.0, 36.0);
const R_TEXT_X: f32 = 61.0;
const R_TEXT_W: f32 = 148.0;
const R_SLIDER: Rect4 = (236.0, 14.0, 248.0, 28.0);
const R_PCT_RIGHT: f32 = 549.0;
const R_BTN: Rect4 = (559.0, 11.0, 34.0, 34.0);

const PLATES: [[u8; 3]; 8] = [[255, 69, 58], [255, 159, 10], [48, 209, 88], [90, 200, 250], [10, 132, 255], [191, 90, 242], [255, 55, 95], [172, 142, 104]];
const GREEN: [u8; 4] = [48, 209, 88, 255];
const RED: [u8; 4] = [255, 69, 58, 255];
const INK: [u8; 4] = [255, 255, 255, 242];

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// One program that makes sound, as the Windows layer reports it (all its sessions merged).
#[derive(Clone, Debug, PartialEq)]
pub struct MixItem {
    /// name of the process ("" for the sounds of Windows itself)
    pub name: String,
    pub vol: f32,
    pub muted: bool,
    /// plays right now
    pub active: bool,
    pub system: bool,
}

impl MixItem {
    /// What tells one program from another: the name in lower case.
    pub fn key(&self) -> String {
        if self.system {
            "#sys".to_string()
        } else {
            self.name.to_lowercase()
        }
    }
}

/// One audio session as Windows has it (a program may have several).
#[derive(Clone, Debug, PartialEq)]
pub struct RawSession {
    /// name of the process ("" for the sounds of Windows)
    pub name: String,
    pub system: bool,
    pub vol: f32,
    pub muted: bool,
    pub active: bool,
}

/// One row per program (all its sessions merged: the loudest volume, muted only if all are muted, active if one is).
/// Sorted like the old island: programs before the sounds of Windows, the ones that play first, then by name.
pub fn merge(raw: &[RawSession]) -> Vec<MixItem> {
    let mut out: Vec<MixItem> = Vec::new();
    for r in raw {
        if !r.system && r.name.is_empty() {
            continue;
        }
        let it = MixItem { name: if r.system { String::new() } else { r.name.clone() }, vol: r.vol.clamp(0.0, 1.0), muted: r.muted, active: r.active, system: r.system };
        match out.iter_mut().find(|o| o.key() == it.key()) {
            Some(o) => {
                o.vol = o.vol.max(it.vol);
                o.muted &= it.muted;
                o.active |= it.active;
            }
            None => out.push(it),
        }
    }
    out.sort_by(|a, b| a.system.cmp(&b.system).then(b.active.cmp(&a.active)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// A command for the Windows layer. `name` = process name ("" = sounds of Windows).
#[derive(Clone, Debug, PartialEq)]
pub enum MixCmd {
    Volume(String, f32),
    Mute(String, bool),
}

/// What the pointer is over in this tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SndHit {
    MasterMute,
    MasterSlider,
    RowSlider(usize),
    RowMute(usize),
}

/// What the tab asks the rest of the island to do.
#[derive(Clone, Debug, PartialEq)]
pub enum SndEvent {
    /// a new volume of Windows (and whether the slider should glide there)
    Master(f32, bool),
    /// the mute button of Windows
    ToggleMute,
    /// something for one program
    Mix(MixCmd),
}

/// The volume of Windows as the rest of the island knows it.
#[derive(Clone, Copy, Debug)]
pub struct Master {
    /// where the slider is
    pub frac: f32,
    /// the number under it
    pub vol: f32,
    pub muted: bool,
}

#[derive(Clone, PartialEq, Debug)]
enum Drag {
    Master,
    Row(String),
}

/// The name a program is shown under.
pub fn label_of(name: &str, system: bool) -> String {
    if system {
        return "Системные звуки".to_string();
    }
    let known = match name.to_lowercase().as_str() {
        "chrome" => "Google Chrome",
        "msedge" => "Microsoft Edge",
        "firefox" => "Firefox",
        "opera" => "Opera",
        "opera_gx" => "Opera GX",
        "brave" => "Brave",
        "browser" | "yandex" => "Яндекс Браузер",
        "vivaldi" => "Vivaldi",
        "spotify" => "Spotify",
        "discord" => "Discord",
        "telegram" => "Telegram",
        "vlc" => "VLC",
        "steam" => "Steam",
        "obs64" => "OBS Studio",
        "zoom" => "Zoom",
        "teams" | "ms-teams" => "Teams",
        "wmplayer" => "Проигрыватель Windows",
        "яндекс музыка" | "yandexmusic" => "Яндекс Музыка",
        "applemusic" => "Apple Music",
        "itunes" => "iTunes",
        "whatsapp" => "WhatsApp",
        "skype" => "Skype",
        "code" => "VS Code",
        "epicgameslauncher" => "Epic Games",
        "javaw" => "Minecraft",
        "gta5" => "GTA V",
        "cs2" => "Counter-Strike 2",
        "dota2" => "Dota 2",
        "valorant-win64-shipping" => "Valorant",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "?".to_string(),
    }
}

struct Row {
    key: String,
    name: String,
    label: String,
    letter: String,
    plate: [u8; 3],
    system: bool,
    /// the number shown (what Windows has, or what the user has just set)
    vol: f32,
    /// where the slider is (it glides when Windows changes the volume)
    shown: Tween,
    muted: bool,
    /// opacity of the slider: 1, or 0.4 while the program is muted
    mute_a: Tween,
    active: bool,
    init: bool,
    sl: Slider,
    btn: Btn,
    /// the row appears (opacity, slide up) and leaves (opacity, slide to the right)
    alpha: Tween,
    dy: Tween,
    dx: Tween,
    /// seconds since the row was told to leave
    gone: Option<f32>,
    /// the user has just changed it: what Windows reports for a moment is not newer than that
    hold: f32,
    last_sent: f32,
}

impl Row {
    fn new(it: &MixItem, index: usize) -> Row {
        let label = label_of(&it.name, it.system);
        let sum: u32 = label.encode_utf16().map(|u| u as u32).sum();
        let letter = if it.system { "♪".to_string() } else { label.chars().next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default() };
        let delay = (0.034 * index as f32).min(0.42);
        let mut alpha = Tween::new(0.0);
        alpha.go_after(1.0, 0.32, delay, Ease::Linear);
        let mut dy = Tween::new(8.0);
        dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
        Row {
            key: it.key(),
            name: it.name.clone(),
            label,
            letter,
            plate: PLATES[(sum % 8) as usize],
            system: it.system,
            vol: it.vol,
            shown: Tween::new(0.0),
            muted: false,
            mute_a: Tween::new(1.0),
            active: false,
            init: false,
            sl: Slider::new(),
            btn: Btn::new(),
            alpha,
            dy,
            dx: Tween::new(0.0),
            gone: None,
            hold: 0.0,
            last_sent: -1.0,
        }
    }

    fn set_muted(&mut self, m: bool) {
        self.muted = m;
        self.mute_a.go(if m { 0.4 } else { 1.0 }, 0.22, Ease::Linear);
    }

    fn update(&mut self, it: &MixItem, dragging: bool) {
        if self.hold <= 0.0 && !dragging {
            if !self.init || (self.shown.target() - it.vol).abs() > 0.006 {
                if self.init {
                    self.shown.go(it.vol, 0.17, Ease::CubicOut);
                } else {
                    self.shown.set(it.vol);
                }
            }
            self.vol = it.vol;
            if it.muted != self.muted {
                self.set_muted(it.muted);
            }
        }
        self.init = true;
        self.active = it.active;
    }

    fn leave(&mut self) {
        self.gone = Some(0.0);
        self.alpha.go(0.0, 0.17, Ease::Linear);
        self.dx.go(14.0, 0.17, Ease::CubicOut);
    }

    /// The user changed the volume: the slider is where he put it, the program is un-muted.
    fn user_volume(&mut self, v: f32, glide: bool, out: &mut Vec<SndEvent>) {
        if glide {
            self.shown.go(v, 0.17, Ease::CubicOut);
        } else {
            self.shown.set(v);
        }
        self.vol = v;
        self.hold = 1.2;
        if (v - self.last_sent).abs() > 0.0005 {
            self.last_sent = v;
            out.push(SndEvent::Mix(MixCmd::Volume(self.name.clone(), v)));
        }
        if self.muted && v > 0.0 {
            out.push(SndEvent::Mix(MixCmd::Mute(self.name.clone(), false)));
            self.set_muted(false);
        }
    }
}

pub struct SoundView {
    rows: Vec<Row>,
    /// the first list of programs has arrived (before that the tab does not say "nothing plays")
    ready: bool,
    scroll: f32,
    m_sl: Slider,
    m_btn: Btn,
    /// bubble of the master slider: place (DIP from the left of the slider) and the fraction under the pointer
    m_tip: (f32, f32),
    drag: Option<Drag>,
    events: Vec<SndEvent>,
}

impl Default for SoundView {
    fn default() -> Self {
        SoundView::new()
    }
}

impl SoundView {
    pub fn new() -> SoundView {
        SoundView { rows: Vec::new(), ready: false, scroll: 0.0, m_sl: Slider::new(), m_btn: Btn::new(), m_tip: (0.0, 0.0), drag: None, events: Vec::new() }
    }

    /// The list of programs that make sound. New ones pop in, the ones that have gone slide out, the others are updated.
    pub fn receive(&mut self, items: &[MixItem]) {
        self.ready = true;
        let mut seen: Vec<String> = Vec::with_capacity(items.len());
        for it in items {
            let key = it.key();
            seen.push(key.clone());
            let dragging = matches!(&self.drag, Some(Drag::Row(k)) if *k == key);
            match self.rows.iter_mut().find(|r| r.key == key && r.gone.is_none()) {
                Some(r) => r.update(it, dragging),
                None => {
                    let mut r = Row::new(it, self.rows.len());
                    r.update(it, false);
                    // a muted program comes with a muted look at once
                    self.rows.push(r);
                }
            }
        }
        for r in self.rows.iter_mut() {
            if r.gone.is_none() && !seen.contains(&r.key) {
                r.leave();
            }
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// Something is on the screen already (the platform has answered at least once).
    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn rows(&self) -> usize {
        self.rows.iter().filter(|r| r.gone.is_none()).count()
    }

    fn max_scroll(&self) -> f32 {
        (self.rows.len() as f32 * ROW_STEP - LIST_H).max(0.0)
    }

    /// Where a fraction (0..1) of the slider of the Windows volume is, in DIP of the section (for tests and the preview).
    pub fn master_slider_at(f: f32) -> (f32, f32) {
        (M_SLIDER.0 + M_SLIDER.2 * f, M_SLIDER.1 + M_SLIDER.3 / 2.0)
    }

    /// The middle of the mute button of Windows.
    pub fn master_mute_at() -> (f32, f32) {
        (M_BTN.0 + M_BTN.2 / 2.0, M_BTN.1 + M_BTN.3 / 2.0)
    }

    /// Where a fraction of the slider of row `i` is now (the scroll is counted).
    pub fn row_slider_at(&self, i: usize, f: f32) -> (f32, f32) {
        (R_SLIDER.0 + R_SLIDER.2 * f, LIST_Y + i as f32 * ROW_STEP - self.scroll + R_SLIDER.1 + R_SLIDER.3 / 2.0)
    }

    /// The middle of the mute button of row `i`.
    pub fn row_mute_at(&self, i: usize) -> (f32, f32) {
        (R_BTN.0 + R_BTN.2 / 2.0, LIST_Y + i as f32 * ROW_STEP - self.scroll + R_BTN.1 + R_BTN.3 / 2.0)
    }

    /// The tab is left: no drag goes on, nothing is waiting to be sent.
    pub fn leave(&mut self) {
        self.drag = None;
        self.events.clear();
    }

    pub fn take_events(&mut self) -> Vec<SndEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn dragging_master(&self) -> bool {
        self.drag == Some(Drag::Master)
    }

    /// What is at (x, y), in DIP from the top left corner of the section.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<SndHit> {
        if inside(M_BTN, x, y) {
            return Some(SndHit::MasterMute);
        }
        if inside(M_SLIDER, x, y) {
            return Some(SndHit::MasterSlider);
        }
        if y >= LIST_Y && y < H && x >= 0.0 && x < W {
            let ly = y - LIST_Y + self.scroll;
            let i = (ly / ROW_STEP).floor() as usize;
            let ry = ly - i as f32 * ROW_STEP;
            if let Some(r) = self.rows.get(i) {
                if ry < ROW_H && r.gone.is_none() {
                    if inside(R_SLIDER, x, ry) {
                        return Some(SndHit::RowSlider(i));
                    }
                    if inside(R_BTN, x, ry) {
                        return Some(SndHit::RowMute(i));
                    }
                }
            }
        }
        None
    }

    /// The button went down on `h`; `x` is the pointer (DIP in the section).
    pub fn press(&mut self, h: SndHit, x: f32) {
        match h {
            SndHit::MasterSlider => {
                self.drag = Some(Drag::Master);
                self.drag_to(x);
            }
            SndHit::RowSlider(i) => {
                if let Some(r) = self.rows.get(i) {
                    self.drag = Some(Drag::Row(r.key.clone()));
                    self.drag_to(x);
                }
            }
            _ => {}
        }
    }

    /// The pointer moved while a slider is held.
    pub fn drag_to(&mut self, x: f32) {
        match self.drag.clone() {
            Some(Drag::Master) => {
                let f = ((x - M_SLIDER.0) / M_SLIDER.2).clamp(0.0, 1.0);
                self.m_tip = ((x - M_SLIDER.0 - 25.0).clamp(0.0, M_SLIDER.2 - 50.0), f);
                // whole percents, so Windows is not flooded
                self.events.push(SndEvent::Master((f * 100.0).round() / 100.0, false));
            }
            Some(Drag::Row(key)) => {
                let f = ((x - R_SLIDER.0) / R_SLIDER.2).clamp(0.0, 1.0);
                let v = (f * 100.0).round() / 100.0;
                let mut out = Vec::new();
                if let Some(r) = self.rows.iter_mut().find(|r| r.key == key && r.gone.is_none()) {
                    r.user_volume(v, false, &mut out);
                }
                self.events.extend(out);
            }
            None => {}
        }
    }

    /// The button went up.
    pub fn release(&mut self) {
        self.drag = None;
    }

    /// A click (the button went down and up on `h`).
    pub fn click(&mut self, h: SndHit) {
        match h {
            SndHit::MasterMute => self.events.push(SndEvent::ToggleMute),
            SndHit::RowMute(i) => {
                if let Some(r) = self.rows.get_mut(i) {
                    if r.gone.is_some() {
                        return;
                    }
                    let m = !r.muted;
                    r.set_muted(m);
                    r.hold = 1.2;
                    self.events.push(SndEvent::Mix(MixCmd::Mute(r.name.clone(), m)));
                }
            }
            _ => {}
        }
    }

    /// The wheel at (x, y): over a slider it moves the slider (3 % a notch for Windows, 4 % for a program), over the list it
    /// scrolls. Returns false when the wheel is none of this tab's business.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32, master: f32) -> bool {
        match self.hit_test(x, y) {
            Some(SndHit::MasterSlider) => {
                self.events.push(SndEvent::Master((master + 0.03 * notches).clamp(0.0, 1.0), true));
                true
            }
            Some(SndHit::RowSlider(i)) => {
                let mut out = Vec::new();
                if let Some(r) = self.rows.get_mut(i) {
                    let v = (r.vol + 0.04 * notches).clamp(0.0, 1.0);
                    r.user_volume(v, true, &mut out);
                }
                self.events.extend(out);
                true
            }
            _ => {
                if y >= LIST_Y && y < H && x >= 0.0 && x < W {
                    self.scroll = (self.scroll - notches * WHEEL_STEP).clamp(0.0, self.max_scroll());
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Moves the animations. `hover` is what the pointer is over, `down` what the button went down on. Returns true while
    /// something moves.
    pub fn step(&mut self, dt: f32, hover: Option<SndHit>, down: Option<SndHit>) -> bool {
        let mut busy = false;
        self.m_sl.update(hover == Some(SndHit::MasterSlider), self.drag == Some(Drag::Master), false);
        let over = hover == Some(SndHit::MasterMute);
        self.m_btn.update(Kind::Ico, over, over && down == Some(SndHit::MasterMute));
        busy |= self.m_sl.step(dt);
        busy |= self.m_btn.step(dt);
        for (i, r) in self.rows.iter_mut().enumerate() {
            let drag = matches!(&self.drag, Some(Drag::Row(k)) if *k == r.key);
            r.sl.update(hover == Some(SndHit::RowSlider(i)), drag, false);
            let over = hover == Some(SndHit::RowMute(i));
            r.btn.update(Kind::Ico, over, over && down == Some(SndHit::RowMute(i)));
            busy |= r.sl.step(dt);
            busy |= r.btn.step(dt);
            for t in [&mut r.shown, &mut r.mute_a, &mut r.alpha, &mut r.dy, &mut r.dx] {
                busy |= t.step(dt);
            }
            if r.hold > 0.0 {
                r.hold -= dt;
            }
            if let Some(t) = r.gone.as_mut() {
                *t += dt;
                busy = true;
            }
        }
        // a row that has slid out is taken away (the rows under it jump up)
        let before = self.rows.len();
        self.rows.retain(|r| r.gone.map_or(true, |t| t < 0.2));
        if self.rows.len() != before {
            self.scroll = self.scroll.clamp(0.0, self.max_scroll());
            busy = true;
        }
        busy
    }

    /// What the tab looks like (it is drawn again when this changes).
    pub fn key(&self, m: Master) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.ready, q(self.scroll / 4.0), q(m.frac), (m.vol * 100.0).round() as i32, m.muted).hash(&mut h);
        let sl = |s: &Slider, h: &mut std::collections::hash_map::DefaultHasher| (q(s.th.v), q(s.knob_a.v), q(s.knob_s.v), q(s.tip_a.v)).hash(h);
        sl(&self.m_sl, &mut h);
        (q(self.m_btn.hov.v), q(self.m_btn.sc.v), q(self.m_tip.0 / 8.0), (self.m_tip.1 * 100.0).round() as i32).hash(&mut h);
        for r in &self.rows {
            (r.key.as_str(), q(r.shown.v), (r.vol * 100.0).round() as i32, r.muted, r.active, q(r.mute_a.v)).hash(&mut h);
            (q(r.alpha.v), q(r.dy.v), q(r.dx.v), q(r.btn.hov.v), q(r.btn.sc.v)).hash(&mut h);
            sl(&r.sl, &mut h);
        }
        h.finish()
    }

    /// The whole tab on a picture of `W x H` DIP (`s` pixels per DIP).
    pub fn draw(&self, fonts: &mut Fonts, s: f32, m: Master) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round().max(1.0) as u32, (H * s).round().max(1.0) as u32).expect("pixmap");
        let label = white(0.5);
        fonts.draw(&mut pm, "ОБЩАЯ ГРОМКОСТЬ WINDOWS", 2.0 * s, ASC * 10.5 * s, 10.5 * s, label, true);

        // ---- the volume of Windows: a pale card with the mute button, the slider and the number
        if let Some(p) = rrect(0.0, MASTER_Y * s, W * s, MASTER_H * s, 22.0 * s) {
            fill(&mut pm, &p, [255, 255, 255, 20], None);
        }
        if let Some(p) = rrect(0.5 * s, (MASTER_Y + 0.5) * s, (W - 1.0) * s, (MASTER_H - 1.0) * s, 21.5 * s) {
            stroke(&mut pm, &p, [255, 255, 255, 28], s, false, None);
        }
        icon_button(&mut pm, s, M_BTN, self.m_btn, 28.0 / 255.0, 12.0);
        speaker(&mut pm, s, M_BTN.0 + M_BTN.2 / 2.0, M_BTN.1 + M_BTN.3 / 2.0, 20.0, self.m_btn.sc.v, m.muted);
        let tip = format!("{}%", (self.m_tip.1 * 100.0).round() as i32);
        draw_slider(&mut pm, fonts, s, M_SLIDER, m.frac, self.m_sl, self.m_tip, &tip, 1.0);
        let cy = MASTER_Y + MASTER_H / 2.0;
        fonts.draw_right(&mut pm, &format!("{}%", (m.vol * 100.0).round() as i32), M_PCT_RIGHT * s, (cy - 15.0 * LINE / 2.0 + ASC * 15.0) * s, 15.0 * s, white(1.0), true);

        // ---- the programs
        fonts.draw(&mut pm, "ПРИЛОЖЕНИЯ · ГРОМКОСТЬ У КАЖДОГО СВОЯ", 2.0 * s, (LABEL2_Y + ASC * 10.5) * s, 10.5 * s, label, true);
        let mut list = Pixmap::new((W * s).round().max(1.0) as u32, (LIST_H * s).round().max(1.0) as u32).expect("pixmap");
        if self.ready && self.rows.is_empty() {
            let total_lines = 2.0;
            let top = (LIST_H - (38.0 * LINE + 6.0 + total_lines * 12.0 * LINE)) / 2.0;
            fonts.draw_center(&mut list, "♪", W / 2.0 * s, (top + ASC * 38.0) * s, 38.0 * s, white(48.0 / 255.0), false);
            let lines = fonts.wrap("Пока ни одно приложение не выдаёт звук. Включи музыку или видео — оно появится здесь", 12.0 * s, false, 300.0 * s, 4);
            for (k, l) in lines.iter().enumerate() {
                fonts.draw_center(&mut list, l, W / 2.0 * s, (top + 38.0 * LINE + 6.0 + k as f32 * 12.0 * LINE + ASC * 12.0) * s, 12.0 * s, white(0.5), false);
            }
        }
        for (i, r) in self.rows.iter().enumerate() {
            let y = i as f32 * ROW_STEP - self.scroll;
            if y + ROW_H < 0.0 || y > LIST_H {
                continue;
            }
            let a = r.alpha.v.clamp(0.0, 1.0);
            if a < 0.003 {
                continue;
            }
            let moving = a < 0.997 || r.dy.v.abs() > 0.01 || r.dx.v.abs() > 0.01;
            if !moving {
                draw_row(fonts, &mut list, s, r, y);
            } else if let Some(mut tmp) = Pixmap::new((W * s).round().max(1.0) as u32, (ROW_H * s).ceil().max(1.0) as u32) {
                draw_row(fonts, &mut tmp, s, r, 0.0);
                let paint = PixmapPaint { opacity: a, ..PixmapPaint::default() };
                list.draw_pixmap((r.dx.v * s).round() as i32, ((y + r.dy.v) * s).round() as i32, tmp.as_ref(), &paint, Transform::identity(), None);
            }
        }
        pm.draw_pixmap(0, (LIST_Y * s).round() as i32, list.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        pm
    }
}

/// The speaker of a mute button: `size` DIP of a 24 x 24 picture, centred at (cx, cy), grown by the button (`k`).
fn speaker(pm: &mut Pixmap, s: f32, cx: f32, cy: f32, size: f32, k: f32, muted: bool) {
    let f = size / 24.0 * k * s;
    icon_speaker24(pm, cx * s - 12.0 * f, cy * s - 12.0 * f, f, muted, INK, INK, RED);
}

/// One row; `y0` is its top in DIP on `pm`.
fn draw_row(fonts: &mut Fonts, pm: &mut Pixmap, s: f32, r: &Row, y0: f32) {
    if let Some(p) = rrect(0.0, y0 * s, W * s, ROW_H * s, 20.0 * s) {
        fill(pm, &p, [255, 255, 255, 20], None);
    }
    if let Some(p) = rrect(0.5 * s, (y0 + 0.5) * s, (W - 1.0) * s, (ROW_H - 1.0) * s, 19.5 * s) {
        stroke(pm, &p, [255, 255, 255, 28], s, false, None);
    }
    // the plate with the first letter (a note for the sounds of Windows)
    if let Some(p) = rrect(R_PLATE.0 * s, (y0 + R_PLATE.1) * s, R_PLATE.2 * s, R_PLATE.3 * s, 11.0 * s) {
        fill(pm, &p, [r.plate[0], r.plate[1], r.plate[2], 255], None);
    }
    fonts.draw_center(pm, &r.letter, (R_PLATE.0 + R_PLATE.2 / 2.0) * s, (y0 + R_PLATE.1 + (R_PLATE.3 - 16.0 * LINE) / 2.0 + ASC * 16.0) * s, 16.0 * s, white(1.0), true);
    // the name and what the program does, together in the middle of the row
    let stack = 13.0 * LINE + 2.0 + 10.5 * LINE;
    let top = y0 + ROW_H / 2.0 - stack / 2.0;
    let name = fonts.fit(&r.label, 13.0 * s, true, R_TEXT_W * s);
    fonts.draw(pm, &name, R_TEXT_X * s, (top + ASC * 13.0) * s, 13.0 * s, white(1.0), true);
    let (status, col) = if r.system {
        ("Звуки Windows", white(160.0 / 255.0))
    } else if r.active {
        ("Сейчас играет", GREEN)
    } else {
        ("Тихо", white(112.0 / 255.0))
    };
    fonts.draw(pm, status, R_TEXT_X * s, (top + 13.0 * LINE + 2.0 + ASC * 10.5) * s, 10.5 * s, col, false);
    // slider, number, mute button
    draw_slider(pm, fonts, s, (R_SLIDER.0, y0 + R_SLIDER.1, R_SLIDER.2, R_SLIDER.3), r.shown.v, r.sl, (0.0, 0.0), "", r.mute_a.v);
    fonts.draw_right(pm, &format!("{}%", (r.vol * 100.0).round() as i32), R_PCT_RIGHT * s, (y0 + ROW_H / 2.0 - 13.0 * LINE / 2.0 + ASC * 13.0) * s, 13.0 * s, white(1.0), true);
    let btn = (R_BTN.0, y0 + R_BTN.1, R_BTN.2, R_BTN.3);
    icon_button(pm, s, btn, r.btn, 34.0 / 255.0, 12.0);
    speaker(pm, s, btn.0 + btn.2 / 2.0, btn.1 + btn.3 / 2.0, 17.0, r.btn.sc.v, r.muted);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    fn item(name: &str, vol: f32, muted: bool, active: bool) -> MixItem {
        MixItem { name: name.to_string(), vol, muted, active, system: false }
    }

    fn sys(vol: f32) -> MixItem {
        MixItem { name: String::new(), vol, muted: false, active: false, system: true }
    }

    /// run the animations for `secs`
    fn run(v: &mut SoundView, secs: f32) {
        let mut t = 0.0;
        while t < secs {
            v.step(1.0 / 60.0, None, None);
            t += 1.0 / 60.0;
        }
    }

    /// the middle of a row's slider on the section
    fn slider_at(i: usize, f: f32) -> (f32, f32) {
        (R_SLIDER.0 + R_SLIDER.2 * f, LIST_Y + i as f32 * ROW_STEP + R_SLIDER.1 + 14.0)
    }

    #[test]
    fn names_are_made_nice() {
        assert_eq!(label_of("chrome", false), "Google Chrome");
        assert_eq!(label_of("Spotify", false), "Spotify");
        assert_eq!(label_of("яндекс музыка", false), "Яндекс Музыка");
        assert_eq!(label_of("notepad", false), "Notepad");
        assert_eq!(label_of("", true), "Системные звуки");
        assert_eq!(label_of("", false), "?");
    }

    fn raw(name: &str, vol: f32, muted: bool, active: bool) -> RawSession {
        RawSession { name: name.to_string(), system: false, vol, muted, active }
    }

    #[test]
    fn sessions_are_merged_per_program_and_sorted() {
        let list = merge(&[
            raw("Zoom", 0.4, true, false),
            raw("chrome", 0.3, true, false),
            RawSession { name: String::new(), system: true, vol: 1.0, muted: false, active: false },
            raw("Chrome", 0.9, false, true),
            raw("", 0.5, false, true),
            raw("alpha", 0.1, true, false),
        ]);
        let names: Vec<(&str, bool)> = list.iter().map(|i| (i.name.as_str(), i.system)).collect();
        // the one that plays first, then by name, the sounds of Windows last; a session without a name is dropped
        assert_eq!(names, vec![("chrome", false), ("alpha", false), ("Zoom", false), ("", true)]);
        // chrome: two sessions, the louder one counts, one of them is not muted, one plays
        assert_eq!(list[0], MixItem { name: "chrome".into(), vol: 0.9, muted: false, active: true, system: false });
        // muted only when all its sessions are
        assert!(list[1].muted && list[2].muted);
    }

    #[test]
    fn the_layout_matches_the_old_island() {
        // the card of the volume of Windows is 66 high, the list starts under the second label and fills the rest
        assert!((MASTER_H - 66.0).abs() < 1e-4);
        assert!((LIST_Y - 123.93).abs() < 0.01);
        assert!((LIST_H - 312.07).abs() < 0.01);
        // the middle of the slider column: the 420 px slider sits in the middle of a 468 px column
        assert!((M_SLIDER.0 + M_SLIDER.2 / 2.0 - (15.0 + 54.0 + 234.0)).abs() < 1e-4);
        // a row: its slider is in the middle of the 286 px column
        assert!((R_SLIDER.0 + R_SLIDER.2 / 2.0 - (217.0 + 143.0)).abs() < 1e-4);
    }

    #[test]
    fn rows_come_and_go() {
        let mut v = SoundView::new();
        assert!(!v.ready());
        v.receive(&[item("chrome", 0.5, false, true), sys(1.0)]);
        assert!(v.ready());
        assert_eq!(v.rows(), 2);
        run(&mut v, 0.6);
        // the same list again changes nothing; a program that has gone slides out and is taken away after 200 ms
        v.receive(&[item("Chrome", 0.5, false, true)]);
        assert_eq!(v.rows(), 1);
        assert_eq!(v.rows.len(), 2);
        run(&mut v, 0.25);
        assert_eq!(v.rows.len(), 1);
        // it can come back
        v.receive(&[item("chrome", 0.5, false, true), sys(0.3)]);
        assert_eq!(v.rows(), 2);
    }

    #[test]
    fn the_slider_glides_to_what_windows_says() {
        let mut v = SoundView::new();
        v.receive(&[item("vlc", 0.2, false, false)]);
        assert!((v.rows[0].shown.v - 0.2).abs() < 1e-5, "the first reading puts the slider there at once");
        v.receive(&[item("vlc", 0.8, false, false)]);
        run(&mut v, 0.05);
        let mid = v.rows[0].shown.v;
        assert!(mid > 0.2 && mid < 0.8);
        run(&mut v, 0.3);
        assert!((v.rows[0].shown.v - 0.8).abs() < 1e-4);
        // a change smaller than 0.6 % is not worth moving for
        v.receive(&[item("vlc", 0.803, false, false)]);
        assert!((v.rows[0].shown.target() - 0.8).abs() < 1e-5);
    }

    #[test]
    fn a_muted_program_looks_dim_until_it_is_un_muted() {
        let mut v = SoundView::new();
        v.receive(&[item("vlc", 0.5, true, false)]);
        run(&mut v, 0.3);
        assert!((v.rows[0].mute_a.v - 0.4).abs() < 1e-4);
        v.receive(&[item("vlc", 0.5, false, false)]);
        run(&mut v, 0.3);
        assert!((v.rows[0].mute_a.v - 1.0).abs() < 1e-4);
    }

    #[test]
    fn hit_testing_follows_the_scroll() {
        let mut v = SoundView::new();
        let items: Vec<MixItem> = (0..8).map(|i| item(&format!("app{}", i), 0.5, false, false)).collect();
        v.receive(&items);
        run(&mut v, 1.0);
        assert_eq!(v.hit_test(M_BTN.0 + 5.0, M_BTN.1 + 5.0), Some(SndHit::MasterMute));
        assert_eq!(v.hit_test(M_SLIDER.0 + 10.0, M_SLIDER.1 + 5.0), Some(SndHit::MasterSlider));
        let (x, y) = slider_at(0, 0.5);
        assert_eq!(v.hit_test(x, y), Some(SndHit::RowSlider(0)));
        let (x, y) = slider_at(2, 0.5);
        assert_eq!(v.hit_test(x, y), Some(SndHit::RowSlider(2)));
        assert_eq!(v.hit_test(R_BTN.0 + 5.0, LIST_Y + ROW_STEP + R_BTN.1 + 5.0), Some(SndHit::RowMute(1)));
        // the gap between rows is nothing
        assert_eq!(v.hit_test(x, LIST_Y + ROW_H + 3.0), None);
        // 8 rows are longer than the list: the wheel scrolls it (a notch = 48 DIP), at most to the end
        assert!(v.wheel(5.0, LIST_Y + 20.0, -1.0, 0.5));
        assert!((v.scroll - 48.0).abs() < 1e-4);
        // row 0 has slid up out of the list; row 1 is 48 DIP higher than before
        let (x, y) = slider_at(0, 0.5);
        assert_eq!(v.hit_test(x, y - 48.0), None);
        let (x, y) = slider_at(1, 0.5);
        assert_eq!(v.hit_test(x, y - 48.0), Some(SndHit::RowSlider(1)));
        v.wheel(5.0, LIST_Y + 20.0, -50.0, 0.5);
        assert!((v.scroll - (8.0 * ROW_STEP - LIST_H)).abs() < 1e-3);
        v.wheel(5.0, LIST_Y + 20.0, 50.0, 0.5);
        assert_eq!(v.scroll, 0.0);
        // above the list the wheel is not ours
        assert!(!v.wheel(5.0, 5.0, 1.0, 0.5));
    }

    #[test]
    fn dragging_a_row_sets_whole_percents_and_unmutes() {
        let mut v = SoundView::new();
        v.receive(&[item("vlc", 0.5, true, true)]);
        run(&mut v, 0.5);
        let (x, y) = slider_at(0, 0.0);
        let h = v.hit_test(x + 1.0, y).unwrap();
        assert_eq!(h, SndHit::RowSlider(0));
        v.press(h, x + R_SLIDER.2 * 0.333);
        assert!(v.dragging());
        v.drag_to(x + R_SLIDER.2 * 0.5);
        v.release();
        assert!(!v.dragging());
        let ev = v.take_events();
        assert_eq!(ev[0], SndEvent::Mix(MixCmd::Volume("vlc".into(), 0.33)));
        assert_eq!(ev[1], SndEvent::Mix(MixCmd::Mute("vlc".into(), false)));
        assert_eq!(ev[2], SndEvent::Mix(MixCmd::Volume("vlc".into(), 0.5)));
        assert_eq!(ev.len(), 3);
        // Windows may still report the old volume for a moment: the slider stays where the user left it
        v.receive(&[item("vlc", 0.5, true, true)]);
        assert!((v.rows[0].vol - 0.5).abs() < 1e-5 && !v.rows[0].muted);
        // far outside the slider the value stays inside 0..1
        v.press(h, x - 500.0);
        let ev = v.take_events();
        assert_eq!(ev, vec![SndEvent::Mix(MixCmd::Volume("vlc".into(), 0.0))]);
    }

    #[test]
    fn the_mute_buttons_and_the_master_slider_talk_to_the_island() {
        let mut v = SoundView::new();
        v.receive(&[item("vlc", 0.5, false, true), sys(0.7)]);
        v.click(SndHit::RowMute(1));
        v.click(SndHit::MasterMute);
        assert_eq!(v.take_events(), vec![SndEvent::Mix(MixCmd::Mute(String::new(), true)), SndEvent::ToggleMute]);
        // the master slider: a press at the middle is 50 %, the wheel adds 3 % a notch and glides
        v.press(SndHit::MasterSlider, M_SLIDER.0 + M_SLIDER.2 / 2.0);
        assert!(v.dragging_master());
        assert_eq!(v.take_events(), vec![SndEvent::Master(0.5, false)]);
        v.release();
        assert!(v.wheel(M_SLIDER.0 + 5.0, M_SLIDER.1 + 5.0, 2.0, 0.5));
        assert_eq!(v.take_events(), vec![SndEvent::Master(0.56, true)]);
    }

    #[test]
    fn it_draws_something_for_every_state() {
        let Some(mut f) = test_fonts() else { return };
        let mut v = SoundView::new();
        let m = Master { frac: 0.4, vol: 0.4, muted: false };
        // before the first answer, and with nothing playing
        let a = v.draw(&mut f, 1.0, m);
        assert_eq!((a.width(), a.height()), (608, 436));
        v.receive(&[]);
        let b = v.draw(&mut f, 1.0, m);
        assert_ne!(v.key(m), SoundView::new().key(m));
        assert_ne!(a.data(), b.data(), "the empty list says so");
        // with programs: more pixels than the empty list, and twice the size at 2x
        let items: Vec<MixItem> = (0..7).map(|i| item(&format!("app{}", i), 0.1 * i as f32, i == 2, i == 1)).collect();
        v.receive(&items);
        run(&mut v, 1.0);
        let k1 = v.key(m);
        let c = v.draw(&mut f, 1.0, m);
        let lit = |p: &Pixmap| p.data().chunks_exact(4).filter(|px| px[3] > 0).count();
        assert!(lit(&c) > lit(&b) + 20_000, "{} vs {}", lit(&c), lit(&b));
        let d = v.draw(&mut f, 2.0, Master { frac: 0.4, vol: 0.4, muted: true });
        assert_eq!((d.width(), d.height()), (1216, 872));
        // the key changes with the master and with the scroll
        assert_ne!(k1, v.key(Master { frac: 0.4, vol: 0.4, muted: true }));
        v.wheel(5.0, LIST_Y + 10.0, -1.0, 0.4);
        assert_ne!(k1, v.key(m));
    }
}
