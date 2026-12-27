//! The "Вид" tab: four cards of the same size — the theme of the glass, Liquid Glass (three pages: on / off, transparency and
//! refraction of the glass; the colour and transparency of the strip with the tabs; a colour and transparency of its own
//! for the closed pill), the accent colour and the texts of the pill.
//!
//! Platform independent: the tab holds the settings (`Look`), the rest of the island reads them after an event, the platform
//! keeps them in settings.txt. The layout, the colours and the animations come from the PowerShell island.

use crate::draw::*;
use crate::pill::{IdleText, MusicText};
use crate::text::Fonts;
use crate::tween::{Ease, Tween, Tween4};
use crate::widgets::*;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

// Segoe UI as WPF lays it out
const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

/// The themes of the glass: the key in the settings file, the name, the colour (`None` = follows the cover / the accent).
pub const THEMES: [(&str, &str, Option<[u8; 3]>); 15] = [
    ("auto", "Авто", None),
    ("graphite", "Графит", Some([170, 170, 184])),
    ("ocean", "Океан", Some([20, 120, 255])),
    ("sunset", "Закат", Some([255, 110, 50])),
    ("forest", "Лес", Some([40, 190, 105])),
    ("violet", "Фиалка", Some([150, 85, 245])),
    ("rose", "Роза", Some([255, 60, 125])),
    ("mint", "Мята", Some([60, 215, 185])),
    ("ice", "Лёд", Some([140, 205, 255])),
    ("sand", "Песок", Some([214, 184, 138])),
    ("lava", "Лава", Some([240, 72, 48])),
    ("night", "Ночь", Some([72, 84, 170])),
    ("gold", "Золото", Some([232, 184, 70])),
    ("cherry", "Вишня", Some([200, 40, 80])),
    ("lilac", "Сирень", Some([190, 160, 240])),
];

pub const ACCENTS: [[u8; 3]; 21] = [
    [242, 242, 242], [160, 166, 178], [172, 142, 104], [16, 16, 18], [255, 69, 58], [196, 32, 64], [255, 127, 102],
    [255, 159, 10], [234, 186, 72], [255, 214, 10], [178, 228, 60], [48, 209, 88], [62, 224, 190], [0, 168, 168],
    [100, 210, 255], [10, 132, 255], [94, 92, 230], [191, 90, 242], [176, 162, 255], [228, 64, 204], [255, 55, 95],
];

/// The colours of the strip with the tabs: the key in the settings file and the colour (`None` = the accent).
pub const BARS: [(&str, Option<[u8; 3]>); 7] = [("white", Some([255, 255, 255])), ("black", Some([0, 0, 0])), ("accent", None), ("blue", Some([10, 132, 255])), ("violet", Some([191, 90, 242])), ("pink", Some([255, 55, 95])), ("green", Some([48, 209, 88]))];

const MUSIC: [(&str, &str, MusicText); 3] = [("title", "Название", MusicText::Title), ("artist", "Исполнитель", MusicText::Artist), ("both", "Исполнитель — название", MusicText::Both)];
const IDLE: [(&str, &str, IdleText); 3] = [("hover", "Пусто", IdleText::Hover), ("clock", "Часы", IdleText::Clock), ("date", "Дата", IdleText::Date)];

// ---- layout, from the top left corner of the section ----
const CARD_W: f32 = 298.0;
const CARD_H: f32 = 212.0;
const GAP: f32 = 12.0;
/// width inside a card (border and padding are taken off)
const IN_W: f32 = 260.0;
/// from the top of a card to the space under its title, and the height of that space
const BODY_Y: f32 = 15.0 + 10.5 * LINE + 8.0;
const BODY_H: f32 = CARD_H - 15.0 - BODY_Y;

const fn card(i: usize) -> (f32, f32) {
    ((i % 2) as f32 * (CARD_W + GAP), (i / 2) as f32 * (CARD_H + GAP))
}

/// theme chips: three columns, five rows
const CHIP_H: f32 = 8.0 + 11.0 * LINE;
const THEME_TOP: f32 = BODY_Y + (BODY_H - 5.0 * (CHIP_H + 6.0)) / 2.0;

fn theme_rect(i: usize) -> Rect4 {
    let (cx, cy) = card(0);
    let col = IN_W / 3.0;
    (cx + 19.0 + (i % 3) as f32 * col, cy + THEME_TOP + (i / 3) as f32 * (CHIP_H + 6.0), col - 6.0, CHIP_H)
}

/// the card of the glass: the switch line, then twice a label and a slider
const ROW_TXT: f32 = 11.5 * LINE;
const GLASS_H: f32 = 23.0 + 12.0 + ROW_TXT + 8.0 + 28.0 + 10.0 + ROW_TXT + 8.0 + 28.0;
const GLASS_TOP: f32 = BODY_Y + (BODY_H - GLASS_H) / 2.0;
const SL_W: f32 = 258.0;

fn glass_x() -> f32 {
    card(1).0 + 19.0
}
fn switch_rect() -> Rect4 {
    (glass_x() + IN_W - 40.0, card(1).1 + GLASS_TOP, 40.0, 23.0)
}
/// the second page of that card: a label and the colours, then a label and a slider
const TABS_H: f32 = ROW_TXT + 8.0 + 24.0 + 16.0 + ROW_TXT + 8.0 + 28.0;
const TABS_TOP: f32 = BODY_Y + (BODY_H - TABS_H) / 2.0;
/// the third page: the closed pill — a switch "set apart", a label and the colours, a label and a slider
const OWN_H: f32 = 23.0 + 10.0 + ROW_TXT + 8.0 + 24.0 + 12.0 + ROW_TXT + 8.0 + 28.0;
const OWN_TOP: f32 = BODY_Y + (BODY_H - OWN_H) / 2.0;
/// the pages of the card: three small chips where its title would be
const PAGES: [&str; 3] = ["Стекло", "Вкладки", "Пилюля"];
const PAGE_H: f32 = 8.0 + 10.5 * LINE;
/// the colours of the closed pill: the one of the panel (the theme), then those of the strip
pub const PILL_COLORS: usize = BARS.len() + 1;
/// the mark of "as the theme says": the colours of "Авто"
const AUTO_COLORS: [[u8; 3]; 3] = [[124, 196, 255], [191, 90, 242], [255, 159, 10]];

fn bar_dot_rect(i: usize) -> Rect4 {
    (glass_x() + i as f32 * 33.0, card(1).1 + TABS_TOP + ROW_TXT + 8.0, 24.0, 24.0)
}
fn own_switch_rect() -> Rect4 {
    (glass_x() + IN_W - 40.0, card(1).1 + OWN_TOP, 40.0, 23.0)
}
fn pill_dot_rect(i: usize) -> Rect4 {
    (glass_x() + i as f32 * 33.0, card(1).1 + OWN_TOP + 23.0 + 10.0 + ROW_TXT + 8.0, 24.0, 24.0)
}
/// `0` = transparency of the glass, `1` = refraction (the first page), `2` = transparency of the strip (the second one),
/// `3` = transparency of the closed pill (the third one)
fn slider_rect(k: usize) -> Rect4 {
    let y = match k {
        0 | 1 => card(1).1 + GLASS_TOP + 23.0 + 12.0 + ROW_TXT + 8.0 + k as f32 * (28.0 + 10.0 + ROW_TXT + 8.0),
        2 => card(1).1 + TABS_TOP + TABS_H - 28.0,
        _ => card(1).1 + OWN_TOP + OWN_H - 28.0,
    };
    (glass_x(), y, SL_W, 28.0)
}
/// The page of the card a slider is on.
fn page_of(k: usize) -> usize {
    k.saturating_sub(1)
}

/// the dots of the accent colour: seven in a row
const DOTS_H: f32 = 3.0 * 33.0;
const ACC_H: f32 = DOTS_H + 8.0 + 8.0 + 7.0 + 10.5 * LINE;
const ACC_TOP: f32 = BODY_Y + (BODY_H - ACC_H) / 2.0;

fn dot_rect(i: usize) -> Rect4 {
    let (cx, cy) = card(2);
    (cx + 19.0 + (i % 7) as f32 * 33.0, cy + ACC_TOP + (i / 7) as f32 * 33.0, 24.0, 24.0)
}

const PILL_LABEL: f32 = 11.0 * LINE;
const PILL_CHIP_H: f32 = 10.0 + 11.5 * LINE;

/// Where the chips of the pill texts are: they wrap, so the widths of the words are needed.
#[derive(Clone, Copy, Default)]
struct PillLayout {
    label1: f32,
    label2: f32,
    music: [Rect4; 3],
    idle: [Rect4; 3],
}

/// Chips one after another, wrapping at the width of the card. Returns the height of all lines.
fn wrap(widths: &[f32; 3], x0: f32, y0: f32, out: &mut [Rect4; 3]) -> f32 {
    let (mut x, mut y) = (0.0f32, 0.0f32);
    for (i, &w) in widths.iter().enumerate() {
        if x > 0.0 && x + w + 6.0 > IN_W + 0.5 {
            x = 0.0;
            y += PILL_CHIP_H + 6.0;
        }
        out[i] = (x0 + x, y0 + y, w, PILL_CHIP_H);
        x += w + 6.0;
    }
    y + PILL_CHIP_H + 6.0
}

/// The settings of the look.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub theme: usize,
    pub accent: [u8; 3],
    pub glass: bool,
    /// transparency of the glass, percent
    pub alpha: u8,
    /// how strongly the edge of the glass bends the picture behind it, percent; 0 = plain frosted glass
    pub refract: u8,
    /// the colour of the strip with the tabs (a place in `BARS`)
    pub bar: usize,
    /// transparency of that colour, percent: 100 = only the glass is seen
    pub bar_alpha: u8,
    /// the closed pill has a colour and a transparency of its own (else it follows the panel)
    pub pill_own: bool,
    /// its colour: `0` = the one of the panel, else a place in `BARS` plus one
    pub pill_color: usize,
    /// its transparency, percent: 100 = only the glass
    pub pill_alpha: u8,
    pub music_text: MusicText,
    pub idle_text: IdleText,
}

impl Default for Look {
    fn default() -> Self {
        Look { theme: 0, accent: ACCENTS[0], glass: true, alpha: 55, refract: 85, bar: 0, bar_alpha: 80, pill_own: false, pill_color: 0, pill_alpha: 55, music_text: MusicText::Title, idle_text: IdleText::Hover }
    }
}

impl Look {
    /// Reads the settings (the same names as the config of the PowerShell version). What is missing or broken keeps its default.
    pub fn parse(get: impl Fn(&str) -> Option<String>) -> Look {
        let mut l = Look::default();
        if let Some(v) = get("theme") {
            l.theme = THEMES.iter().position(|t| t.0 == v).unwrap_or(0);
        }
        if let Some(v) = get("accent") {
            let c: Vec<u8> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            if c.len() == 3 {
                l.accent = [c[0], c[1], c[2]];
            }
        }
        if let Some(v) = get("glass") {
            l.glass = v != "0";
        }
        let percent = |v: Option<String>, d: u8| v.and_then(|v| v.parse::<i64>().ok()).map(|n| n.clamp(0, 100) as u8).unwrap_or(d);
        l.alpha = percent(get("glassAlpha"), l.alpha);
        l.refract = percent(get("glassRefract"), l.refract);
        if let Some(v) = get("tabBar") {
            l.bar = BARS.iter().position(|b| b.0 == v).unwrap_or(l.bar);
        }
        l.bar_alpha = percent(get("tabBarAlpha"), l.bar_alpha);
        if let Some(v) = get("pillOwn") {
            l.pill_own = v == "1";
        }
        if let Some(v) = get("pillColor") {
            l.pill_color = if v == "theme" { 0 } else { BARS.iter().position(|b| b.0 == v).map_or(l.pill_color, |i| i + 1) };
        }
        l.pill_alpha = percent(get("pillAlpha"), l.pill_alpha);
        if let Some(v) = get("pillMusic") {
            l.music_text = MUSIC.iter().find(|m| m.0 == v).map(|m| m.2).unwrap_or(l.music_text);
        }
        if let Some(v) = get("pillIdle") {
            l.idle_text = IDLE.iter().find(|m| m.0 == v).map(|m| m.2).unwrap_or(l.idle_text);
        }
        l
    }

    /// The settings as `name, value` pairs for the file.
    pub fn pairs(&self) -> Vec<(&'static str, String)> {
        let [r, g, b] = self.accent;
        vec![
            ("theme", THEMES[self.theme].0.to_string()),
            ("accent", format!("{r},{g},{b}")),
            ("glass", if self.glass { "1" } else { "0" }.to_string()),
            ("glassAlpha", self.alpha.to_string()),
            ("glassRefract", self.refract.to_string()),
            ("tabBar", BARS[self.bar.min(BARS.len() - 1)].0.to_string()),
            ("tabBarAlpha", self.bar_alpha.to_string()),
            ("pillOwn", if self.pill_own { "1" } else { "0" }.to_string()),
            ("pillColor", self.pill_color.checked_sub(1).map_or("theme", |i| BARS[i.min(BARS.len() - 1)].0).to_string()),
            ("pillAlpha", self.pill_alpha.to_string()),
            ("pillMusic", MUSIC.iter().find(|m| m.2 == self.music_text).map(|m| m.0).unwrap_or("title").to_string()),
            ("pillIdle", IDLE.iter().find(|m| m.2 == self.idle_text).map(|m| m.0).unwrap_or("hover").to_string()),
        ]
    }

    /// The colour of the chosen theme (`None` for "Авто").
    pub fn theme_color(&self) -> Option<[u8; 3]> {
        THEMES[self.theme].2
    }

    /// The colour of the strip with the tabs.
    pub fn bar_color(&self) -> [u8; 3] {
        BARS[self.bar.min(BARS.len() - 1)].1.unwrap_or(self.accent)
    }

    /// The colour chosen for the closed pill (`None` = the one of the panel).
    pub fn pill_rgb(&self) -> Option<[u8; 3]> {
        self.pill_color.checked_sub(1).map(|i| BARS[i.min(BARS.len() - 1)].1.unwrap_or(self.accent))
    }

    /// How opaque the closed pill of its own is (0..255). Never quite nothing: a window lets clicks through where it
    /// shows nothing at all.
    pub fn pill_cover(&self) -> f32 {
        (2.55 * (100 - self.pill_alpha.min(100)) as f32).round().max(2.0)
    }
}

/// What the pointer is over in this tab.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LookHit {
    Theme(usize),
    Switch,
    /// `0` = transparency, `1` = refraction, `2` = transparency of the strip with the tabs, `3` = of the closed pill
    Slider(usize),
    /// a page of the glass card
    Page(usize),
    /// a colour of the strip with the tabs
    Bar(usize),
    /// the closed pill: set apart or following the panel
    PillOwn,
    /// a colour of the closed pill
    PillColor(usize),
    Dot(usize),
    Music(usize),
    Idle(usize),
}

/// What the rest of the island has to do after a change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LookEvent {
    /// the colour of the glass (or of the closed pill) changed: move there in this many seconds
    Tint(f32),
    /// the glass was switched on or off
    Glass,
    /// the strength of the lens changed
    Refract,
    /// the colour or the transparency of the strip with the tabs changed
    Bar,
    /// the texts of the pill changed
    Pill,
    /// the settings file has to be written
    Save,
}

/// A switch: where its knob is, how green its track is, how lit it is under the pointer.
#[derive(Clone, Copy)]
struct Switch {
    knob: Tween,
    track: Tween,
    hov: Tween,
    over: bool,
}

impl Switch {
    fn new() -> Switch {
        Switch { knob: Tween::new(0.0), track: Tween::new(0.0), hov: Tween::new(0.0), over: false }
    }

    fn set(&mut self, on: bool) {
        self.knob.set(if on { 17.0 } else { 0.0 });
        self.track.set(if on { 1.0 } else { 0.0 });
    }

    fn turn(&mut self, on: bool) {
        if on {
            self.track.go(1.0, 0.22, Ease::Linear);
            self.knob.go(17.0, 0.24, Ease::BackOut(0.55));
        } else {
            self.track.go(0.0, 0.26, Ease::Linear);
            self.knob.go(0.0, 0.26, Ease::Linear);
        }
    }

    fn hover(&mut self, over: bool) {
        if over != self.over {
            self.over = over;
            self.hov.go(if over { 0.13 } else { 0.0 }, if over { 0.16 } else { 0.30 }, Ease::Linear);
        }
    }

    /// The pointer is gone.
    fn rest(&mut self) {
        self.over = false;
        self.hov.set(0.0);
    }

    fn step(&mut self, dt: f32) -> bool {
        let k = self.knob.step(dt);
        let t = self.track.step(dt);
        self.hov.step(dt) || k || t
    }

    fn look(&self) -> (i32, i32, i32) {
        (q(self.knob.v), q(self.track.v), q(self.hov.v))
    }

    fn draw(&self, pm: &mut Pixmap, s: f32, r: Rect4, fade: f32) {
        let on = self.track.v.clamp(0.0, 1.0);
        let mix = |a: f32, z: f32| ((a + (z - a) * on) * fade).round() as u8;
        let plain = |a: f32, z: f32| (a + (z - a) * on).round() as u8;
        if let Some(p) = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, 11.5 * s) {
            fill(pm, &p, [plain(255.0, 48.0), plain(255.0, 209.0), plain(255.0, 88.0), mix(51.0, 255.0)], None);
        }
        circle(pm, (r.0 + 3.0 + 8.5 + self.knob.v) * s, (r.1 + 11.5) * s, 8.5 * s, white(0.96 * fade));
        if self.hov.v > 0.003 {
            if let Some(p) = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, 11.5 * s) {
                fill(pm, &p, white(self.hov.v), None);
            }
        }
    }
}

pub struct LookView {
    pub look: Look,
    events: Vec<LookEvent>,
    pill: PillLayout,

    themes: [Btn; 15],
    dots: [Btn; 21],
    chips: [Btn; 6],
    /// how "chosen" a chip looks: the themes, then the three music chips, then the three rest chips
    theme_sel: [Tween; 15],
    chip_sel: [Tween; 6],
    /// the switch of the glass and the one of the closed pill
    glass_sw: Switch,
    own_sw: Switch,
    sl: [Slider; 4],
    /// where the fill of a slider is drawn (it glides after the wheel)
    shown: [Tween; 4],
    tip: [(f32, f32); 4],
    /// the page of the glass card that is shown, its chips and how far it has faded in
    page: usize,
    pages: [Btn; 3],
    page_rects: [Rect4; 3],
    page_sel: [Tween; 3],
    page_a: Tween,
    bar_dots: [Btn; 7],
    pill_dots: [Btn; PILL_COLORS],
    drag: Option<usize>,
    accent: Tween4,
    /// seconds since the chips of the themes started to pop in (only the first time the tab is seen)
    pop: f32,
    popped: bool,
}

fn rgba(c: [u8; 3]) -> [f32; 4] {
    [c[0] as f32, c[1] as f32, c[2] as f32, 255.0]
}

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// when the last chip of the themes has arrived
const POP_END: f32 = 0.42 + 0.32;

impl Default for LookView {
    fn default() -> Self {
        Self::new()
    }
}

impl LookView {
    pub fn new() -> LookView {
        let mut v = LookView {
            look: Look::default(),
            events: Vec::new(),
            pill: PillLayout::default(),
            themes: [Btn::new(); 15],
            dots: [Btn::new(); 21],
            chips: [Btn::new(); 6],
            theme_sel: [Tween::new(0.0); 15],
            chip_sel: [Tween::new(0.0); 6],
            glass_sw: Switch::new(),
            own_sw: Switch::new(),
            sl: [Slider::new(); 4],
            shown: [Tween::new(0.0); 4],
            tip: [(0.0, 0.0); 4],
            page: 0,
            pages: [Btn::new(); 3],
            page_rects: [(0.0, 0.0, 0.0, 0.0); 3],
            page_sel: [Tween::new(0.0); 3],
            page_a: Tween::new(1.0),
            bar_dots: [Btn::new(); 7],
            pill_dots: [Btn::new(); PILL_COLORS],
            drag: None,
            accent: Tween4::new(rgba(ACCENTS[0])),
            pop: 0.0,
            popped: false,
        };
        v.snap();
        v
    }

    /// The settings from the file.
    pub fn load(&mut self, look: Look) {
        self.look = look;
        self.snap();
    }

    /// Every control shows the settings at once.
    fn snap(&mut self) {
        let l = self.look;
        for (i, t) in self.theme_sel.iter_mut().enumerate() {
            t.set(if i == l.theme { 1.0 } else { 0.0 });
        }
        for i in 0..3 {
            self.chip_sel[i].set(if MUSIC[i].2 == l.music_text { 1.0 } else { 0.0 });
            self.chip_sel[3 + i].set(if IDLE[i].2 == l.idle_text { 1.0 } else { 0.0 });
        }
        self.glass_sw.set(l.glass);
        self.own_sw.set(l.pill_own);
        for (t, v) in self.shown.iter_mut().zip([l.alpha, l.refract, l.bar_alpha, l.pill_alpha]) {
            t.set(v as f32 / 100.0);
        }
        for (i, t) in self.page_sel.iter_mut().enumerate() {
            t.set(if i == self.page { 1.0 } else { 0.0 });
        }
        self.page_a.set(1.0);
        self.accent.set(rgba(l.accent));
    }

    /// The places of the chips that depend on the width of the words.
    pub fn prepare(&mut self, fonts: &mut Fonts) {
        // the chips of the pages, on the title line of the card
        let (gx, gy) = card(1);
        let mut x = gx + 15.0;
        for i in 0..PAGES.len() {
            let w = fonts.measure(PAGES[i], 10.5, true) + 18.0;
            self.page_rects[i] = (x, gy + 11.0, w, PAGE_H);
            x += w + 6.0;
        }
        let mut mw = [0.0f32; 3];
        let mut iw = [0.0f32; 3];
        for i in 0..3 {
            mw[i] = fonts.measure(MUSIC[i].1, 11.5, true) + 22.0;
            iw[i] = fonts.measure(IDLE[i].1, 11.5, true) + 22.0;
        }
        let (cx, cy) = card(3);
        let x = cx + 19.0;
        let mut p = PillLayout::default();
        // the height first (to put the whole block in the middle), then the places
        let h1 = wrap(&mw, 0.0, 0.0, &mut p.music);
        let h2 = wrap(&iw, 0.0, 0.0, &mut p.idle);
        let total = PILL_LABEL + 6.0 + h1 + 2.0 + PILL_LABEL + 6.0 + h2;
        let top = cy + BODY_Y + (BODY_H - total) / 2.0;
        p.label1 = top;
        wrap(&mw, x, top + PILL_LABEL + 6.0, &mut p.music);
        p.label2 = top + PILL_LABEL + 6.0 + h1 + 2.0;
        wrap(&iw, x, p.label2 + PILL_LABEL + 6.0, &mut p.idle);
        self.pill = p;
    }

    /// The tab is shown.
    pub fn enter(&mut self) {
        if !self.popped {
            self.popped = true;
            self.pop = 0.0;
        }
    }

    /// The tab is left (or the panel closes): nothing stays pressed or hovered.
    pub fn leave(&mut self) {
        self.release();
        self.themes = [Btn::new(); 15];
        self.dots = [Btn::new(); 21];
        self.chips = [Btn::new(); 6];
        self.pages = [Btn::new(); 3];
        self.bar_dots = [Btn::new(); 7];
        self.pill_dots = [Btn::new(); PILL_COLORS];
        self.sl = [Slider::new(); 4];
        self.glass_sw.rest();
        self.own_sw.rest();
        self.pop = POP_END;
        self.snap();
    }

    pub fn take_events(&mut self) -> Vec<LookEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn enabled(&self, slider: usize) -> bool {
        if slider == 3 {
            self.look.pill_own
        } else {
            self.look.glass
        }
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<LookHit> {
        for i in 0..15 {
            if inside(theme_rect(i), x, y) {
                return Some(LookHit::Theme(i));
            }
        }
        for i in 0..PAGES.len() {
            if inside(self.page_rects[i], x, y) {
                return Some(LookHit::Page(i));
            }
        }
        if self.page == 0 && inside(switch_rect(), x, y) {
            return Some(LookHit::Switch);
        }
        if self.page == 2 {
            if inside(own_switch_rect(), x, y) {
                return Some(LookHit::PillOwn);
            }
            if self.look.pill_own {
                if let Some(i) = (0..PILL_COLORS).find(|&i| inside(pill_dot_rect(i), x, y)) {
                    return Some(LookHit::PillColor(i));
                }
            }
        }
        for k in 0..4 {
            if page_of(k) == self.page && self.enabled(k) && inside(slider_rect(k), x, y) {
                return Some(LookHit::Slider(k));
            }
        }
        if self.page == 1 && self.look.glass {
            for i in 0..BARS.len() {
                if inside(bar_dot_rect(i), x, y) {
                    return Some(LookHit::Bar(i));
                }
            }
        }
        for i in 0..21 {
            if inside(dot_rect(i), x, y) {
                return Some(LookHit::Dot(i));
            }
        }
        for i in 0..3 {
            if inside(self.pill.music[i], x, y) {
                return Some(LookHit::Music(i));
            }
            if inside(self.pill.idle[i], x, y) {
                return Some(LookHit::Idle(i));
            }
        }
        None
    }

    fn set_slider(&mut self, k: usize, f: f32, glide: bool) {
        let f = f.clamp(0.0, 1.0);
        let v = (f * 100.0).round() as u8;
        if glide {
            self.shown[k].go(f, 0.17, Ease::CubicOut);
        } else {
            self.shown[k].set(f);
        }
        let (old, event) = match k {
            0 => (&mut self.look.alpha, LookEvent::Tint(0.09)),
            1 => (&mut self.look.refract, LookEvent::Refract),
            2 => (&mut self.look.bar_alpha, LookEvent::Bar),
            _ => (&mut self.look.pill_alpha, LookEvent::Tint(0.09)),
        };
        if *old == v {
            return;
        }
        *old = v;
        self.events.push(event);
    }

    /// The pointer on a slider: the place of the bubble.
    fn place_tip(&mut self, k: usize, x: f32) {
        let r = slider_rect(k);
        let dx = x - r.0;
        self.tip[k] = ((dx - 25.0).clamp(0.0, r.2 - 50.0), (dx / r.2).clamp(0.0, 1.0));
    }

    /// The button of the mouse goes down (`x` = place in the section).
    pub fn press(&mut self, h: LookHit, x: f32) {
        if let LookHit::Slider(k) = h {
            self.drag = Some(k);
            self.drag_to(x);
        }
    }

    pub fn drag_to(&mut self, x: f32) {
        if let Some(k) = self.drag {
            let r = slider_rect(k);
            self.place_tip(k, x);
            self.set_slider(k, (x - r.0) / r.2, false);
        }
    }

    pub fn release(&mut self) {
        if self.drag.take().is_some() {
            self.events.push(LookEvent::Save);
        }
    }

    /// The button went up over the same thing it went down on.
    pub fn click(&mut self, h: LookHit) {
        let ease = Ease::CubicOut;
        match h {
            LookHit::Theme(i) if i < 15 => {
                self.look.theme = i;
                for (k, t) in self.theme_sel.iter_mut().enumerate() {
                    t.go(if k == i { 1.0 } else { 0.0 }, 0.26, ease);
                }
                self.events.extend([LookEvent::Tint(0.34), LookEvent::Save]);
            }
            LookHit::Switch => {
                self.look.glass = !self.look.glass;
                self.glass_sw.turn(self.look.glass);
                self.events.extend([LookEvent::Glass, LookEvent::Save]);
            }
            LookHit::PillOwn => {
                self.look.pill_own = !self.look.pill_own;
                self.own_sw.turn(self.look.pill_own);
                self.events.extend([LookEvent::Tint(0.2), LookEvent::Save]);
            }
            LookHit::PillColor(i) if i < PILL_COLORS => {
                self.look.pill_color = i;
                self.events.extend([LookEvent::Tint(0.2), LookEvent::Save]);
            }
            LookHit::Page(i) if i < PAGES.len() && i != self.page => {
                self.page = i;
                for (k, t) in self.page_sel.iter_mut().enumerate() {
                    t.go(if k == i { 1.0 } else { 0.0 }, 0.22, ease);
                }
                self.page_a.set(0.0);
                self.page_a.go(1.0, 0.24, ease);
            }
            LookHit::Bar(i) if i < BARS.len() => {
                self.look.bar = i;
                self.events.extend([LookEvent::Bar, LookEvent::Save]);
            }
            LookHit::Dot(i) if i < 21 => {
                self.look.accent = ACCENTS[i];
                self.accent.go(rgba(ACCENTS[i]), 0.32, ease);
                self.events.extend([LookEvent::Tint(0.32), LookEvent::Save]);
            }
            LookHit::Music(i) if i < 3 => {
                self.look.music_text = MUSIC[i].2;
                for k in 0..3 {
                    self.chip_sel[k].go(if k == i { 1.0 } else { 0.0 }, 0.26, ease);
                }
                self.events.extend([LookEvent::Pill, LookEvent::Save]);
            }
            LookHit::Idle(i) if i < 3 => {
                self.look.idle_text = IDLE[i].2;
                for k in 0..3 {
                    self.chip_sel[3 + k].go(if k == i { 1.0 } else { 0.0 }, 0.26, ease);
                }
                self.events.extend([LookEvent::Pill, LookEvent::Save]);
            }
            _ => {}
        }
    }

    /// The wheel over a slider moves it by 5 % a notch. `false` = the wheel is not used here.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) -> bool {
        for k in 0..4 {
            if page_of(k) == self.page && self.enabled(k) && inside(slider_rect(k), x, y) {
                let v = [self.look.alpha, self.look.refract, self.look.bar_alpha, self.look.pill_alpha][k];
                self.set_slider(k, v as f32 / 100.0 + 0.05 * notches, true);
                self.events.push(LookEvent::Save);
                return true;
            }
        }
        false
    }

    /// Moves the animations. `pointer` = place in the section. Returns true while something moves.
    pub fn step(&mut self, dt: f32, pointer: Option<(f32, f32)>, hover: Option<LookHit>, down: Option<LookHit>) -> bool {
        let mut busy = false;
        let held = |h: LookHit| (hover == Some(h), hover == Some(h) && down == Some(h));
        for (i, b) in self.themes.iter_mut().enumerate() {
            let (o, p) = held(LookHit::Theme(i));
            b.update(Kind::Ico, o, p);
            busy |= b.step(dt);
        }
        for (i, b) in self.dots.iter_mut().enumerate() {
            let (o, p) = held(LookHit::Dot(i));
            b.update(Kind::Dot, o, p);
            busy |= b.step(dt);
        }
        for (i, b) in self.chips.iter_mut().enumerate() {
            let (o, p) = held(if i < 3 { LookHit::Music(i) } else { LookHit::Idle(i - 3) });
            b.update(Kind::Ico, o, p);
            busy |= b.step(dt);
        }
        for (i, b) in self.pages.iter_mut().enumerate() {
            let (o, p) = held(LookHit::Page(i));
            b.update(Kind::Ico, o, p);
            busy |= b.step(dt);
        }
        for (i, b) in self.bar_dots.iter_mut().enumerate() {
            let (o, p) = held(LookHit::Bar(i));
            b.update(Kind::Dot, o, p);
            busy |= b.step(dt);
        }
        for (i, b) in self.pill_dots.iter_mut().enumerate() {
            let (o, p) = held(LookHit::PillColor(i));
            b.update(Kind::Dot, o, p);
            busy |= b.step(dt);
        }
        self.glass_sw.hover(hover == Some(LookHit::Switch));
        self.own_sw.hover(hover == Some(LookHit::PillOwn));
        busy |= self.glass_sw.step(dt);
        busy |= self.own_sw.step(dt);
        for k in 0..4 {
            let drag = self.drag == Some(k);
            let over = hover == Some(LookHit::Slider(k));
            self.sl[k].update(over, drag, false);
            if over && !drag {
                if let Some((x, _)) = pointer {
                    self.place_tip(k, x);
                }
            }
            busy |= self.sl[k].step(dt);
            busy |= self.shown[k].step(dt);
        }
        for t in self.theme_sel.iter_mut().chain(self.chip_sel.iter_mut()).chain(self.page_sel.iter_mut()) {
            busy |= t.step(dt);
        }
        busy |= self.page_a.step(dt);
        busy |= self.accent.step(dt);
        if self.popped && self.pop < POP_END {
            self.pop += dt;
            busy = true;
        }
        busy
    }

    /// What the tab looks like.
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for b in self.themes.iter().chain(&self.dots).chain(&self.chips).chain(&self.pages).chain(&self.bar_dots).chain(&self.pill_dots) {
            (q(b.hov.v), q(b.sc.v)).hash(&mut h);
        }
        for t in self.theme_sel.iter().chain(&self.chip_sel).chain(&self.page_sel) {
            q(t.v).hash(&mut h);
        }
        (self.page, q(self.page_a.v), self.look.bar, self.look.bar_alpha).hash(&mut h);
        (self.look.pill_own, self.look.pill_color, self.look.pill_alpha).hash(&mut h);
        for k in 0..4 {
            let sl = &self.sl[k];
            (q(sl.th.v), q(sl.knob_a.v), q(sl.knob_s.v), q(sl.tip_a.v), q(self.shown[k].v)).hash(&mut h);
            (q(self.tip[k].0 / 8.0), (self.tip[k].1 * 100.0) as i32).hash(&mut h);
        }
        (self.glass_sw.look(), self.own_sw.look(), q(self.pop)).hash(&mut h);
        self.accent.value().map(|v| v.round() as i32).hash(&mut h);
        (self.look.theme, self.look.accent, self.look.glass, self.look.alpha, self.look.refract).hash(&mut h);
        h.finish()
    }

    // ------------------------------------------------------------------ drawing

    pub fn draw(&self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round() as u32, (H * s).round() as u32).expect("pixmap");
        // the card of the glass has the chips of its pages in the place of a title
        for (i, title) in ["ТЕМА СТЕКЛА", "", "АКЦЕНТНЫЙ ЦВЕТ", "ТЕКСТ ПИЛЮЛИ"].iter().enumerate() {
            let (x, y) = card(i);
            if let Some(p) = rrect(x * s, y * s, CARD_W * s, CARD_H * s, 22.0 * s) {
                fill(&mut pm, &p, white(0.078), None);
            }
            if let Some(p) = rrect((x + 0.5) * s, (y + 0.5) * s, (CARD_W - 1.0) * s, (CARD_H - 1.0) * s, 21.5 * s) {
                stroke(&mut pm, &p, white(0.11), 1.0 * s, false, None);
            }
            fonts.draw(&mut pm, title, (x + 19.0) * s, (y + 15.0 + ASC * 10.5) * s, 10.5 * s, white(0.5), true);
        }
        self.draw_themes(&mut pm, fonts, s);
        self.draw_accent(&mut pm, fonts, s);
        self.draw_pill(&mut pm, fonts, s);
        // the glass card is last: the bubble of a slider lies over everything
        self.draw_glass(&mut pm, fonts, s);
        pm
    }

    /// A chip: a pale plate that turns white (and its text dark) when it is chosen.
    #[allow(clippy::too_many_arguments)]
    fn draw_chip(pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, b: Btn, sel: f32, alpha: f32, dy: f32, text: &str, px: f32, dot: Option<Option<[u8; 3]>>) {
        let k = b.sc.v;
        let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0 + dy);
        let sel = sel.clamp(0.0, 1.0);
        let mix = |a: f32, z: f32| (a + (z - a) * sel).round().clamp(0.0, 255.0) as u8;
        let fade = |v: u8| (v as f32 * alpha).round() as u8;
        let path = rrect((cx - r.2 * k / 2.0) * s, (cy - r.3 * k / 2.0) * s, r.2 * k * s, r.3 * k * s, 12.0 * k * s);
        if let Some(p) = &path {
            fill(pm, p, [mix(255.0, 242.0), mix(255.0, 242.0), mix(255.0, 242.0), fade(mix(34.0, 255.0))], None);
            if b.hov.v > 0.003 {
                fill(pm, p, white(b.hov.v * alpha), None);
            }
        }
        let col = [mix(255.0, 16.0), mix(255.0, 16.0), mix(255.0, 20.0), fade(255)];
        let room = r.2 - 12.0 - if dot.is_some() { 16.0 } else { 0.0 };
        let text = fonts.fit(text, px, true, room);
        let tw = fonts.measure(&text, px, true);
        let w = tw + if dot.is_some() { 16.0 } else { 0.0 };
        // from the middle of the chip, everything grows with it
        let at = |v: f32| (cx + (v - w / 2.0) * k) * s;
        let mut tx = 0.0;
        if let Some(colour) = dot {
            if let Some(p) = PathBuilder::from_circle(at(5.0), cy * s, 5.0 * k * s) {
                match colour {
                    Some(c) => fill(pm, &p, [c[0], c[1], c[2], fade(255)], None),
                    None => {
                        let stop = |o: f32, c: [u8; 3]| GradientStop::new(o, Color::from_rgba8(c[0], c[1], c[2], fade(255)));
                        let stops = vec![stop(0.0, AUTO_COLORS[0]), stop(0.5, AUTO_COLORS[1]), stop(1.0, AUTO_COLORS[2])];
                        let d = 5.0 * k * s;
                        let (a, z) = (Point::from_xy(at(5.0) - d, cy * s - d), Point::from_xy(at(5.0) + d, cy * s + d));
                        if let Some(sh) = LinearGradient::new(a, z, stops, SpreadMode::Pad, Transform::identity()) {
                            fill_shader(pm, &p, sh, None);
                        }
                    }
                }
            }
            tx = 16.0;
        }
        fonts.draw(pm, &text, at(tx), (cy + (ASC - LINE / 2.0) * px * k) * s, px * k * s, col, true);
    }

    fn draw_themes(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        for (i, (_, name, colour)) in THEMES.iter().enumerate() {
            // the chips pop in one after another the first time
            let t = if self.popped { ((self.pop - (0.034 * i as f32).min(0.42)) / 0.32).clamp(0.0, 1.0) } else { 1.0 };
            if t <= 0.0 {
                continue;
            }
            let dy = 6.0 * (1.0 - Ease::CubicOut.at(t));
            Self::draw_chip(pm, fonts, s, theme_rect(i), self.themes[i], self.theme_sel[i].v, t, dy, name, 11.0, Some(*colour));
        }
    }

    fn draw_glass(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        for i in 0..PAGES.len() {
            Self::draw_chip(pm, fonts, s, self.page_rects[i], self.pages[i], self.page_sel[i].v, 1.0, 0.0, PAGES[i], 10.5, None);
        }
        // a page that was just turned to fades in and glides up a little
        let fade = self.page_a.v.clamp(0.0, 1.0);
        let dy = 6.0 * (1.0 - fade);
        match self.page {
            0 => self.draw_glass_page(pm, fonts, s, fade, dy),
            1 => self.draw_bar_page(pm, fonts, s, fade, dy),
            _ => self.draw_own_page(pm, fonts, s, fade, dy),
        }
    }

    fn draw_glass_page(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, fade: f32, dy: f32) {
        let x = glass_x();
        let top = card(1).1 + GLASS_TOP + dy;
        let base = |line_top: f32| (line_top + ASC * 11.5) * s;
        fonts.draw(pm, "Жидкое стекло", x * s, base(top + (23.0 - ROW_TXT) / 2.0), 11.5 * s, white(0.92 * fade), false);

        let mut r = switch_rect();
        r.1 += dy;
        self.glass_sw.draw(pm, s, r, fade);

        // ---- the sliders (pale while the glass is off)
        for (k, label) in ["Прозрачность", "Преломление"].iter().enumerate() {
            self.draw_setting(pm, fonts, s, k, label, fade, dy);
        }
    }

    /// The colour of the strip with the tabs and its transparency.
    fn draw_bar_page(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, fade: f32, dy: f32) {
        let x = glass_x();
        let a = fade * if self.look.glass { 1.0 } else { 0.4 };
        fonts.draw(pm, "Цвет", x * s, (card(1).1 + TABS_TOP + dy + ASC * 11.5) * s, 11.5 * s, white(0.92 * a), false);
        for (i, (_, colour)) in BARS.iter().enumerate() {
            let mut r = bar_dot_rect(i);
            r.1 += dy;
            let c = colour.unwrap_or(self.look.accent);
            draw_dot(pm, s, r, self.bar_dots[i], &[c], i == self.look.bar, a);
            if colour.is_none() {
                self.mark_accent(pm, fonts, s, r, self.bar_dots[i], c, a);
            }
        }
        self.draw_setting(pm, fonts, s, 2, "Прозрачность", fade, dy);
    }

    /// The closed pill: following the panel, or with a colour and a transparency of its own.
    fn draw_own_page(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, fade: f32, dy: f32) {
        let x = glass_x();
        let top = card(1).1 + OWN_TOP + dy;
        fonts.draw(pm, "Настроить отдельно", x * s, (top + (23.0 - ROW_TXT) / 2.0 + ASC * 11.5) * s, 11.5 * s, white(0.92 * fade), false);
        let mut r = own_switch_rect();
        r.1 += dy;
        self.own_sw.draw(pm, s, r, fade);

        let a = fade * if self.look.pill_own { 1.0 } else { 0.4 };
        let line = top + 23.0 + 10.0;
        fonts.draw(pm, "Цвет", x * s, (line + ASC * 11.5) * s, 11.5 * s, white(0.92 * a), false);
        self.draw_sample(pm, fonts, s, (x + IN_W - 76.0, line - 2.0, 76.0, 19.0), a);
        for i in 0..PILL_COLORS {
            let mut r = pill_dot_rect(i);
            r.1 += dy;
            match i.checked_sub(1) {
                // the colour of the panel: it changes with the theme (the colours of "Авто")
                None => draw_dot(pm, s, r, self.pill_dots[i], &AUTO_COLORS, self.look.pill_color == 0, a),
                Some(b) => {
                    let c = BARS[b].1.unwrap_or(self.look.accent);
                    draw_dot(pm, s, r, self.pill_dots[i], &[c], i == self.look.pill_color, a);
                    if BARS[b].1.is_none() {
                        self.mark_accent(pm, fonts, s, r, self.pill_dots[i], c, a);
                    }
                }
            }
        }
        self.draw_setting(pm, fonts, s, 3, "Прозрачность", fade, dy);
    }

    /// A little closed pill as it is going to look.
    fn draw_sample(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, alpha: f32) {
        let l = self.look;
        // the colour of the panel is dark with a part of the theme (or of the accent) in it
        let c = l.pill_rgb().unwrap_or_else(|| {
            let t = l.theme_color().unwrap_or(l.accent);
            let mix = |base: u32, v: u8| (base + v as u32 * 3 / 10).min(255) as u8;
            [mix(11, t[0]), mix(11, t[1]), mix(15, t[2])]
        });
        let cover = l.pill_cover();
        let Some(p) = rrect(r.0 * s, r.1 * s, r.2 * s, r.3 * s, r.3 / 2.0 * s) else { return };
        fill(pm, &p, [c[0], c[1], c[2], (cover * alpha).round() as u8], None);
        stroke(pm, &p, white(0.34 * alpha), 1.0 * s, false, None);
        let ink = if dark_ink(c, cover / 255.0, 0.25, false) { [22, 22, 28, (255.0 * alpha).round() as u8] } else { white(0.95 * alpha) };
        fonts.draw_center(pm, "12:34", (r.0 + r.2 / 2.0) * s, (r.1 + r.3 / 2.0 + 0.38 * 10.5) * s, 10.5 * s, ink, true);
    }

    /// The dot of the accent is marked: it changes with the accent colour.
    #[allow(clippy::too_many_arguments)]
    fn mark_accent(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, b: Btn, c: [u8; 3], a: f32) {
        let light = 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32 > 150.0;
        let ink = if light { [16, 16, 20, (255.0 * a) as u8] } else { white(a) };
        let k = b.sc.v;
        fonts.draw_center(pm, "А", (r.0 + 12.0) * s, (r.1 + 12.0 + 4.0 * k) * s, 11.0 * k * s, ink, true);
    }

    /// A label and the slider under it.
    #[allow(clippy::too_many_arguments)]
    fn draw_setting(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, k: usize, label: &str, fade: f32, dy: f32) {
        let a = fade * if self.enabled(k) { 1.0 } else { 0.4 };
        let mut r = slider_rect(k);
        r.1 += dy;
        fonts.draw(pm, label, r.0 * s, (r.1 - 8.0 - ROW_TXT + ASC * 11.5) * s, 11.5 * s, white(0.92 * a), false);
        let tip = format!("{}%", (self.tip[k].1 * 100.0).round() as i32);
        draw_slider(pm, fonts, s, r, self.shown[k].v, self.sl[k], self.tip[k], &tip, a);
    }

    fn draw_accent(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        for (i, c) in ACCENTS.iter().enumerate() {
            draw_dot(pm, s, dot_rect(i), self.dots[i], &[*c], *c == self.look.accent, 1.0);
        }
        let (x, y) = (card(2).0 + 19.0, card(2).1 + ACC_TOP + DOTS_H + 8.0);
        let c = self.accent.value().map(|v| v.round().clamp(0.0, 255.0) as u8);
        if let Some(p) = rrect(x * s, y * s, IN_W * s, 8.0 * s, 4.0 * s) {
            fill(pm, &p, [c[0], c[1], c[2], 255], None);
        }
        let t = fonts.fit("Цвет эквалайзера, прогресса и подсветки", 10.5, false, IN_W);
        fonts.draw(pm, &t, x * s, (y + 8.0 + 7.0 + ASC * 10.5) * s, 10.5 * s, white(0.44), false);
    }

    fn draw_pill(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32) {
        let x = card(3).0 + 19.0;
        for (top, text) in [(self.pill.label1, "Когда играет музыка"), (self.pill.label2, "В покое")] {
            fonts.draw(pm, text, x * s, (top + ASC * 11.0) * s, 11.0 * s, white(0.627), false);
        }
        for i in 0..3 {
            Self::draw_chip(pm, fonts, s, self.pill.music[i], self.chips[i], self.chip_sel[i].v, 1.0, 0.0, MUSIC[i].1, 11.5, None);
            Self::draw_chip(pm, fonts, s, self.pill.idle[i], self.chips[3 + i], self.chip_sel[3 + i].v, 1.0, 0.0, IDLE[i].1, 11.5, None);
        }
    }

    // ------------------------------------------------------------------ places for tests and the preview

    pub fn theme_at(i: usize) -> (f32, f32) {
        middle(theme_rect(i))
    }
    pub fn switch_at() -> (f32, f32) {
        middle(switch_rect())
    }
    pub fn slider_at(k: usize, f: f32) -> (f32, f32) {
        let r = slider_rect(k);
        (r.0 + r.2 * f, r.1 + r.3 / 2.0)
    }
    pub fn page_at(&self, i: usize) -> (f32, f32) {
        middle(self.page_rects[i])
    }
    pub fn bar_at(i: usize) -> (f32, f32) {
        middle(bar_dot_rect(i))
    }
    pub fn own_switch_at() -> (f32, f32) {
        middle(own_switch_rect())
    }
    pub fn pill_color_at(i: usize) -> (f32, f32) {
        middle(pill_dot_rect(i))
    }
    pub fn dot_at(i: usize) -> (f32, f32) {
        middle(dot_rect(i))
    }
    pub fn music_at(&self, i: usize) -> (f32, f32) {
        middle(self.pill.music[i])
    }
    pub fn idle_at(&self, i: usize) -> (f32, f32) {
        middle(self.pill.idle[i])
    }
}

/// A dot of a colour (or of several, one running into another): ringed when it is the chosen one, and faintly under the
/// pointer.
fn draw_dot(pm: &mut Pixmap, s: f32, r: Rect4, b: Btn, colours: &[[u8; 3]], chosen: bool, alpha: f32) {
    let k = b.sc.v;
    let (cx, cy) = (r.0 + 12.0, r.1 + 12.0);
    let ring = |pm: &mut Pixmap, width: f32, a: f32| {
        let side = (32.0 - width) * k;
        if let Some(p) = rrect((cx - side / 2.0) * s, (cy - side / 2.0) * s, side * s, side * s, 15.0 * k * s) {
            stroke(pm, &p, white(a * alpha), width * k * s, false, None);
        }
    };
    if chosen {
        ring(pm, 1.6, 0.95);
    }
    if b.hov.v > 0.003 {
        ring(pm, 1.2, 0.6 * b.hov.v);
    }
    let opacity = (255.0 * alpha).round() as u8;
    match colours {
        [c] => circle(pm, cx * s, cy * s, 12.0 * k * s, [c[0], c[1], c[2], opacity]),
        _ => {
            let last = (colours.len() - 1) as f32;
            let stops = colours.iter().enumerate().map(|(i, c)| GradientStop::new(i as f32 / last, Color::from_rgba8(c[0], c[1], c[2], opacity))).collect();
            let d = 12.0 * k;
            let (from, to) = (Point::from_xy((cx - d) * s, (cy - d) * s), Point::from_xy((cx + d) * s, (cy + d) * s));
            if let (Some(p), Some(sh)) = (PathBuilder::from_circle(cx * s, cy * s, 12.0 * k * s), LinearGradient::new(from, to, stops, SpreadMode::Pad, Transform::identity())) {
                fill_shader(pm, &p, sh, None);
            }
        }
    }
    if let Some(p) = PathBuilder::from_circle(cx * s, cy * s, 11.5 * k * s) {
        stroke(pm, &p, white(0.28 * alpha), 1.0 * k * s, false, None);
    }
}

/// Dark letters on a pill of this colour, `cover` (0..1) of it over what is `behind` (brightness 0..1)? `was` = they are
/// dark now: they do not flicker while the brightness behind hovers about the border.
pub fn dark_ink(c: [u8; 3], cover: f32, behind: f32, was: bool) -> bool {
    let light = (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) / 255.0;
    let light = light * cover + behind * (1.0 - cover);
    light > if was { 0.56 } else { 0.66 }
}

fn middle(r: Rect4) -> (f32, f32) {
    (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    #[test]
    fn settings_survive_the_file_and_broken_values_keep_defaults() {
        let l = Look { theme: 5, accent: [10, 132, 255], glass: false, alpha: 20, refract: 0, bar: 3, bar_alpha: 5, pill_own: true, pill_color: 4, pill_alpha: 90, music_text: MusicText::Both, idle_text: IdleText::Date };
        let p = l.pairs();
        assert_eq!(Look::parse(|n| p.iter().find(|x| x.0 == n).map(|x| x.1.clone())), l);
        assert_eq!(Look::parse(|_| None), Look::default());
        let bad = Look::parse(|n| Some(match n { "glassAlpha" => "500".into(), "glass" => "1".into(), _ => "???".to_string() }));
        assert_eq!(bad, Look { alpha: 100, ..Look::default() });
    }

    #[test]
    fn four_cards_fill_the_section_and_their_contents_stay_inside() {
        let Some(mut f) = test_fonts() else { return };
        let mut v = LookView::new();
        v.prepare(&mut f);
        assert_eq!(card(3).0 + CARD_W, W);
        assert_eq!(card(3).1 + CARD_H, H);
        let within = |r: Rect4, i: usize| {
            let (x, y) = card(i);
            assert!(r.0 >= x + 19.0 && r.0 + r.2 <= x + 19.0 + IN_W + 0.01 && r.1 >= y + BODY_Y - 0.01 && r.1 + r.3 <= y + CARD_H - 14.0, "{r:?} in card {i}");
        };
        (0..15).for_each(|i| within(theme_rect(i), 0));
        within(switch_rect(), 1);
        (0..4).for_each(|k| within(slider_rect(k), 1));
        (0..BARS.len()).for_each(|i| within(bar_dot_rect(i), 1));
        within(own_switch_rect(), 1);
        (0..PILL_COLORS).for_each(|i| within(pill_dot_rect(i), 1));
        // the chips of the pages: one after another on the title line of the card
        assert!(v.page_rects[0].0 >= card(1).0 + 10.0 && v.page_rects.windows(2).all(|w| w[0].0 + w[0].2 < w[1].0));
        let last = v.page_rects[PAGES.len() - 1];
        assert!(last.0 + last.2 <= card(1).0 + CARD_W - 10.0 && last.1 + PAGE_H <= card(1).1 + BODY_Y);
        (0..21).for_each(|i| within(dot_rect(i), 2));
        (0..3).for_each(|i| {
            within(v.pill.music[i], 3);
            within(v.pill.idle[i], 3);
        });
    }

    #[test]
    fn clicks_change_the_settings_and_say_what_to_do() {
        let Some(mut f) = test_fonts() else { return };
        let mut v = LookView::new();
        v.prepare(&mut f);
        for (p, h) in [
            (LookView::theme_at(2), LookHit::Theme(2)),
            (LookView::switch_at(), LookHit::Switch),
            (LookView::dot_at(15), LookHit::Dot(15)),
            (v.music_at(2), LookHit::Music(2)),
            (v.idle_at(1), LookHit::Idle(1)),
        ] {
            assert_eq!(v.hit_test(p.0, p.1), Some(h));
            v.click(h);
        }
        assert_eq!(v.look, Look { theme: 2, accent: [10, 132, 255], glass: false, music_text: MusicText::Both, idle_text: IdleText::Clock, ..Look::default() });
        assert_eq!(v.take_events().iter().filter(|e| **e == LookEvent::Save).count(), 5);
        // the sliders sleep while the glass is off
        let p = LookView::slider_at(0, 0.5);
        assert_eq!(v.hit_test(p.0, p.1), None);
        assert!(!v.wheel(p.0, p.1, 1.0));
    }

    #[test]
    fn the_second_page_sets_the_strip_with_the_tabs() {
        let Some(mut f) = test_fonts() else { return };
        let mut v = LookView::new();
        v.prepare(&mut f);
        // on the first page the colours are not there
        let dot = LookView::bar_at(1);
        assert_ne!(v.hit_test(dot.0, dot.1), Some(LookHit::Bar(1)));
        let p = v.page_at(1);
        assert_eq!(v.hit_test(p.0, p.1), Some(LookHit::Page(1)));
        v.click(LookHit::Page(1));
        assert!(v.take_events().is_empty());
        assert_eq!(v.hit_test(dot.0, dot.1), Some(LookHit::Bar(1)));
        let sw = LookView::switch_at();
        assert_ne!(v.hit_test(sw.0, sw.1), Some(LookHit::Switch));
        v.click(LookHit::Bar(1));
        assert_eq!((v.look.bar, v.look.bar_color()), (1, [0, 0, 0]));
        assert_eq!(v.take_events(), vec![LookEvent::Bar, LookEvent::Save]);
        v.click(LookHit::Bar(2));
        assert_eq!(v.look.bar_color(), v.look.accent);
        v.take_events();
        let p = LookView::slider_at(2, 0.25);
        v.press(LookHit::Slider(2), p.0);
        v.release();
        assert_eq!(v.look.bar_alpha, 25);
        assert_eq!(v.take_events(), vec![LookEvent::Bar, LookEvent::Save]);
        assert!(v.wheel(p.0, p.1, 1.0));
        assert_eq!(v.look.bar_alpha, 30);
        // back to the first page: its slider answers again, the one of the strip does not
        v.click(LookHit::Page(0));
        v.take_events();
        assert!(!v.wheel(p.0, p.1, 1.0));
        assert_eq!(v.look.bar_alpha, 30);
        // without the glass the strip is not there to be coloured
        v.click(LookHit::Switch);
        v.click(LookHit::Page(1));
        assert_eq!(v.hit_test(dot.0, dot.1), None);
    }

    #[test]
    fn the_third_page_sets_the_closed_pill_apart() {
        let Some(mut f) = test_fonts() else { return };
        let mut v = LookView::new();
        v.prepare(&mut f);
        let p = v.page_at(2);
        assert_eq!(v.hit_test(p.0, p.1), Some(LookHit::Page(2)));
        v.click(LookHit::Page(2));
        // following the panel: the colours and the slider sleep
        let dot = LookView::pill_color_at(1);
        let slider = LookView::slider_at(3, 0.25);
        assert_eq!(v.hit_test(dot.0, dot.1), None);
        assert_eq!(v.hit_test(slider.0, slider.1), None);
        let sw = LookView::own_switch_at();
        assert_eq!(v.hit_test(sw.0, sw.1), Some(LookHit::PillOwn));
        v.click(LookHit::PillOwn);
        assert!(v.look.pill_own);
        assert_eq!(v.take_events(), vec![LookEvent::Tint(0.2), LookEvent::Save]);
        assert_eq!(v.hit_test(dot.0, dot.1), Some(LookHit::PillColor(1)));
        assert_eq!(v.look.pill_rgb(), None, "the colour of the panel until one is chosen");
        v.click(LookHit::PillColor(1));
        assert_eq!(v.look.pill_rgb(), Some([255, 255, 255]));
        v.click(LookHit::PillColor(3));
        assert_eq!(v.look.pill_rgb(), Some(v.look.accent));
        v.take_events();
        v.press(LookHit::Slider(3), slider.0);
        v.release();
        assert_eq!(v.look.pill_alpha, 25);
        assert_eq!(v.take_events(), vec![LookEvent::Tint(0.09), LookEvent::Save]);
        assert!(v.wheel(slider.0, slider.1, -1.0));
        assert_eq!(v.look.pill_alpha, 20);
        // it works without the glass too: a pill of a colour over the screen
        v.click(LookHit::Page(0));
        v.click(LookHit::Switch);
        v.click(LookHit::Page(2));
        assert_eq!(v.hit_test(dot.0, dot.1), Some(LookHit::PillColor(1)));
        assert_eq!(v.look.pill_cover(), 204.0);
        v.look.pill_alpha = 100;
        assert_eq!(v.look.pill_cover(), 2.0, "never quite nothing: clicks would go through");
        // dark letters on light pills only, without flicker at the border
        assert!(dark_ink([255, 255, 255], 1.0, 0.0, false) && !dark_ink([0, 0, 0], 1.0, 1.0, false));
        assert!(!dark_ink([255, 255, 255], 0.1, 0.2, false) && dark_ink([255, 255, 255], 0.1, 0.9, false));
        assert!(!dark_ink([160, 160, 160], 1.0, 0.0, false) && dark_ink([160, 160, 160], 1.0, 0.0, true));
    }

    #[test]
    fn sliders_follow_the_mouse_and_the_wheel() {
        let mut v = LookView::new();
        let p = LookView::slider_at(0, 0.3);
        v.press(LookHit::Slider(0), p.0);
        assert_eq!(v.look.alpha, 30);
        v.drag_to(-100.0);
        assert_eq!(v.look.alpha, 0);
        v.release();
        assert!(v.take_events().contains(&LookEvent::Save));
        let p = LookView::slider_at(1, 0.5);
        assert!(v.wheel(p.0, p.1, -2.0));
        assert_eq!(v.look.refract, 75);
        assert_eq!(v.take_events(), vec![LookEvent::Refract, LookEvent::Save]);
    }
}
