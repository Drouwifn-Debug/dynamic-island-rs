//! The "Ещё" tab: the timer and the pomodoro, the settings to a file, quitting, the switches, the hotkey and the calendar
//! by link. The layout, the colours and the animations come from the PowerShell island.
//!
//! Platform independent: the tab keeps the settings (`Prefs`) and says what was asked for, the platform does it.

use crate::draw::*;
use crate::field::{Field, FieldOut};
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::widgets::*;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

// Segoe UI as WPF lays it out
const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

/// The minutes of the quick timers.
pub const MINUTES: [u32; 5] = [1, 5, 10, 25, 45];
/// The keys that open the island; "Off" = none.
pub const HOTKEYS: [&str; 5] = ["Off", "Ctrl+Alt+I", "Ctrl+Alt+Space", "Ctrl+Shift+Space", "Ctrl+Alt+D"];
const HOTKEY_NAMES: [&str; 5] = ["Выкл", "Ctrl+Alt+I", "Ctrl+Alt+Пробел", "Ctrl+Shift+Пробел", "Ctrl+Alt+D"];
const SWITCHES: [&str; 5] = ["Автозапуск с Windows", "Эквалайзер в пилюле", "Показывать зарядку", "Прятаться в полноэкранном режиме", "Часы при наведении"];
const ICS_HINT: &str = "Ссылка на .ics (Google, Outlook…)";
const ICS_IDLE: &str = "Необязательно: события подтянутся в «Дела»";

// ---- places (DIP inside the section) ----
const LEFT_W: f32 = (W - 14.0) / 2.18;
const RIGHT_X: f32 = LEFT_W + 14.0;
const RIGHT_W: f32 = W - RIGHT_X;

const TIMER_CARD: Rect4 = (0.0, 0.0, LEFT_W, 82.0);
const POMO_CARD: Rect4 = (0.0, 94.0, LEFT_W, 204.0);
const FILE_CARD: Rect4 = (0.0, 310.0, LEFT_W, 82.0);
const BOTTOM_Y: f32 = H - 32.0;
const SET_CARD: Rect4 = (RIGHT_X, 0.0, RIGHT_W, 322.0);
const ICS_CARD: Rect4 = (RIGHT_X, 334.0, RIGHT_W, 102.0);

/// the text of a card starts this far from its left edge: border 1 + padding
const PAD: f32 = 17.0;
const RPAD: f32 = 19.0;
const IN_W: f32 = LEFT_W - 2.0 * PAD;
const RIN_W: f32 = RIGHT_W - 2.0 * RPAD;
/// border, padding, the label of the card and the gap under it
const BODY_Y: f32 = 1.0 + 12.0 + 10.5 * LINE + 8.0;
const BTN_H: f32 = 32.0;

/// label + five switch rows + the hotkey row + two rows of chips, in the middle of the card
const SET_H: f32 = 10.5 * LINE + 8.0 + 5.0 * 23.0 + 4.0 * 6.0 + 12.0 + 32.0 + 6.0 + 70.0;
const SET_TOP: f32 = (322.0 - SET_H) / 2.0;
const SWITCH_Y: f32 = SET_TOP + 10.5 * LINE + 8.0;
const HK_HEAD_Y: f32 = SWITCH_Y + 5.0 * 23.0 + 4.0 * 6.0 + 12.0;
const HK_GRID_Y: f32 = HK_HEAD_Y + 32.0 + 6.0;

fn minute_rect(i: usize) -> Rect4 {
    let w = (IN_W - 4.0 * 6.0) / 5.0;
    (TIMER_CARD.0 + PAD + i as f32 * (w + 6.0), TIMER_CARD.1 + BODY_Y, w, BTN_H)
}

fn pomo_rect() -> Rect4 {
    (POMO_CARD.0 + PAD, POMO_CARD.1 + POMO_CARD.3 - 15.0 - BTN_H, IN_W, BTN_H)
}

/// `0` = save, `1` = load
fn file_rect(i: usize) -> Rect4 {
    let w = (IN_W - 8.0) / 2.0;
    (FILE_CARD.0 + PAD + i as f32 * (w + 8.0), FILE_CARD.1 + BODY_Y, w, BTN_H)
}

/// `0` = quit, `1` = updates
fn bottom_rect(i: usize) -> Rect4 {
    let w = (LEFT_W - 8.0) / 2.0;
    (i as f32 * (w + 8.0), BOTTOM_Y, w, BTN_H)
}

fn switch_rect(i: usize) -> Rect4 {
    (RIGHT_X + RIGHT_W - RPAD - 40.0, SWITCH_Y + i as f32 * 29.0, 40.0, 23.0)
}

fn hotkey_rect(i: usize) -> Rect4 {
    if i == 0 {
        return (RIGHT_X + RIGHT_W - RPAD - 70.0, HK_HEAD_Y, 70.0, BTN_H);
    }
    let w = (RIN_W - 6.0) / 2.0;
    let n = i - 1;
    (RIGHT_X + RPAD + (n % 2) as f32 * (w + 6.0), HK_GRID_Y + (n / 2) as f32 * 38.0, w, BTN_H)
}

/// The settings of this tab (autostart lives in the registry, the platform tells it).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Prefs {
    pub equalizer: bool,
    pub charge: bool,
    pub hide_full: bool,
    pub hover_clock: bool,
    /// index into `HOTKEYS`
    pub hotkey: usize,
    pub ics_url: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { equalizer: true, charge: true, hide_full: true, hover_clock: true, hotkey: 1, ics_url: String::new() }
    }
}

impl Prefs {
    pub fn parse(get: impl Fn(&str) -> Option<String>) -> Prefs {
        let mut p = Prefs::default();
        let flag = |n: &str| get(n).map(|v| v != "0").unwrap_or(true);
        p.equalizer = flag("eq");
        p.charge = flag("charge");
        p.hide_full = flag("hideFull");
        p.hover_clock = flag("hoverClock");
        if let Some(v) = get("hotkey") {
            p.hotkey = HOTKEYS.iter().position(|k| *k == v).unwrap_or(p.hotkey);
        }
        p.ics_url = get("icsUrl").unwrap_or_default();
        p
    }

    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        let b = |v: bool| if v { "1" } else { "0" }.to_string();
        vec![
            ("eq", b(self.equalizer)),
            ("charge", b(self.charge)),
            ("hideFull", b(self.hide_full)),
            ("hoverClock", b(self.hover_clock)),
            ("hotkey", HOTKEYS[self.hotkey].to_string()),
            ("icsUrl", self.ics_url.clone()),
        ]
    }
}

/// What the pointer is over in this tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MoreHit {
    Minute(usize),
    Pomo,
    /// settings to a file / from a file
    Backup,
    Restore,
    Quit,
    Update,
    Switch(usize),
    Hotkey(usize),
    IcsBox,
    IcsSave,
}

/// What the rest of the island and the platform have to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoreEvent {
    /// start a timer of this many seconds
    Start(u32),
    StartPomo,
    Backup,
    Restore,
    Quit,
    Update,
    Autostart(bool),
    /// the texts and the parts of the pill changed
    Pill,
    HideFull,
    Hotkey,
    /// a new calendar link (possibly none)
    Ics,
    /// the settings file has to be written
    Save,
}

#[derive(Clone, Copy)]
struct Toggle {
    knob: Tween,
    track: Tween,
    hov: Tween,
    over: bool,
}

impl Toggle {
    fn new() -> Toggle {
        Toggle { knob: Tween::new(0.0), track: Tween::new(0.0), hov: Tween::new(0.0), over: false }
    }

    fn set(&mut self, on: bool) {
        self.knob.set(if on { 17.0 } else { 0.0 });
        self.track.set(if on { 1.0 } else { 0.0 });
    }

    fn go(&mut self, on: bool) {
        if on {
            self.track.go(1.0, 0.22, Ease::Linear);
            self.knob.go(17.0, 0.24, Ease::BackOut(0.55));
        } else {
            self.track.go(0.0, 0.26, Ease::Linear);
            self.knob.go(0.0, 0.26, Ease::Linear);
        }
    }

    fn step(&mut self, dt: f32, over: bool) -> bool {
        if over != self.over {
            self.over = over;
            self.hov.go(if over { 0.13 } else { 0.0 }, if over { 0.16 } else { 0.30 }, Ease::Linear);
        }
        let r = [self.knob.step(dt), self.track.step(dt), self.hov.step(dt)];
        r.iter().any(|b| *b)
    }
}

const BUTTONS: usize = 5 + 1 + 2 + 2 + 5 + 1;

fn button_index(h: MoreHit) -> Option<usize> {
    match h {
        MoreHit::Minute(i) if i < 5 => Some(i),
        MoreHit::Pomo => Some(5),
        MoreHit::Backup => Some(6),
        MoreHit::Restore => Some(7),
        MoreHit::Quit => Some(8),
        MoreHit::Update => Some(9),
        MoreHit::Hotkey(i) if i < 5 => Some(10 + i),
        MoreHit::IcsSave => Some(15),
        _ => None,
    }
}

pub struct MoreView {
    pub prefs: Prefs,
    autostart: bool,
    /// the hotkey is taken by another program
    hotkey_busy: bool,
    rounds: u32,
    events: Vec<MoreEvent>,
    buttons: [Btn; BUTTONS],
    switches: [Toggle; 5],
    chip_sel: [Tween; 5],
    dots: [Tween; 4],
    pub field: Field,
    /// the line under the calendar link: its text and whether it is bad news
    info: (String, bool),
    /// where the "Сохранить" button of the calendar begins (it is as wide as its word)
    ics_btn_w: f32,
}

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// How many of the four dots of the pomodoro are lit.
fn lit(rounds: u32) -> u32 {
    match rounds % 4 {
        0 if rounds > 0 => 4,
        n => n,
    }
}

impl Default for MoreView {
    fn default() -> Self {
        Self::new()
    }
}

impl MoreView {
    pub fn new() -> MoreView {
        let mut v = MoreView {
            prefs: Prefs::default(),
            autostart: false,
            hotkey_busy: false,
            rounds: 0,
            events: Vec::new(),
            buttons: [Btn::new(); BUTTONS],
            switches: [Toggle::new(); 5],
            chip_sel: [Tween::new(0.0); 5],
            dots: [Tween::new(0.0); 4],
            field: Field::new(600),
            info: (ICS_IDLE.to_string(), false),
            ics_btn_w: 92.0,
        };
        v.snap();
        v
    }

    /// The settings from the file.
    pub fn load(&mut self, prefs: Prefs) {
        self.field.clear();
        self.field.insert(&prefs.ics_url);
        self.info = (if prefs.ics_url.is_empty() { ICS_IDLE } else { "Календарь подключён" }.to_string(), false);
        self.prefs = prefs;
        self.snap();
    }

    fn switch_on(&self, i: usize) -> bool {
        match i {
            0 => self.autostart,
            1 => self.prefs.equalizer,
            2 => self.prefs.charge,
            3 => self.prefs.hide_full,
            _ => self.prefs.hover_clock,
        }
    }

    /// Every control shows the settings at once.
    fn snap(&mut self) {
        for i in 0..5 {
            let on = self.switch_on(i);
            self.switches[i].set(on);
            self.chip_sel[i].set(if self.prefs.hotkey == i { 1.0 } else { 0.0 });
        }
        for (i, d) in self.dots.iter_mut().enumerate() {
            d.set(if (i as u32) < lit(self.rounds) { 1.0 } else { 0.0 });
        }
    }

    pub fn set_autostart(&mut self, on: bool) {
        if on != self.autostart {
            self.autostart = on;
            self.switches[0].go(on);
        }
    }

    pub fn set_hotkey_busy(&mut self, busy: bool) {
        self.hotkey_busy = busy;
    }

    pub fn set_rounds(&mut self, rounds: u32) {
        if rounds == self.rounds {
            return;
        }
        self.rounds = rounds;
        for (i, d) in self.dots.iter_mut().enumerate() {
            d.go(if (i as u32) < lit(rounds) { 1.0 } else { 0.0 }, 0.3, Ease::CubicOut);
        }
    }

    pub fn set_info(&mut self, text: &str, bad: bool) {
        self.info = (text.to_string(), bad);
    }

    pub fn info(&self) -> (&str, bool) {
        (&self.info.0, self.info.1)
    }

    pub fn prepare(&mut self, fonts: &mut Fonts) {
        self.ics_btn_w = (fonts.measure("Сохранить", 11.5, true) + 28.0).ceil();
    }

    fn box_rect(&self) -> Rect4 {
        (ICS_CARD.0 + RPAD, ICS_CARD.1 + BODY_Y, RIN_W - 8.0 - self.ics_btn_w, 34.0)
    }

    fn ics_save_rect(&self) -> Rect4 {
        (ICS_CARD.0 + ICS_CARD.2 - RPAD - self.ics_btn_w, ICS_CARD.1 + BODY_Y, self.ics_btn_w, 34.0)
    }

    pub fn leave(&mut self) {
        self.release();
        self.field.set_focus(false);
        self.buttons = [Btn::new(); BUTTONS];
        for t in &mut self.switches {
            t.hov.set(0.0);
            t.over = false;
        }
        self.snap();
    }

    pub fn take_events(&mut self) -> Vec<MoreEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<MoreHit> {
        let buttons = (0..5)
            .map(MoreHit::Minute)
            .chain([MoreHit::Pomo, MoreHit::Backup, MoreHit::Restore, MoreHit::Quit, MoreHit::Update, MoreHit::IcsSave, MoreHit::IcsBox])
            .chain((0..5).map(MoreHit::Hotkey))
            .chain((0..5).map(MoreHit::Switch));
        let mut buttons = buttons;
        buttons.find(|h| inside(self.rect(*h), x, y))
    }

    fn rect(&self, h: MoreHit) -> Rect4 {
        match h {
            MoreHit::Minute(i) => minute_rect(i),
            MoreHit::Pomo => pomo_rect(),
            MoreHit::Backup => file_rect(0),
            MoreHit::Restore => file_rect(1),
            MoreHit::Quit => bottom_rect(0),
            MoreHit::Update => bottom_rect(1),
            MoreHit::Switch(i) => switch_rect(i),
            MoreHit::Hotkey(i) => hotkey_rect(i),
            MoreHit::IcsBox => self.box_rect(),
            MoreHit::IcsSave => self.ics_save_rect(),
        }
    }

    /// The button of the mouse goes down (`x` = place in the section).
    pub fn press(&mut self, fonts: &mut Fonts, h: Option<MoreHit>, x: f32, shift: bool) {
        if h == Some(MoreHit::IcsBox) {
            self.field.set_focus(true);
            let left = self.box_rect().0;
            self.field.press(fonts, x - left, shift);
        } else {
            self.field.set_focus(false);
        }
    }

    pub fn drag_to(&mut self, fonts: &mut Fonts, x: f32) {
        if self.field.dragging() {
            let left = self.box_rect().0;
            self.field.drag(fonts, x - left);
        }
    }

    pub fn dragging(&self) -> bool {
        self.field.dragging()
    }

    pub fn release(&mut self) {
        self.field.release();
    }

    /// The calendar link was entered.
    fn submit_ics(&mut self) {
        let mut url = self.field.text().trim().to_string();
        if let Some(rest) = url.strip_prefix("webcal://") {
            url = format!("https://{rest}");
        }
        if !url.is_empty() && crate::ics::split_url(&url).is_none() {
            self.set_info("Нужна ссылка вида https://…", true);
            return;
        }
        self.set_info(if url.is_empty() { "Календарь отключён" } else { "Загружаю календарь…" }, false);
        self.field.clear();
        self.field.insert(&url);
        self.prefs.ics_url = url;
        self.events.extend([MoreEvent::Ics, MoreEvent::Save]);
    }

    /// What the box asked for after a key.
    pub fn after_key(&mut self) -> Vec<FieldOut> {
        let out = self.field.take_out();
        if out.contains(&FieldOut::Submit) {
            self.submit_ics();
        }
        out
    }

    /// The button went up over the same thing it went down on.
    pub fn click(&mut self, h: MoreHit) {
        match h {
            MoreHit::Minute(i) if i < 5 => self.events.push(MoreEvent::Start(MINUTES[i] * 60)),
            MoreHit::Pomo => self.events.push(MoreEvent::StartPomo),
            MoreHit::Backup => self.events.push(MoreEvent::Backup),
            MoreHit::Restore => self.events.push(MoreEvent::Restore),
            MoreHit::Quit => self.events.push(MoreEvent::Quit),
            MoreHit::Update => self.events.push(MoreEvent::Update),
            MoreHit::Switch(i) if i < 5 => {
                let on = !self.switch_on(i);
                match i {
                    0 => self.autostart = on,
                    1 => self.prefs.equalizer = on,
                    2 => self.prefs.charge = on,
                    3 => self.prefs.hide_full = on,
                    _ => self.prefs.hover_clock = on,
                }
                self.switches[i].go(on);
                match i {
                    0 => self.events.push(MoreEvent::Autostart(on)),
                    3 => self.events.extend([MoreEvent::HideFull, MoreEvent::Save]),
                    _ => self.events.extend([MoreEvent::Pill, MoreEvent::Save]),
                }
            }
            MoreHit::Hotkey(i) if i < 5 => {
                self.prefs.hotkey = i;
                self.hotkey_busy = false;
                for (k, t) in self.chip_sel.iter_mut().enumerate() {
                    t.go(if k == i { 1.0 } else { 0.0 }, 0.26, Ease::CubicOut);
                }
                self.events.extend([MoreEvent::Hotkey, MoreEvent::Save]);
            }
            MoreHit::IcsSave => self.submit_ics(),
            _ => {}
        }
    }

    /// Moves the animations. Returns true while something moves.
    pub fn step(&mut self, dt: f32, hover: Option<MoreHit>, down: Option<MoreHit>) -> bool {
        let mut busy = false;
        for (i, b) in self.buttons.iter_mut().enumerate() {
            let over = hover.and_then(button_index) == Some(i);
            b.update(Kind::Ico, over, over && down.and_then(button_index) == Some(i));
            busy |= b.step(dt);
        }
        for (i, t) in self.switches.iter_mut().enumerate() {
            busy |= t.step(dt, hover == Some(MoreHit::Switch(i)));
        }
        for t in self.chip_sel.iter_mut().chain(self.dots.iter_mut()) {
            busy |= t.step(dt);
        }
        busy |= self.field.step(dt);
        busy
    }

    /// What the tab looks like.
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for b in &self.buttons {
            (q(b.hov.v), q(b.sc.v)).hash(&mut h);
        }
        for t in &self.switches {
            (q(t.knob.v), q(t.track.v), q(t.hov.v)).hash(&mut h);
        }
        for t in self.chip_sel.iter().chain(&self.dots) {
            q(t.v).hash(&mut h);
        }
        self.field.key_state().hash(&mut h);
        (&self.info, self.hotkey_busy, self.rounds, self.autostart, &self.prefs.ics_url).hash(&mut h);
        (self.prefs.equalizer, self.prefs.charge, self.prefs.hide_full, self.prefs.hover_clock, self.prefs.hotkey).hash(&mut h);
        h.finish()
    }

    // ------------------------------------------------------------------ drawing

    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round() as u32, (H * s).round() as u32).expect("pixmap");
        for (c, pad, title) in [
            (TIMER_CARD, PAD, "ТАЙМЕР, МИНУТЫ"),
            (POMO_CARD, PAD, "ПОМОДОРО"),
            (FILE_CARD, PAD, "НАСТРОЙКИ В ФАЙЛ"),
            (SET_CARD, RPAD, ""),
            (ICS_CARD, RPAD, "КАЛЕНДАРЬ ПО ССЫЛКЕ (ICS)"),
        ] {
            card(&mut pm, s, c);
            label(&mut pm, fonts, s, title, c.0 + pad, c.1 + 13.0);
        }
        let plain = white(34.0 / 255.0);
        let ink = white(1.0);
        for (i, m) in MINUTES.iter().enumerate() {
            button(&mut pm, fonts, s, minute_rect(i), self.buttons[i], plain, ink, &m.to_string());
        }
        self.draw_pomo(&mut pm, fonts, s);
        button(&mut pm, fonts, s, file_rect(0), self.buttons[6], plain, ink, "Сохранить");
        button(&mut pm, fonts, s, file_rect(1), self.buttons[7], plain, ink, "Загрузить");
        button(&mut pm, fonts, s, bottom_rect(0), self.buttons[8], [255, 69, 58, 77], [255, 180, 171, 255], "Выключить");
        button(&mut pm, fonts, s, bottom_rect(1), self.buttons[9], plain, ink, "Обновления");
        self.draw_settings(&mut pm, fonts, s);

        let r = self.box_rect();
        let hint = fonts.fit(ICS_HINT, crate::field::FONT, false, r.2 - 26.0);
        self.field.draw(&mut pm, fonts, s, r, &hint);
        button(&mut pm, fonts, s, self.ics_save_rect(), self.buttons[15], plain, ink, "Сохранить");
        let info = fonts.fit(&self.info.0, 10.5, false, RIN_W - 3.0);
        let col = if self.info.1 { [255, 180, 171, 255] } else { white(160.0 / 255.0) };
        fonts.draw(&mut pm, &info, (ICS_CARD.0 + RPAD + 3.0) * s, (ICS_CARD.1 + BODY_Y + 34.0 + 6.0 + ASC * 10.5) * s, 10.5 * s, col, false);
        pm
    }

    fn draw_pomo(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        let x = POMO_CARD.0 + PAD;
        // the label of this card has a smaller gap under it than the others
        let top = POMO_CARD.1 + 13.0 + 10.5 * LINE + 6.0;
        for (i, d) in self.dots.iter().enumerate() {
            let on = d.v.clamp(0.0, 1.0);
            let mix = |a: f32, z: f32| (a + (z - a) * on).round() as u8;
            circle(pm, (x + 4.5 + i as f32 * 15.0) * s, (top + 4.5) * s, 4.5 * s, [255, mix(255.0, 159.0), mix(255.0, 10.0), mix(51.0, 255.0)]);
        }
        let text = if self.rounds > 0 {
            format!("Закончено кругов фокуса: {}. Следующий круг — 25 минут, потом отдых 5.", self.rounds)
        } else {
            "25 мин работы, 5 мин отдыха. После четырёх кругов — длинный перерыв 15 мин.".to_string()
        };
        for (i, l) in fonts.wrap(&text, 11.5, false, IN_W, 4).iter().enumerate() {
            let base = top + 9.0 + 8.0 + i as f32 * 16.0 + (16.0 - 11.5 * LINE) / 2.0 + ASC * 11.5;
            fonts.draw(pm, l, x * s, base * s, 11.5 * s, white(160.0 / 255.0), false);
        }
        let word = if self.rounds > 0 { "Новый цикл" } else { "Начать фокус" };
        button(pm, fonts, s, pomo_rect(), self.buttons[5], [242, 242, 242, 255], [16, 16, 20, 255], word);
    }

    fn draw_settings(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        let x = SET_CARD.0 + RPAD;
        label(pm, fonts, s, "НАСТРОЙКИ", x, SET_CARD.1 + SET_TOP);
        for (i, name) in SWITCHES.iter().enumerate() {
            let r = switch_rect(i);
            let name = fonts.fit(name, 11.5, false, RIN_W - 48.0);
            fonts.draw(pm, &name, x * s, (r.1 + (23.0 - 11.5 * LINE) / 2.0 + ASC * 11.5) * s, 11.5 * s, white(0.92), false);
            let t = self.switches[i];
            let on = t.track.v.clamp(0.0, 1.0);
            let mix = |a: f32, z: f32| (a + (z - a) * on).round() as u8;
            let track = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, 11.5 * s);
            if let Some(p) = &track {
                fill(pm, p, [mix(255.0, 48.0), mix(255.0, 209.0), mix(255.0, 88.0), mix(51.0, 255.0)], None);
            }
            circle(pm, (r.0 + 3.0 + 8.5 + t.knob.v) * s, (r.1 + 11.5) * s, 8.5 * s, white(0.96));
            if let (Some(p), true) = (&track, t.hov.v > 0.003) {
                fill(pm, p, white(t.hov.v), None);
            }
        }
        let head = if self.hotkey_busy { "ГОРЯЧАЯ КЛАВИША · ЗАНЯТА" } else { "ГОРЯЧАЯ КЛАВИША" };
        label(pm, fonts, s, head, x, HK_HEAD_Y + (32.0 - 10.5 * LINE) / 2.0);
        for (i, name) in HOTKEY_NAMES.iter().enumerate() {
            let sel = self.chip_sel[i].v.clamp(0.0, 1.0);
            let mix = |a: f32, z: f32| (a + (z - a) * sel).round() as u8;
            let bg = [mix(255.0, 242.0), mix(255.0, 242.0), mix(255.0, 242.0), mix(34.0, 255.0)];
            let ink = [mix(255.0, 16.0), mix(255.0, 16.0), mix(255.0, 20.0), 255];
            button(pm, fonts, s, hotkey_rect(i), self.buttons[10 + i], bg, ink, name);
        }
    }

    // ------------------------------------------------------------------ places for tests and the preview

    pub fn point(&self, h: MoreHit) -> (f32, f32) {
        let r = self.rect(h);
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }
}

fn card(pm: &mut Pixmap, s: f32, r: Rect4) {
    if let Some(p) = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, 22.0 * s) {
        fill(pm, &p, white(0.078), None);
    }
    if let Some(p) = rrect((r.0 + 0.5) * s, (r.1 + 0.5) * s, (r.2 - 1.0) * s, (r.3 - 1.0) * s, 21.5 * s) {
        stroke(pm, &p, white(0.11), 1.0 * s, false, None);
    }
}

/// The small caps at the top of a card; `top` = the top of the line.
fn label(pm: &mut Pixmap, fonts: &mut Fonts, s: f32, text: &str, x: f32, top: f32) {
    fonts.draw(pm, text, x * s, (top + ASC * 10.5) * s, 10.5 * s, white(0.5), true);
}

/// A rounded button with a word in the middle; it grows and shrinks with the pointer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn button(pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, b: Btn, bg: [u8; 4], ink: [u8; 4], text: &str) {
    let k = b.sc.v;
    let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    if let Some(p) = rrect((cx - r.2 * k / 2.0) * s, (cy - r.3 * k / 2.0) * s, r.2 * k * s, r.3 * k * s, 12.0 * k * s) {
        fill(pm, &p, bg, None);
        if b.hov.v > 0.003 {
            fill(pm, &p, white(b.hov.v), None);
        }
    }
    let text = fonts.fit(text, 11.5, true, r.2 - 6.0);
    fonts.draw_center(pm, &text, cx * s, (cy + (ASC - LINE / 2.0) * 11.5 * k) * s, 11.5 * k * s, ink, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    #[test]
    fn settings_survive_the_file() {
        let p = Prefs { equalizer: false, charge: false, hide_full: false, hover_clock: false, hotkey: 3, ics_url: "https://a.b/c.ics".into() };
        let pairs = p.pairs();
        assert_eq!(Prefs::parse(|n| pairs.iter().find(|x| x.0 == n).map(|x| x.1.clone())), p);
        assert_eq!(Prefs::parse(|_| None), Prefs::default());
        assert_eq!(Prefs::parse(|n| (n == "hotkey").then(|| "Off".to_string())).hotkey, 0);
    }

    #[test]
    fn everything_is_inside_its_card_and_can_be_hit() {
        let Some(mut f) = test_fonts() else { return };
        let mut v = MoreView::new();
        v.prepare(&mut f);
        assert!(SET_TOP >= 1.0);
        let all = (0..5)
            .map(|i| (MoreHit::Minute(i), TIMER_CARD))
            .chain([(MoreHit::Pomo, POMO_CARD), (MoreHit::Backup, FILE_CARD), (MoreHit::Restore, FILE_CARD)])
            .chain((0..5).map(|i| (MoreHit::Switch(i), SET_CARD)))
            .chain((0..5).map(|i| (MoreHit::Hotkey(i), SET_CARD)))
            .chain([(MoreHit::IcsBox, ICS_CARD), (MoreHit::IcsSave, ICS_CARD)]);
        for (h, c) in all {
            let r = v.rect(h);
            assert!(r.0 >= c.0 && r.0 + r.2 <= c.0 + c.2 + 0.01 && r.1 >= c.1 && r.1 + r.3 <= c.1 + c.3, "{h:?}");
            let p = v.point(h);
            assert_eq!(v.hit_test(p.0, p.1), Some(h));
        }
        for h in [MoreHit::Quit, MoreHit::Update] {
            let p = v.point(h);
            assert_eq!(v.hit_test(p.0, p.1), Some(h));
        }
        assert!(FILE_CARD.1 + FILE_CARD.3 <= BOTTOM_Y - 8.0);
    }

    #[test]
    fn clicks_say_what_to_do() {
        let mut v = MoreView::new();
        v.click(MoreHit::Minute(3));
        assert_eq!(v.take_events(), vec![MoreEvent::Start(1500)]);
        v.click(MoreHit::Switch(0));
        assert_eq!(v.take_events(), vec![MoreEvent::Autostart(true)]);
        v.click(MoreHit::Switch(1));
        assert!(!v.prefs.equalizer);
        assert_eq!(v.take_events(), vec![MoreEvent::Pill, MoreEvent::Save]);
        v.click(MoreHit::Hotkey(0));
        assert_eq!(v.prefs.hotkey, 0);
        assert_eq!(lit(0), 0);
        assert_eq!((lit(3), lit(4), lit(5)), (3, 4, 1));
    }

    #[test]
    fn the_calendar_link_is_checked() {
        let mut v = MoreView::new();
        v.field.insert("просто слова");
        v.click(MoreHit::IcsSave);
        assert!(v.info().1 && v.take_events().is_empty());
        v.load(Prefs::default());
        v.field.insert(" webcal://a.com/x.ics ");
        v.click(MoreHit::IcsSave);
        assert_eq!(v.prefs.ics_url, "https://a.com/x.ics");
        assert_eq!(v.take_events(), vec![MoreEvent::Ics, MoreEvent::Save]);
        v.field.clear();
        v.click(MoreHit::IcsSave);
        assert_eq!((v.prefs.ics_url.as_str(), v.info().0), ("", "Календарь отключён"));
    }
}
