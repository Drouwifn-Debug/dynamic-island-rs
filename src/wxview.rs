//! The "Погода" tab: the saved cities as chips ("Моё место" is found by the IP address), the big card of the weather now, four
//! small cards (wind, humidity, UV, pressure), the hours ahead, the next days, and the card that searches a city by its name.
//!
//! Platform independent. The Windows layer asks the internet (`WxEvent::Request`, `WxEvent::Search`), gives the answers back
//! (`receive`, `receive_cities`) and keeps the cities in a file (`text` / `load`). The layout, the colours and the animations
//! come from the PowerShell island (`mWeather` of `Island.xaml`, `Build-WxChips`, `Render-Weather`, `Wx-Load`, `Wx-OpenSearch`).

use crate::draw::*;
use crate::field::{Field, FieldOut, Key, Mods, BOX_H};
use crate::svgpath;
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::weather::{uv_text, CityRequest, CityResult, Forecast, Found, WxIcon, WxRequest, WxResult};
use crate::widgets::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

// ---- layout (DIP, from the top left corner of the section) ----
/// a chip: padding 6 + a line of 11.5 + padding 6
const CHIP_H: f32 = 11.5 * LINE + 12.0;
/// the chips are in a wrapping row, 6 under each of them
const CHIP_ROW: f32 = CHIP_H + 6.0;
const CHIP_PX: f32 = 11.5;
const MAX_CITIES: usize = 6;
/// the big card: border 1, padding 10, the temperature (58) is the tallest thing in it
const HERO_H: f32 = 1.0 + 10.0 + 58.0 * LINE + 10.0 + 1.0;
/// the right column of the big card: city, condition, feels like, sun
const HERO_RIGHT_H: f32 = 16.0 * LINE + 3.0 + 12.5 * LINE + 3.0 + 11.5 * LINE + 2.0 + 11.5 * LINE;
/// a small card: border 1, padding 8, the label (10), 2, the value (15)
const DET_H: f32 = 1.0 + 8.0 + 10.0 * LINE + 2.0 + 15.0 * LINE + 8.0 + 1.0;
/// the hours: border 1, padding 9, the time (10.5), 6, the picture (24), 6, the value (12.5)
const HOUR_H: f32 = 1.0 + 9.0 + 10.5 * LINE + 6.0 + 24.0 + 6.0 + 12.5 * LINE + 9.0 + 1.0;
/// what the day cards hold: the day (11), 7, the picture (28), 7, the temperatures (12)
const DAY_CONTENT_H: f32 = 11.0 * LINE + 7.0 + 28.0 + 7.0 + 12.0 * LINE;

// the search card
const S_TITLE_H: f32 = 14.0 * LINE;
const S_ROW_H: f32 = 13.0 * LINE + 16.0;
const S_ROW_STEP: f32 = S_ROW_H + 4.0;
const S_MSG_H: f32 = 11.5 * LINE;
/// the room around the card for its shadow
const S_PAD: f32 = 40.0;

/// A weather is fresh for 20 minutes; a failure is tried again after 20 seconds.
const STALE_MS: i64 = 20 * 60 * 1000;
const FAIL_MS: i64 = 20 * 1000;

const MSG_FAIL: &str = "Нет данных о погоде. Проверь интернет — попробую снова";
const MSG_LOAD: &str = "Загружаю погоду…";
const MSG_HINT: &str = "Например: Казань, Минск, Tokyo";

const PLACE: i32 = -1;
const ADD: i32 = i32::MIN;

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// A colour with its alpha multiplied.
fn sa(c: [u8; 4], a: f32) -> [u8; 4] {
    [c[0], c[1], c[2], (c[3] as f32 * a.clamp(0.0, 1.0)).round() as u8]
}

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
}

/// What the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WxHit {
    /// a chip: -1 is "Моё место", 0 and up are the saved cities
    Chip(i32),
    /// the "×" of a saved city
    Del(usize),
    /// the chip "+  Город"
    Add,
    /// a found city of the search card
    Result(usize),
    Close,
    Query,
    /// the search card itself (it takes the click)
    Card,
}

/// What the view asks the platform to do.
#[derive(Clone, Debug, PartialEq)]
pub enum WxEvent {
    Request(WxRequest),
    Search(CityRequest),
    /// the file of cities has to be written
    Save,
    /// text for the clipboard (Ctrl+C, Ctrl+X in the search box)
    Clip(String),
}

struct Chip {
    /// `PLACE`, the number of the city, or `ADD`
    idx: i32,
    label: String,
    w: f32,
    x: f32,
    y: f32,
    btn: Btn,
    del: Btn,
    /// 0 = not chosen, 1 = chosen (the colours move over 260 ms)
    sel: Tween,
    /// the "×" shows while the pointer is over the chip
    del_a: Tween,
    hover: bool,
    a: Tween,
    dy: Tween,
}

impl Chip {
    fn deletable(&self) -> bool {
        self.idx >= 0
    }

    fn rect(&self) -> Rect4 {
        (self.x, self.y, self.w, CHIP_H)
    }

    fn del_rect(&self) -> Rect4 {
        (self.x + self.w - 5.0 - 18.0, self.y + (CHIP_H - 18.0) / 2.0, 18.0, 18.0)
    }

    fn pop(&mut self, i: usize) {
        let delay = (0.034 * i as f32).min(0.42);
        self.a.set(0.0);
        self.a.go_after(1.0, 0.32, delay, Ease::Linear);
        self.dy.set(6.0);
        self.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
    }
}

/// An element that fades in and rises (`Pop-In`).
#[derive(Clone, Copy)]
struct Pop {
    a: Tween,
    dy: Tween,
}

impl Pop {
    fn new() -> Pop {
        Pop { a: Tween::new(1.0), dy: Tween::new(0.0) }
    }

    fn start(&mut self, i: usize, dy: f32) {
        let delay = (0.034 * i as f32).min(0.42);
        self.a.set(0.0);
        self.a.go_after(1.0, 0.32, delay, Ease::Linear);
        self.dy.set(dy);
        self.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
    }

    fn step(&mut self, dt: f32) -> bool {
        let a = self.a.step(dt);
        let b = self.dy.step(dt);
        a || b
    }
}

// the pops: the big card, the four small cards, the hours card, eight hours, five days
const P_HERO: usize = 0;
const P_DET: usize = 1;
const P_HOURS: usize = 5;
const P_HOUR: usize = 6;
const P_DAY: usize = 14;
const POPS: usize = 19;

struct Row {
    f: Found,
    btn: Btn,
    a: Tween,
    dy: Tween,
}

/// What came for a city: a forecast, or `None` for a failure; and when.
struct Slot {
    fc: Option<Forecast>,
    at: i64,
}

struct Cur {
    key: String,
    auto: bool,
    name: String,
    lat: Option<f64>,
    lon: Option<f64>,
    idx: i32,
}

struct Lay {
    chips_h: f32,
    hero_y: f32,
    det_y: f32,
    hour_y: f32,
    hours: bool,
    days_y: f32,
}

struct SLay {
    y: f32,
    h: f32,
    field: Rect4,
    rows: Vec<Rect4>,
    msg_y: Option<f32>,
    close: Rect4,
}

pub struct WeatherView {
    cities: Vec<City>,
    sel: i32,
    chips: Vec<Chip>,
    auto_name: String,
    slots: HashMap<String, Slot>,
    seq: u32,
    /// the clock of the interface in ms (the platform gives it)
    now: i64,
    /// what the cards show now (`None` = nothing yet: empty cards)
    shown: Option<Forecast>,
    shown_rev: u64,
    status: String,
    status_a: Tween,
    dim: Tween,
    dim_on: bool,
    pops: [Pop; POPS],
    active: bool,
    /// seconds until a failed load is tried again
    retry: Option<f32>,
    /// changes whenever the chips are made again
    rev: u64,
    icons: HashMap<WxIcon, Path>,
    out: Vec<WxEvent>,
    chip_cache: HashMap<String, f32>,
    close_w: f32,
    /// the name of the place changed: the chips are made again when the answer is taken in
    rebuild_later: bool,

    // the search card
    search: bool,
    /// still drawn (it fades out for a moment after it was closed)
    s_vis: bool,
    s_hide: f32,
    s_a: Tween,
    s_k: Tween,
    s_y: Tween,
    qbox: Field,
    q_prev: String,
    /// seconds until the typed words are sent (380 ms after the last key)
    q_wait: Option<f32>,
    q_id: u32,
    rows: Vec<Row>,
    res_msg: String,
    close: Btn,
}

impl WeatherView {
    pub fn new(fonts: &mut Fonts) -> WeatherView {
        let icons = WxIcon::ALL.iter().filter_map(|i| svgpath::parse(i.path()).map(|p| (*i, p))).collect();
        let mut v = WeatherView {
            cities: Vec::new(),
            sel: PLACE,
            chips: Vec::new(),
            auto_name: String::new(),
            slots: HashMap::new(),
            seq: 0,
            now: 0,
            shown: None,
            shown_rev: 0,
            status: String::new(),
            status_a: Tween::new(1.0),
            dim: Tween::new(1.0),
            dim_on: false,
            pops: [Pop::new(); POPS],
            active: false,
            retry: None,
            rev: 0,
            icons,
            out: Vec::new(),
            chip_cache: HashMap::new(),
            close_w: fonts.measure("Закрыть", CHIP_PX, true) + 24.0,
            rebuild_later: false,
            search: false,
            s_vis: false,
            s_hide: 0.0,
            s_a: Tween::new(0.0),
            s_k: Tween::new(1.0),
            s_y: Tween::new(0.0),
            qbox: Field::new(160),
            q_prev: String::new(),
            q_wait: None,
            q_id: 0,
            rows: Vec::new(),
            res_msg: MSG_HINT.to_string(),
            close: Btn::new(),
        };
        v.build_chips(fonts, false);
        v
    }

    // ------------------------------------------------------------------------------------------ the data

    /// The saved cities from the file: a first line `sel<TAB>number` (-1 = "Моё место") and `name<TAB>lat<TAB>lon` per line.
    pub fn load(&mut self, fonts: &mut Fonts, text: Option<&str>) {
        self.cities.clear();
        self.sel = PLACE;
        for line in text.unwrap_or("").lines() {
            let line = line.trim_end_matches('\r');
            let mut p = line.split('\t');
            let a = p.next().unwrap_or("");
            if a == "sel" {
                self.sel = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(PLACE);
                continue;
            }
            let name = a.trim();
            if name.is_empty() || self.cities.len() >= MAX_CITIES {
                continue;
            }
            let lat = p.next().and_then(|v| v.trim().parse::<f64>().ok());
            let lon = p.next().and_then(|v| v.trim().parse::<f64>().ok());
            let (lat, lon) = if lat.is_some() && lon.is_some() { (lat, lon) } else { (None, None) };
            self.cities.push(City { name: name.to_string(), lat, lon });
        }
        if self.sel < 0 || self.sel as usize >= self.cities.len() {
            self.sel = PLACE;
        }
        self.build_chips(fonts, false);
    }

    pub fn text(&self) -> String {
        let mut s = format!("sel\t{}\n", self.sel);
        for c in &self.cities {
            match (c.lat, c.lon) {
                (Some(la), Some(lo)) => s.push_str(&format!("{}\t{}\t{}\n", c.name, la, lo)),
                _ => s.push_str(&format!("{}\t\t\n", c.name)),
            }
        }
        s
    }

    pub fn cities(&self) -> &[City] {
        &self.cities
    }

    pub fn selected(&self) -> i32 {
        self.sel
    }

    pub fn take_events(&mut self) -> Vec<WxEvent> {
        std::mem::take(&mut self.out)
    }

    pub fn set_clock(&mut self, ms: i64) {
        self.now = ms;
    }

    /// The forecast on the cards (`None` = empty cards).
    pub fn shown(&self) -> Option<&Forecast> {
        self.shown.as_ref()
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn dimmed(&self) -> bool {
        self.dim_on
    }

    fn cur(&self) -> Cur {
        if self.sel >= 0 && (self.sel as usize) < self.cities.len() {
            let c = &self.cities[self.sel as usize];
            Cur { key: format!("c:{}", c.name.to_lowercase()), auto: false, name: c.name.clone(), lat: c.lat, lon: c.lon, idx: self.sel }
        } else {
            Cur { key: "auto".into(), auto: true, name: String::new(), lat: None, lon: None, idx: PLACE }
        }
    }

    fn request(&mut self, c: &Cur) {
        self.seq += 1;
        self.out.push(WxEvent::Request(WxRequest { seq: self.seq, key: c.key.clone(), auto: c.auto, name: c.name.clone(), lat: c.lat, lon: c.lon }));
    }

    fn set_dim(&mut self, on: bool) {
        if self.dim_on == on {
            return;
        }
        self.dim_on = on;
        self.dim.go(if on { 0.18 } else { 1.0 }, 0.26, Ease::Linear);
    }

    fn set_status(&mut self, text: &str) {
        if text.is_empty() {
            self.status.clear();
            self.status_a.set(0.0);
            return;
        }
        if self.status.is_empty() {
            self.status_a.set(0.0);
            self.status_a.go(1.0, 0.22, Ease::Linear);
        }
        self.status = text.to_string();
    }

    /// The tab opens: the chips come in, the weather of the chosen city is shown or loaded.
    pub fn enter(&mut self, fonts: &mut Fonts) {
        self.active = true;
        self.build_chips(fonts, true);
        self.dim_on = false;
        self.dim.set(1.0);
        self.load_now(false);
    }

    pub fn leave(&mut self) {
        self.active = false;
        self.retry = None;
        self.close_search(true);
    }

    /// `Wx-Load`: show what we have, ask again when it is old or missing.
    fn load_now(&mut self, force: bool) {
        let c = self.cur();
        let now = self.now;
        let state = match self.slots.get(&c.key) {
            Some(Slot { fc: Some(f), at }) => Some((Some(f.clone()), *at)),
            Some(Slot { fc: None, at }) => Some((None, *at)),
            None => None,
        };
        match state {
            Some((Some(f), at)) => {
                self.render(Some(f), &c);
                if force || now - at > STALE_MS {
                    self.request(&c);
                }
            }
            other => {
                self.set_dim(true);
                if let Some((None, at)) = other {
                    if now - at < FAIL_MS && !force {
                        self.set_status(MSG_FAIL);
                        self.request(&c);
                        return;
                    }
                }
                self.set_status(MSG_LOAD);
                self.request(&c);
            }
        }
    }

    /// `Render-Weather`: the cards get the data and come in one after another.
    fn render(&mut self, f: Option<Forecast>, c: &Cur) {
        let Some(f) = f else {
            self.set_dim(true);
            self.set_status(MSG_FAIL);
            if self.active {
                self.retry = Some(FAIL_MS as f32 / 1000.0);
            }
            return;
        };
        self.retry = None;
        self.set_status("");
        if f.key == "auto" {
            if self.auto_name != f.city {
                self.auto_name = f.city.clone();
                self.rebuild_later = true;
            }
        } else if !c.auto && c.lat.is_none() && c.idx >= 0 {
            if let Some(city) = self.cities.get_mut(c.idx as usize) {
                city.lat = Some(f.lat);
                city.lon = Some(f.lon);
                self.out.push(WxEvent::Save);
            }
        }
        let hours = f.hours.len();
        let days = f.days.len();
        self.shown = Some(f);
        self.shown_rev += 1;
        self.set_dim(false);
        for i in 0..P_HOURS + 1 {
            self.pops[i].start(i, 8.0);
        }
        for i in 0..8 {
            if i < hours {
                self.pops[P_HOUR + i].start(P_HOURS + 1 + i + 1, 6.0);
            }
        }
        for i in 0..5 {
            if i < days {
                self.pops[P_DAY + i].start(P_HOURS + 1 + 8 + i + 1, 8.0);
            }
        }
    }

    /// An answer of the internet. Only the answer for the chosen city changes the cards.
    pub fn receive(&mut self, fonts: &mut Fonts, r: WxResult) {
        let now = self.now;
        let mut fc = r.forecast;
        if let Some(f) = fc.as_mut() {
            f.at = now;
        }
        self.slots.insert(r.key.clone(), Slot { fc: fc.clone(), at: now });
        let c = self.cur();
        if c.key == r.key {
            self.render(fc, &c);
            if std::mem::take(&mut self.rebuild_later) {
                self.build_chips(fonts, true);
            }
        }
    }

    // ------------------------------------------------------------------------------------------ the chips

    fn chip_width(&mut self, fonts: &mut Fonts, text: &str) -> f32 {
        if let Some(w) = self.chip_cache.get(text) {
            return *w;
        }
        let w = fonts.measure(text, CHIP_PX, true);
        if self.chip_cache.len() > 200 {
            self.chip_cache.clear();
        }
        self.chip_cache.insert(text.to_string(), w);
        w
    }

    /// `Build-WxChips`: "Моё место", the saved cities and "+  Город" in a row that wraps. `pop`: they come in one after another.
    fn build_chips(&mut self, fonts: &mut Fonts, pop: bool) {
        self.rev += 1;
        let mut items: Vec<(i32, String)> = Vec::new();
        items.push((PLACE, if self.auto_name.is_empty() { "Моё место".to_string() } else { format!("Моё место · {}", self.auto_name) }));
        for (k, c) in self.cities.iter().enumerate() {
            items.push((k as i32, c.name.clone()));
        }
        items.push((ADD, "+  Город".to_string()));
        let mut chips = Vec::new();
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for (i, (idx, label)) in items.into_iter().enumerate() {
            let pad_r = if idx >= 0 { 28.0 } else { 14.0 };
            let w = self.chip_width(fonts, &label) + 14.0 + pad_r;
            // the last chip has no room on its right, the others have 6
            let room = if idx == ADD { w } else { w + 6.0 };
            if x > 0.0 && x + room > W {
                x = 0.0;
                y += CHIP_ROW;
            }
            let mut c = Chip {
                idx,
                label,
                w,
                x,
                y,
                btn: Btn::new(),
                del: Btn::new(),
                sel: Tween::new(if idx == self.sel && idx != ADD { 1.0 } else { 0.0 }),
                del_a: Tween::new(0.0),
                hover: false,
                a: Tween::new(1.0),
                dy: Tween::new(0.0),
            };
            if pop {
                c.pop(i);
            }
            chips.push(c);
            x += room;
        }
        self.chips = chips;
    }

    /// `Sync-WxChips`: the colours of the chips move to the chosen one.
    fn sync_chips(&mut self) {
        self.rev += 1;
        let sel = self.sel;
        for c in self.chips.iter_mut() {
            if c.idx != ADD {
                c.sel.go(if c.idx == sel { 1.0 } else { 0.0 }, 0.26, Ease::Linear);
            }
        }
    }

    fn select_city(&mut self, i: i32) {
        if self.sel == i {
            return;
        }
        self.sel = i;
        self.out.push(WxEvent::Save);
        self.sync_chips();
        self.load_now(false);
    }

    fn add_city(&mut self, fonts: &mut Fonts, f: &Found) {
        let low = f.name.to_lowercase();
        if let Some(k) = self.cities.iter().position(|c| c.name.to_lowercase() == low) {
            self.sel = k as i32;
            self.out.push(WxEvent::Save);
            self.close_search(false);
            self.sync_chips();
            self.load_now(false);
            return;
        }
        if self.cities.len() >= MAX_CITIES {
            self.cities.remove(0);
        }
        self.cities.push(City { name: f.name.clone(), lat: Some(f.lat), lon: Some(f.lon) });
        self.sel = self.cities.len() as i32 - 1;
        self.out.push(WxEvent::Save);
        self.close_search(false);
        self.build_chips(fonts, true);
        self.load_now(false);
    }

    fn remove_city(&mut self, fonts: &mut Fonts, k: usize) {
        if k >= self.cities.len() {
            return;
        }
        self.cities.remove(k);
        if self.sel == k as i32 {
            self.sel = PLACE;
        } else if self.sel > k as i32 {
            self.sel -= 1;
        }
        self.out.push(WxEvent::Save);
        self.build_chips(fonts, true);
        self.load_now(false);
    }

    // ------------------------------------------------------------------------------------------ the search card

    pub fn searching(&self) -> bool {
        self.search
    }

    pub fn wants_keyboard(&self) -> bool {
        self.search
    }

    pub fn blinking(&self) -> bool {
        self.search
    }

    pub fn query(&self) -> String {
        self.qbox.text()
    }

    pub fn results(&self) -> Vec<Found> {
        self.rows.iter().map(|r| r.f.clone()).collect()
    }

    pub fn search_message(&self) -> &str {
        &self.res_msg
    }

    fn open_search(&mut self) {
        if self.search {
            return;
        }
        self.search = true;
        self.s_vis = true;
        self.s_hide = 0.0;
        self.qbox.clear();
        self.q_prev.clear();
        self.q_wait = None;
        // an answer to an older question must not come into the new card
        self.q_id += 1;
        self.rows.clear();
        self.res_msg = MSG_HINT.to_string();
        self.s_a.set(0.0);
        self.s_a.go(1.0, 0.20, Ease::Linear);
        self.s_k.set(0.96);
        self.s_k.go(1.0, 0.32, Ease::BackOut(0.6));
        self.s_y.set(-8.0);
        self.s_y.go(0.0, 0.30, Ease::CubicOut);
        self.qbox.set_focus(true);
    }

    fn close_search(&mut self, instant: bool) {
        if !self.search && !self.s_vis {
            return;
        }
        self.search = false;
        self.q_wait = None;
        self.qbox.set_focus(false);
        self.qbox.release();
        if instant {
            self.s_a.set(0.0);
            self.s_vis = false;
            self.s_hide = 0.0;
        } else {
            self.s_a.go(0.0, 0.15, Ease::Linear);
            self.s_hide = 0.18;
        }
    }

    /// The box changed: the words are sent 380 ms after the last key.
    fn edited(&mut self) {
        let t = self.qbox.text();
        if t != self.q_prev {
            self.q_prev = t;
            self.q_wait = Some(0.38);
        }
    }

    fn ask(&mut self) {
        let t = self.qbox.text();
        let t = t.trim();
        if t.chars().count() >= 2 {
            self.q_id += 1;
            self.out.push(WxEvent::Search(CityRequest { id: self.q_id, q: t.to_string() }));
            self.res_msg = "Ищу…".to_string();
        } else {
            self.rows.clear();
            self.res_msg = MSG_HINT.to_string();
        }
        self.rev += 1;
    }

    /// An answer of the city search (`Wx-PollSearch`).
    pub fn receive_cities(&mut self, r: CityResult) {
        if !self.search || r.id != self.q_id {
            return;
        }
        self.rev += 1;
        self.rows.clear();
        if !r.ok {
            self.res_msg = "Не удалось выполнить поиск. Проверь интернет".to_string();
            return;
        }
        if r.items.is_empty() {
            self.res_msg = "Ничего не нашлось".to_string();
            return;
        }
        self.res_msg.clear();
        for (i, f) in r.items.into_iter().enumerate() {
            let mut row = Row { f, btn: Btn::new(), a: Tween::new(1.0), dy: Tween::new(0.0) };
            let delay = (0.034 * i as f32).min(0.42);
            row.a.set(0.0);
            row.a.go_after(1.0, 0.32, delay, Ease::Linear);
            row.dy.set(6.0);
            row.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
            self.rows.push(row);
        }
    }

    // ------------------------------------------------------------------------------------------ keyboard

    pub fn key_down(&mut self, fonts: &mut Fonts, k: Key, m: Mods) {
        if !self.search {
            return;
        }
        match k {
            Key::Escape => self.close_search(false),
            Key::Enter => {
                if let Some(f) = self.rows.first().map(|r| r.f.clone()) {
                    self.add_city(fonts, &f);
                }
            }
            Key::Tab => {}
            _ => {
                self.qbox.key(k, m);
                for o in self.qbox.take_out() {
                    if let FieldOut::Clip(t) = o {
                        self.out.push(WxEvent::Clip(t));
                    }
                }
                self.edited();
            }
        }
    }

    /// Typed or pasted characters.
    pub fn text_input(&mut self, s: &str) {
        if self.search {
            self.qbox.insert(s);
            self.edited();
        }
    }

    /// Another window got the keyboard: the box calms down, the card stays.
    pub fn blur(&mut self) {
        self.qbox.set_focus(false);
        self.qbox.release();
    }

    // ------------------------------------------------------------------------------------------ layout

    fn lay(&self) -> Lay {
        let rows = self.chips.iter().map(|c| c.y).fold(0.0f32, f32::max) / CHIP_ROW + 1.0;
        let chips_h = rows.round() * CHIP_ROW;
        let hero_y = chips_h + 10.0;
        let det_y = hero_y + HERO_H + 8.0;
        let hour_y = det_y + DET_H + 8.0;
        let hours = self.shown.as_ref().map(|f| !f.hours.is_empty()).unwrap_or(true);
        let days_y = hour_y + if hours { HOUR_H + 8.0 } else { 0.0 };
        Lay { chips_h, hero_y, det_y, hour_y, hours, days_y }
    }

    fn s_lay(&self) -> SLay {
        let lay = self.lay();
        let y0 = lay.hero_y;
        let title_y = y0 + 13.0;
        let fy = title_y + S_TITLE_H + 10.0;
        let field = (15.0, fy, W - 30.0, BOX_H);
        let mut ry = fy + BOX_H + 8.0;
        let rows: Vec<Rect4> = (0..self.rows.len()).map(|i| (15.0, ry + i as f32 * S_ROW_STEP, W - 30.0, S_ROW_H)).collect();
        ry += self.rows.len() as f32 * S_ROW_STEP;
        let msg_y = if self.rows.is_empty() {
            let y = ry + 8.0;
            ry += 8.0 + S_MSG_H;
            Some(y)
        } else {
            None
        };
        let close = (15.0, ry + 12.0, self.close_w, CHIP_H);
        let h = close.1 + CHIP_H + 12.0 + 1.0 - y0;
        SLay { y: y0, h, field, rows, msg_y, close }
    }

    // ------------------------------------------------------------------------------------------ the pointer

    pub fn hit_test(&self, x: f32, y: f32) -> Option<WxHit> {
        if self.search {
            let sl = self.s_lay();
            if x >= 0.0 && x < W && y >= sl.y && y < sl.y + sl.h {
                for (i, r) in sl.rows.iter().enumerate() {
                    if inside(*r, x, y) {
                        return Some(WxHit::Result(i));
                    }
                }
                if inside(sl.close, x, y) {
                    return Some(WxHit::Close);
                }
                if inside(sl.field, x, y) {
                    return Some(WxHit::Query);
                }
                return Some(WxHit::Card);
            }
        }
        for c in &self.chips {
            if c.deletable() && inside(c.del_rect(), x, y) {
                return Some(WxHit::Del(c.idx as usize));
            }
            if inside(c.rect(), x, y) {
                return Some(if c.idx == ADD { WxHit::Add } else { WxHit::Chip(c.idx) });
            }
        }
        None
    }

    pub fn press(&mut self, fonts: &mut Fonts, h: WxHit, x: f32, shift: bool) {
        if h == WxHit::Query {
            let sl = self.s_lay();
            self.qbox.set_focus(true);
            self.qbox.press(fonts, x - (sl.field.0 + 1.0), shift);
        }
    }

    pub fn dragging(&self) -> bool {
        self.qbox.dragging()
    }

    pub fn drag_to(&mut self, fonts: &mut Fonts, x: f32) {
        if self.qbox.dragging() {
            let sl = self.s_lay();
            self.qbox.drag(fonts, x - (sl.field.0 + 1.0));
        }
    }

    pub fn release(&mut self) {
        self.qbox.release();
    }

    /// The button went down and up on the same thing.
    pub fn click(&mut self, fonts: &mut Fonts, h: WxHit) {
        match h {
            WxHit::Chip(i) => self.select_city(i),
            WxHit::Del(k) => self.remove_city(fonts, k),
            WxHit::Add => self.open_search(),
            WxHit::Result(i) => {
                if let Some(f) = self.rows.get(i).map(|r| r.f.clone()) {
                    self.add_city(fonts, &f);
                }
            }
            WxHit::Close => self.close_search(false),
            WxHit::Query | WxHit::Card => {}
        }
    }

    // ------------------------------------------------------------------------------------------ time moves

    /// Moves the animations. `pos` is the pointer in the section, `down` what the button went down on. Returns true while
    /// something moves.
    pub fn step(&mut self, dt: f32, pos: Option<(f32, f32)>, down: Option<WxHit>) -> bool {
        let hover = pos.and_then(|(x, y)| self.hit_test(x, y));
        let mut busy = false;
        let upd = |b: &mut Btn, kind: Kind, over: bool, pressed: bool| {
            b.update(kind, over, pressed);
            b.step(dt)
        };
        for c in self.chips.iter_mut() {
            let h_chip = if c.idx == ADD { WxHit::Add } else { WxHit::Chip(c.idx) };
            let over = hover == Some(h_chip);
            busy |= upd(&mut c.btn, Kind::Ico, over, over && down == Some(h_chip));
            if c.deletable() {
                let h_del = WxHit::Del(c.idx as usize);
                let over_x = hover == Some(h_del);
                busy |= upd(&mut c.del, Kind::Ico, over_x, over_x && down == Some(h_del));
                let on = over || over_x;
                if on != c.hover {
                    c.hover = on;
                    if on {
                        c.del_a.go(1.0, 0.14, Ease::Linear);
                    } else {
                        c.del_a.go(0.0, 0.20, Ease::Linear);
                    }
                }
            }
            busy |= c.sel.step(dt);
            busy |= c.del_a.step(dt);
            busy |= c.a.step(dt);
            busy |= c.dy.step(dt);
        }
        for (i, r) in self.rows.iter_mut().enumerate() {
            let over = hover == Some(WxHit::Result(i));
            busy |= upd(&mut r.btn, Kind::Row, over, over && down == Some(WxHit::Result(i)));
            busy |= r.a.step(dt);
            busy |= r.dy.step(dt);
        }
        let over = hover == Some(WxHit::Close);
        busy |= upd(&mut self.close, Kind::Ico, over, over && down == Some(WxHit::Close));
        for p in self.pops.iter_mut() {
            busy |= p.step(dt);
        }
        busy |= self.dim.step(dt);
        busy |= self.status_a.step(dt);
        busy |= self.qbox.step(dt);
        busy |= self.s_a.step(dt);
        busy |= self.s_k.step(dt);
        busy |= self.s_y.step(dt);
        if let Some(t) = self.q_wait {
            busy = true;
            if t - dt <= 0.0 {
                self.q_wait = None;
                self.ask();
            } else {
                self.q_wait = Some(t - dt);
            }
        }
        if self.s_hide > 0.0 {
            busy = true;
            self.s_hide -= dt;
            if self.s_hide <= 0.0 {
                self.s_hide = 0.0;
                if !self.search {
                    self.s_vis = false;
                }
            }
        }
        if let Some(t) = self.retry {
            busy = true;
            if t - dt <= 0.0 {
                self.retry = None;
                if self.active {
                    self.load_now(false);
                }
            } else {
                self.retry = Some(t - dt);
            }
        }
        busy
    }

    // ------------------------------------------------------------------------------------------ the picture

    /// Section coordinates of the middle of things (for the tests and the preview).
    pub fn chip_point(&self, idx: i32) -> Option<(f32, f32)> {
        self.chips.iter().find(|c| c.idx == idx).map(|c| (c.x + c.w / 2.0, c.y + CHIP_H / 2.0))
    }

    pub fn add_point(&self) -> (f32, f32) {
        self.chip_point(ADD).unwrap_or((4.0, 4.0))
    }

    pub fn del_point(&self, k: usize) -> Option<(f32, f32)> {
        self.chips.iter().find(|c| c.idx == k as i32).map(|c| {
            let r = c.del_rect();
            (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
        })
    }

    pub fn search_point(&self, h: WxHit) -> (f32, f32) {
        let sl = self.s_lay();
        let r = match h {
            WxHit::Query => sl.field,
            WxHit::Close => sl.close,
            WxHit::Result(i) => sl.rows.get(i).copied().unwrap_or((0.0, 0.0, 2.0, 2.0)),
            // the title of the card
            _ => (0.0, sl.y + 4.0, 8.0, 8.0),
        };
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    /// The number of chip rows.
    pub fn chip_rows(&self) -> usize {
        (self.lay().chips_h / CHIP_ROW).round() as usize
    }

    /// What the tab looks like (the picture is drawn again when this changes).
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.rev, self.shown_rev, q(self.dim.v), q(self.status_a.v), self.status.as_str(), self.res_msg.as_str(), self.s_vis, self.search).hash(&mut h);
        for c in &self.chips {
            (q(c.a.v), q(c.dy.v), q(c.btn.hov.v), q(c.btn.sc.v), q(c.del.hov.v), q(c.del.sc.v), q(c.sel.v), q(c.del_a.v)).hash(&mut h);
        }
        for p in &self.pops {
            (q(p.a.v), q(p.dy.v)).hash(&mut h);
        }
        if self.s_vis {
            (q(self.s_a.v), q(self.s_k.v), q(self.s_y.v), self.qbox.key_state(), q(self.close.hov.v), q(self.close.sc.v)).hash(&mut h);
            for r in &self.rows {
                (q(r.btn.hov.v), q(r.btn.sc.v), q(r.a.v), q(r.dy.v)).hash(&mut h);
            }
        }
        h.finish()
    }

    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round().max(1.0) as u32, (H * s).round().max(1.0) as u32).expect("pixmap");
        let lay = self.lay();
        self.draw_chips(fonts, &mut pm, s);
        self.draw_cards(fonts, &mut pm, s, &lay);
        if !self.status.is_empty() {
            let cy = lay.hero_y + (H - lay.hero_y) / 2.0;
            fonts.draw_center(&mut pm, &self.status, W / 2.0 * s, (cy - 14.0 * LINE / 2.0 + ASC * 14.0) * s, 14.0 * s, sa([255, 255, 255, 153], self.status_a.v), false);
        }
        if self.s_vis {
            self.draw_search(fonts, &mut pm, s);
        }
        pm
    }

    fn draw_chips(&self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32) {
        for c in &self.chips {
            let a = c.a.v.clamp(0.0, 1.0);
            if a <= 0.001 {
                continue;
            }
            let k = c.btn.sc.v;
            let r = (c.x, c.y + c.dy.v, c.w, CHIP_H);
            let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
            let sel = c.sel.v.clamp(0.0, 1.0);
            let mix = |p: [f32; 4], q2: [f32; 4]| -> [u8; 4] {
                let mut o = [0u8; 4];
                for i in 0..4 {
                    o[i] = (p[i] + (q2[i] - p[i]) * sel).round().clamp(0.0, 255.0) as u8;
                }
                o
            };
            let bg = if c.idx == ADD { [255, 255, 255, 20] } else { mix([255.0, 255.0, 255.0, 34.0], [242.0, 242.0, 242.0, 255.0]) };
            let fg = if c.idx == ADD { [255, 255, 255, 255] } else { mix([255.0, 255.0, 255.0, 255.0], [16.0, 16.0, 20.0, 255.0]) };
            if let Some(p) = rrect((cx - r.2 * k / 2.0) * s, (cy - r.3 * k / 2.0) * s, r.2 * k * s, r.3 * k * s, 12.0 * k * s) {
                fill(pm, &p, sa(bg, a), None);
                if c.btn.hov.v > 0.003 {
                    fill(pm, &p, white(c.btn.hov.v * a), None);
                }
            }
            let left = cx - r.2 * k / 2.0 + 14.0 * k;
            let base = cy + (ASC * CHIP_PX - CHIP_PX * LINE / 2.0) * k;
            fonts.draw(pm, &c.label, left * s, base * s, CHIP_PX * k * s, sa(fg, a), true);
            if c.deletable() && c.del_a.v > 0.003 {
                let xa = c.del_a.v * a;
                let dr = c.del_rect();
                let (dx, dy) = (dr.0 + dr.2 / 2.0, dr.1 + dr.3 / 2.0 + c.dy.v);
                let dk = c.del.sc.v;
                if let Some(p) = rrect((dx - 9.0 * dk) * s, (dy - 9.0 * dk) * s, 18.0 * dk * s, 18.0 * dk * s, 9.0 * dk * s) {
                    fill(pm, &p, [0, 0, 0, (48.0 * xa).round() as u8], None);
                    if c.del.hov.v > 0.003 {
                        fill(pm, &p, white(c.del.hov.v * xa), None);
                    }
                }
                // the cross: 7 x 7 with the round ends, so the lines go from corner to corner of a square of 5.5
                let g = 2.75 * dk;
                let mut pb = PathBuilder::new();
                pb.move_to((dx - g) * s, (dy - g) * s);
                pb.line_to((dx + g) * s, (dy + g) * s);
                pb.move_to((dx + g) * s, (dy - g) * s);
                pb.line_to((dx - g) * s, (dy + g) * s);
                if let Some(p) = pb.finish() {
                    stroke(pm, &p, white(xa), 1.5 * dk * s, true, None);
                }
            }
        }
    }

    fn icon(&self, pm: &mut Pixmap, ic: WxIcon, x: f32, y: f32, size: f32, s: f32, a: f32) {
        let Some(path) = self.icons.get(&ic) else { return };
        let k = size * s / 24.0;
        let [r, g, b] = ic.colour();
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, (255.0 * a.clamp(0.0, 1.0)).round() as u8);
        paint.anti_alias = true;
        let st = Stroke { width: 1.7, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        pm.stroke_path(path, &paint, &st, Transform::from_row(k, 0.0, 0.0, k, x * s, y * s), None);
    }

    fn draw_cards(&self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32, lay: &Lay) {
        let dim = self.dim.v;
        let f = self.shown.as_ref();
        let glass = |pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, a: f32| {
            if let Some(p) = rrect(x * s, y * s, w * s, h * s, r * s) {
                fill(pm, &p, sa([255, 255, 255, 20], a), None);
            }
            if let Some(p) = rrect((x + 0.5) * s, (y + 0.5) * s, (w - 1.0) * s, (h - 1.0) * s, (r - 0.5) * s) {
                stroke(pm, &p, sa([255, 255, 255, 28], a), s, false, None);
            }
        };
        let soft = [255, 255, 255, 160];
        let white4 = [255, 255, 255, 255];

        // ---- the big card
        {
            let p = self.pops[P_HERO];
            let a = p.a.v.clamp(0.0, 1.0) * dim;
            let y = lay.hero_y + p.dy.v;
            glass(pm, 0.0, y, W, HERO_H, 24.0, a);
            let mid = y + HERO_H / 2.0;
            self.icon(pm, f.map(|f| f.icon).unwrap_or(WxIcon::Cloud), 21.0, mid - 31.0, 62.0, s, a);
            let temp = f.map(|f| format!("{}°", f.temp)).unwrap_or_else(|| "—°".to_string());
            fonts.draw(pm, &temp, 95.0 * s, (mid - 58.0 * LINE / 2.0 + ASC * 58.0) * s, 58.0 * s, sa(white4, a), false);
            let top = mid - HERO_RIGHT_H / 2.0;
            let right = (W - 21.0) * s;
            let city = f.map(|f| f.city.clone()).unwrap_or_else(|| "…".to_string());
            let city = fonts.fit(&city, 16.0, true, 240.0);
            fonts.draw_right(pm, &city, right, (top + ASC * 16.0) * s, 16.0 * s, sa(white4, a), true);
            let mut t = top + 16.0 * LINE + 3.0;
            if let Some(f) = f {
                let cond = if f.rain_p >= 0 {
                    if f.cond.is_empty() {
                        format!("Осадки {}%", f.rain_p)
                    } else {
                        format!("{} · осадки {}%", f.cond, f.rain_p)
                    }
                } else {
                    f.cond.clone()
                };
                fonts.draw_right(pm, &cond, right, (t + ASC * 12.5) * s, 12.5 * s, sa([255, 255, 255, 200], a), false);
                t += 12.5 * LINE + 3.0;
                let feels = format!("Ощущается как {}° · сегодня {}° / {}°", f.feels, f.hi, f.lo);
                fonts.draw_right(pm, &feels, right, (t + ASC * 11.5) * s, 11.5 * s, sa(soft, a), false);
                t += 11.5 * LINE + 2.0;
                if !f.sunrise.is_empty() {
                    let sun = format!("Восход {} · закат {}", f.sunrise, f.sunset);
                    fonts.draw_right(pm, &sun, right, (t + ASC * 11.5) * s, 11.5 * s, sa(soft, a), false);
                }
            }
        }

        // ---- the four small cards
        let labels = ["ВЕТЕР", "ВЛАЖНОСТЬ", "УФ-ИНДЕКС", "ДАВЛЕНИЕ"];
        let values: Vec<String> = match f {
            Some(f) => vec![format!("{} км/ч", f.wind), format!("{}%", f.hum), uv_text(f.uv), format!("{} мм", f.press)],
            None => vec!["—".into(); 4],
        };
        for i in 0..4 {
            let p = self.pops[P_DET + i];
            let a = p.a.v.clamp(0.0, 1.0) * dim;
            let y = lay.det_y + p.dy.v;
            let x = i as f32 * (W / 4.0);
            let w = if i < 3 { W / 4.0 - 8.0 } else { W / 4.0 };
            glass(pm, x, y, w, DET_H, 18.0, a);
            fonts.draw(pm, labels[i], (x + 15.0) * s, (y + 9.0 + ASC * 10.0) * s, 10.0 * s, sa(soft, a), false);
            fonts.draw(pm, &values[i], (x + 15.0) * s, (y + 9.0 + 10.0 * LINE + 2.0 + ASC * 15.0) * s, 15.0 * s, sa(white4, a), true);
        }

        // ---- the hours
        if lay.hours {
            let p = self.pops[P_HOURS];
            let a = p.a.v.clamp(0.0, 1.0) * dim;
            let y = lay.hour_y + p.dy.v;
            glass(pm, 0.0, y, W, HOUR_H, 22.0, a);
            let hours = f.map(|f| f.hours.as_slice()).unwrap_or(&[]);
            let n = if f.is_some() { hours.len().clamp(1, 8) } else { 8 };
            let cw = (W - 10.0) / n as f32;
            for (i, h) in hours.iter().take(8).enumerate() {
                let p = self.pops[P_HOUR + i];
                let a = p.a.v.clamp(0.0, 1.0) * dim;
                let cx = 5.0 + (i as f32 + 0.5) * cw;
                let top = lay.hour_y + 10.0 + p.dy.v;
                fonts.draw_center(pm, &h.t, cx * s, (top + ASC * 10.5) * s, 10.5 * s, sa(soft, a), false);
                let iy = top + 10.5 * LINE + 6.0;
                self.icon(pm, h.icon, cx - 12.0, iy, 24.0, s, a);
                let vy = iy + 24.0 + 6.0;
                fonts.draw_center(pm, &format!("{}°", h.v), cx * s, (vy + ASC * 12.5) * s, 12.5 * s, sa(white4, a), true);
            }
        }

        // ---- the next days
        let days = f.map(|f| f.days.as_slice()).unwrap_or(&[]);
        let n = if f.is_some() { days.len().clamp(1, 5) } else { 5 };
        let cw = W / n as f32;
        let dh = (H - lay.days_y).max(0.0);
        for i in 0..n {
            let p = self.pops[P_DAY + i];
            let a = p.a.v.clamp(0.0, 1.0) * dim;
            let y = lay.days_y + p.dy.v;
            let w = if i + 1 < n { cw - 8.0 } else { cw };
            let x = i as f32 * cw;
            glass(pm, x, y, w, dh, 20.0, a);
            if let Some(d) = days.get(i) {
                let cx = x + w / 2.0;
                let top = y + 9.0 + ((dh - 18.0) - DAY_CONTENT_H) / 2.0;
                fonts.draw_center(pm, &d.d, cx * s, (top + ASC * 11.0) * s, 11.0 * s, sa(soft, a), false);
                let iy = top + 11.0 * LINE + 7.0;
                self.icon(pm, d.icon, cx - 14.0, iy, 28.0, s, a);
                let ty = iy + 28.0 + 7.0;
                fonts.draw_center(pm, &format!("{}° / {}°", d.hi, d.lo), cx * s, (ty + ASC * 12.0) * s, 12.0 * s, sa(white4, a), false);
            }
        }
    }

    /// The card "Добавить город" over the cards: it is drawn on its own with its shadow, then laid on the tab.
    fn draw_search(&mut self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32) {
        let sl = self.s_lay();
        let a = self.s_a.v.clamp(0.0, 1.0);
        if a <= 0.002 {
            return;
        }
        let (tw, th) = (((W + 2.0 * S_PAD) * s).ceil().max(1.0), ((sl.h + 2.0 * S_PAD) * s).ceil().max(1.0));
        let Some(mut tmp) = Pixmap::new(tw as u32, th as u32) else { return };
        // the shadow: blur 26, 8 down, half black
        if let Some(mut sh) = Pixmap::new(tw as u32, th as u32) {
            if let Some(p) = rrect(S_PAD * s, (S_PAD + 8.0) * s, W * s, sl.h * s, 22.0 * s) {
                fill(&mut sh, &p, [0, 0, 0, 128], None);
                blur_alpha(&mut sh, (9.0 * s).round().max(1.0) as usize);
                tmp.draw_pixmap(0, 0, sh.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
            }
        }
        if let Some(p) = rrect(S_PAD * s, S_PAD * s, W * s, sl.h * s, 22.0 * s) {
            fill(&mut tmp, &p, [20, 20, 24, 244], None);
        }
        if let Some(p) = rrect((S_PAD + 0.5) * s, (S_PAD + 0.5) * s, (W - 1.0) * s, (sl.h - 1.0) * s, 21.5 * s) {
            stroke(&mut tmp, &p, [255, 255, 255, 44], s, false, None);
        }
        // section coordinates -> the little picture
        let (ox, oy) = (S_PAD, S_PAD - sl.y);
        fonts.draw(&mut tmp, "Добавить город", (ox + 17.0) * s, (oy + sl.y + 13.0 + ASC * 14.0) * s, 14.0 * s, [255, 255, 255, 255], true);
        let fr = (sl.field.0 + ox, sl.field.1 + oy, sl.field.2, sl.field.3);
        self.qbox.draw(&mut tmp, fonts, s, fr, "Начни вводить название города");
        for (i, row) in self.rows.iter().enumerate() {
            let r = sl.rows[i];
            let ra = row.a.v.clamp(0.0, 1.0);
            let k = row.btn.sc.v;
            let (cx, cy) = (r.0 + r.2 / 2.0 + ox, r.1 + r.3 / 2.0 + oy + row.dy.v);
            if let Some(p) = rrect((cx - r.2 * k / 2.0) * s, (cy - r.3 * k / 2.0) * s, r.2 * k * s, r.3 * k * s, 14.0 * k * s) {
                fill(&mut tmp, &p, sa([255, 255, 255, 18], ra), None);
                if row.btn.hov.v > 0.003 {
                    fill(&mut tmp, &p, white(row.btn.hov.v * ra), None);
                }
            }
            let left = cx - r.2 * k / 2.0 + 14.0 * k;
            let top = cy - r.3 * k / 2.0 + 8.0 * k;
            fonts.draw(&mut tmp, &row.f.name, left * s, (top + ASC * 13.0 * k) * s, 13.0 * k * s, sa([255, 255, 255, 255], ra), true);
            let sub = fonts.fit(&row.f.sub, 11.0, false, 300.0);
            fonts.draw_right(&mut tmp, &sub, (cx + r.2 * k / 2.0 - 14.0 * k) * s, (top + ASC * 11.0 * k) * s, 11.0 * k * s, sa([255, 255, 255, 160], ra), false);
        }
        if let Some(my) = sl.msg_y {
            fonts.draw(&mut tmp, &self.res_msg, (15.0 + 3.0 + ox) * s, (my + oy + ASC * 11.5) * s, 11.5 * s, [255, 255, 255, 160], false);
        }
        // the button "Закрыть"
        {
            let r = sl.close;
            let k = self.close.sc.v;
            let (cx, cy) = (r.0 + r.2 / 2.0 + ox, r.1 + r.3 / 2.0 + oy);
            if let Some(p) = rrect((cx - r.2 * k / 2.0) * s, (cy - r.3 * k / 2.0) * s, r.2 * k * s, r.3 * k * s, 12.0 * k * s) {
                fill(&mut tmp, &p, [255, 255, 255, 34], None);
                if self.close.hov.v > 0.003 {
                    fill(&mut tmp, &p, white(self.close.hov.v), None);
                }
            }
            fonts.draw_center(&mut tmp, "Закрыть", cx * s, (cy + (ASC * CHIP_PX - CHIP_PX * LINE / 2.0) * k) * s, CHIP_PX * k * s, [255, 255, 255, 255], true);
        }
        // onto the tab: it swells from 96 % around the middle of its top edge and comes down 8 px
        let k = self.s_k.v;
        let paint = PixmapPaint { opacity: a, quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
        let x = ((-S_PAD) * s).round() as i32;
        let y = ((sl.y - S_PAD) * s).round() as i32;
        let (qx, qy) = (W / 2.0 * s, sl.y * s);
        let ts = Transform::from_row(k, 0.0, 0.0, k, qx * (1.0 - k), qy * (1.0 - k) + self.s_y.v * s);
        pm.draw_pixmap(x, y, tmp.as_ref(), &paint, ts, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::tests::{open_meteo_body, wttr_body};

    fn fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    fn view() -> Option<(WeatherView, Fonts)> {
        let mut f = fonts()?;
        let v = WeatherView::new(&mut f);
        Some((v, f))
    }

    pub(crate) fn forecast(key: &str, city: &str) -> Forecast {
        let mut f = crate::weather::parse_open_meteo(&open_meteo_body(), key, city, 55.79, 49.12).expect("forecast");
        f.at = 0;
        f
    }

    fn requests(v: &mut WeatherView) -> Vec<WxRequest> {
        v.take_events().into_iter().filter_map(|e| if let WxEvent::Request(r) = e { Some(r) } else { None }).collect()
    }

    fn run(v: &mut WeatherView, secs: f32) {
        let n = (secs * 60.0) as usize;
        for _ in 0..n {
            v.step(1.0 / 60.0, None, None);
        }
    }

    fn found(name: &str) -> Found {
        Found { name: name.into(), sub: "Россия".into(), lat: 55.0, lon: 49.0 }
    }

    #[test]
    fn the_cities_are_kept_in_a_file_and_read_back() {
        let Some((mut v, mut f)) = view() else { return };
        v.load(&mut f, None);
        assert_eq!(v.selected(), -1);
        assert!(v.cities().is_empty());
        v.load(&mut f, Some("sel\t1\nКазань\t55.79\t49.12\nМинск\t\t\nbad\t1\n\n"));
        assert_eq!(v.cities().len(), 3);
        assert_eq!(v.selected(), 1);
        assert_eq!(v.cities()[0].lat, Some(55.79));
        // a city without a full place has no place at all
        assert_eq!(v.cities()[1], City { name: "Минск".into(), lat: None, lon: None });
        assert_eq!(v.cities()[2].lat, None);
        let t = v.text();
        assert!(t.starts_with("sel\t1\n"));
        assert!(t.contains("Казань\t55.79\t49.12\n"));
        assert!(t.contains("Минск\t\t\n"));
        // a number that points nowhere is "Моё место"
        v.load(&mut f, Some("sel\t5\nКазань\t55.79\t49.12\n"));
        assert_eq!(v.selected(), -1);
        // no more than six
        let many: String = (0..9).map(|i| format!("Город{}\t1\t2\n", i)).collect();
        v.load(&mut f, Some(&many));
        assert_eq!(v.cities().len(), 6);
    }

    #[test]
    fn entering_asks_for_the_weather_and_shows_it_when_it_comes() {
        let Some((mut v, mut f)) = view() else { return };
        v.set_clock(1_000_000);
        v.enter(&mut f);
        let rq = requests(&mut v);
        assert_eq!(rq.len(), 1);
        assert_eq!((rq[0].key.as_str(), rq[0].auto), ("auto", true));
        assert_eq!(v.status(), MSG_LOAD);
        assert!(v.dimmed());
        assert!(v.shown().is_none());
        // the answer comes: the cards get the data, the status goes, the chip says where we are
        v.set_clock(1_002_000);
        v.receive(&mut f, WxResult { seq: rq[0].seq, key: "auto".into(), forecast: Some(forecast("auto", "Казань")) });
        assert_eq!(v.status(), "");
        assert!(!v.dimmed());
        assert_eq!(v.shown().map(|f| f.city.as_str()), Some("Казань"));
        assert_eq!(v.shown().map(|f| f.at), Some(1_002_000));
        assert!(v.chips.iter().any(|c| c.label == "Моё место · Казань"));
        // leaving and coming back within 20 minutes does not ask again
        v.leave();
        v.set_clock(1_002_000 + 19 * 60_000);
        v.enter(&mut f);
        assert!(requests(&mut v).is_empty());
        assert!(v.shown().is_some());
        // after 20 minutes it is shown at once and asked again
        v.leave();
        v.set_clock(1_002_000 + 21 * 60_000);
        v.enter(&mut f);
        assert_eq!(requests(&mut v).len(), 1);
        assert!(v.shown().is_some());
        assert_eq!(v.status(), "");
    }

    #[test]
    fn no_internet_says_so_and_tries_again_after_twenty_seconds() {
        let Some((mut v, mut f)) = view() else { return };
        v.set_clock(0);
        v.enter(&mut f);
        let rq = requests(&mut v);
        v.set_clock(3_000);
        v.receive(&mut f, WxResult { seq: rq[0].seq, key: "auto".into(), forecast: None });
        assert_eq!(v.status(), MSG_FAIL);
        assert!(v.dimmed());
        // the tab is open: after 20 s it asks again
        v.set_clock(24_000);
        run(&mut v, 19.0);
        assert!(requests(&mut v).is_empty());
        run(&mut v, 2.0);
        assert_eq!(requests(&mut v).len(), 1);
        assert_eq!(v.status(), MSG_LOAD);
        // a failure seen again within 20 s is shown as a failure at once (and asked once more)
        v.leave();
        v.set_clock(22_000);
        v.enter(&mut f);
        assert_eq!(v.status(), MSG_FAIL);
        assert_eq!(requests(&mut v).len(), 1);
        // an answer arrives
        v.receive(&mut f, WxResult { seq: 9, key: "auto".into(), forecast: Some(forecast("auto", "Казань")) });
        assert_eq!(v.status(), "");
        assert!(!v.dimmed());
    }

    #[test]
    fn a_chip_chooses_a_city_and_the_cross_removes_it() {
        let Some((mut v, mut f)) = view() else { return };
        v.load(&mut f, Some("sel\t-1\nКазань\t55.79\t49.12\nМинск\t53.9\t27.56\n"));
        v.enter(&mut f);
        requests(&mut v);
        assert_eq!(v.chips.len(), 4);
        // the second city
        v.click(&mut f, WxHit::Chip(1));
        assert_eq!(v.selected(), 1);
        let rq = requests(&mut v);
        assert_eq!(rq.len(), 1);
        assert_eq!((rq[0].key.as_str(), rq[0].auto, rq[0].name.as_str(), rq[0].lat), ("c:минск", false, "Минск", Some(53.9)));
        // the same city again does nothing
        v.click(&mut f, WxHit::Chip(1));
        assert!(v.take_events().is_empty());
        // the colours move to the chosen chip
        run(&mut v, 0.4);
        assert_eq!(v.chips[2].sel.v, 1.0);
        assert_eq!(v.chips[0].sel.v, 0.0);
        // the first city is taken away: the chosen one moves down by one
        v.click(&mut f, WxHit::Del(0));
        assert_eq!(v.selected(), 0);
        assert_eq!(v.cities().len(), 1);
        assert_eq!(v.cities()[0].name, "Минск");
        assert!(v.take_events().contains(&WxEvent::Save));
        // the chosen city is taken away: back to "Моё место"
        v.click(&mut f, WxHit::Del(0));
        assert_eq!(v.selected(), -1);
        assert!(v.cities().is_empty());
        let rq = requests(&mut v);
        assert_eq!(rq.last().map(|r| r.auto), Some(true));
    }

    #[test]
    fn the_cross_shows_only_over_a_chip_and_takes_the_click() {
        let Some((mut v, mut f)) = view() else { return };
        v.load(&mut f, Some("sel\t-1\nКазань\t55.79\t49.12\n"));
        run(&mut v, 1.0);
        let (cx, cy) = v.chip_point(0).unwrap();
        assert_eq!(v.hit_test(cx, cy), Some(WxHit::Chip(0)));
        let (dx, dy) = v.del_point(0).unwrap();
        assert_eq!(v.hit_test(dx, dy), Some(WxHit::Del(0)));
        assert_eq!(v.hit_test(v.add_point().0, v.add_point().1), Some(WxHit::Add));
        assert_eq!(v.hit_test(300.0, 200.0), None);
        // the cross fades in under the pointer and out again
        assert_eq!(v.chips[1].del_a.v, 0.0);
        for _ in 0..20 {
            v.step(1.0 / 60.0, Some((cx, cy)), None);
        }
        assert_eq!(v.chips[1].del_a.v, 1.0);
        run(&mut v, 0.5);
        assert_eq!(v.chips[1].del_a.v, 0.0);
        // "Моё место" has no cross
        let (px, py) = v.chip_point(-1).unwrap();
        assert_eq!(v.hit_test(px, py), Some(WxHit::Chip(-1)));
    }

    #[test]
    fn many_chips_wrap_into_a_second_row_and_everything_moves_down() {
        let Some((mut v, mut f)) = view() else { return };
        v.load(&mut f, Some("sel\t-1\nСанкт-Петербург\t1\t1\nНижний Новгород\t1\t1\nЕкатеринбург\t1\t1\nПетропавловск-Камчатский\t1\t1\n"));
        assert!(v.chip_rows() >= 2, "{}", v.chip_rows());
        for c in &v.chips {
            assert!(c.x + c.w <= W + 0.01, "{} {}", c.label, c.x + c.w);
        }
        let lay = v.lay();
        assert!((lay.hero_y - (v.chip_rows() as f32 * CHIP_ROW + 10.0)).abs() < 0.01);
        let (mut v2, _f2) = view().unwrap();
        v2.load(&mut f, None);
        assert_eq!(v2.chip_rows(), 1);
        assert!(v2.lay().hero_y < lay.hero_y);
        // the first row is as tall as the chip and the six under it
        assert!((v2.lay().hero_y - (CHIP_ROW + 10.0)).abs() < 0.01);
    }

    #[test]
    fn the_search_card_waits_for_the_typing_then_asks_and_adds_the_first_city() {
        let Some((mut v, mut f)) = view() else { return };
        v.set_clock(5_000);
        v.enter(&mut f);
        requests(&mut v);
        assert!(!v.wants_keyboard());
        v.click(&mut f, WxHit::Add);
        assert!(v.wants_keyboard() && v.searching());
        assert_eq!(v.search_message(), MSG_HINT);
        // typing: nothing is sent until 380 ms of silence
        v.text_input("К");
        run(&mut v, 0.5);
        assert!(v.take_events().iter().all(|e| !matches!(e, WxEvent::Search(_))), "one letter is not asked");
        assert_eq!(v.search_message(), MSG_HINT);
        v.text_input("аз");
        run(&mut v, 0.2);
        v.text_input("ань");
        run(&mut v, 0.3);
        assert!(v.take_events().iter().all(|e| !matches!(e, WxEvent::Search(_))), "the timer starts again after every key");
        run(&mut v, 0.2);
        let ev = v.take_events();
        let asked: Vec<&CityRequest> = ev.iter().filter_map(|e| if let WxEvent::Search(r) = e { Some(r) } else { None }).collect();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].q, "Казань");
        let id = asked[0].id;
        assert_eq!(v.search_message(), "Ищу…");
        // an answer to an older question is thrown away
        v.receive_cities(CityResult { id: id - 1, ok: true, items: vec![found("Старый")] });
        assert!(v.results().is_empty());
        v.receive_cities(CityResult { id, ok: true, items: vec![found("Казань"), found("Казань Другая")] });
        assert_eq!(v.results().len(), 2);
        assert_eq!(v.search_message(), "");
        // Enter takes the first one: the city is saved and chosen, the card closes, the weather is asked for
        v.key_down(&mut f, Key::Enter, Mods::default());
        assert_eq!(v.cities().len(), 1);
        assert_eq!(v.cities()[0].name, "Казань");
        assert_eq!(v.cities()[0].lat, Some(55.0));
        assert_eq!(v.selected(), 0);
        assert!(!v.searching());
        let ev = v.take_events();
        assert!(ev.contains(&WxEvent::Save));
        assert!(ev.iter().any(|e| matches!(e, WxEvent::Request(r) if r.key == "c:казань" && r.lat == Some(55.0))));
        run(&mut v, 0.3);
        assert!(!v.s_vis, "the card is gone after it faded");
    }

    #[test]
    fn the_search_card_says_what_went_wrong_and_closes_in_every_way() {
        let Some((mut v, mut f)) = view() else { return };
        v.enter(&mut f);
        v.click(&mut f, WxHit::Add);
        v.text_input("zzzz");
        run(&mut v, 0.5);
        let id = v.take_events().iter().find_map(|e| if let WxEvent::Search(r) = e { Some(r.id) } else { None }).unwrap();
        v.receive_cities(CityResult { id, ok: true, items: vec![] });
        assert_eq!(v.search_message(), "Ничего не нашлось");
        v.receive_cities(CityResult { id, ok: false, items: vec![] });
        assert_eq!(v.search_message(), "Не удалось выполнить поиск. Проверь интернет");
        // the box is emptied: the hint comes back
        v.key_down(&mut f, Key::SelectAll, Mods { shift: false, ctrl: true });
        v.key_down(&mut f, Key::Backspace, Mods::default());
        run(&mut v, 0.5);
        assert_eq!(v.search_message(), MSG_HINT);
        // Escape, the button "Закрыть" and leaving the tab
        v.key_down(&mut f, Key::Escape, Mods::default());
        assert!(!v.searching());
        v.click(&mut f, WxHit::Add);
        v.click(&mut f, WxHit::Close);
        assert!(!v.searching());
        v.click(&mut f, WxHit::Add);
        v.leave();
        assert!(!v.searching() && !v.s_vis);
        // a city that is already there is chosen, not added again
        v.enter(&mut f);
        v.click(&mut f, WxHit::Add);
        v.add_city(&mut f, &found("Казань"));
        v.click(&mut f, WxHit::Add);
        v.add_city(&mut f, &found("КАЗАНЬ"));
        assert_eq!(v.cities().len(), 1);
        assert_eq!(v.selected(), 0);
    }

    #[test]
    fn the_seventh_city_pushes_out_the_oldest() {
        let Some((mut v, mut f)) = view() else { return };
        v.enter(&mut f);
        for i in 0..7 {
            v.click(&mut f, WxHit::Add);
            v.add_city(&mut f, &found(&format!("Город{}", i)));
        }
        let names: Vec<&str> = v.cities().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Город1", "Город2", "Город3", "Город4", "Город5", "Город6"]);
        assert_eq!(v.selected(), 5);
    }

    #[test]
    fn a_saved_city_without_a_place_learns_it_from_the_forecast() {
        let Some((mut v, mut f)) = view() else { return };
        v.load(&mut f, Some("sel\t0\nКазань\t\t\n"));
        v.enter(&mut f);
        let rq = requests(&mut v);
        assert_eq!(rq[0].lat, None);
        v.receive(&mut f, WxResult { seq: 1, key: "c:казань".into(), forecast: Some(forecast("c:казань", "Казань")) });
        assert_eq!(v.cities()[0].lat, Some(55.79));
        assert!(v.take_events().contains(&WxEvent::Save));
    }

    #[test]
    fn an_answer_for_another_city_does_not_change_the_cards() {
        let Some((mut v, mut f)) = view() else { return };
        v.enter(&mut f);
        requests(&mut v);
        v.receive(&mut f, WxResult { seq: 1, key: "c:минск".into(), forecast: Some(forecast("c:минск", "Минск")) });
        assert!(v.shown().is_none());
        assert_eq!(v.status(), MSG_LOAD);
    }

    #[test]
    fn it_draws_the_empty_cards_the_forecast_the_chips_and_the_search_card() {
        let Some((mut v, mut f)) = view() else { return };
        v.load(&mut f, Some("sel\t0\nКазань\t55.79\t49.12\n"));
        v.enter(&mut f);
        requests(&mut v);
        let empty = v.draw(&mut f, 1.0);
        assert_eq!((empty.width(), empty.height()), (608, 436));
        let k0 = v.key();
        v.receive(&mut f, WxResult { seq: 1, key: "c:казань".into(), forecast: Some(forecast("c:казань", "Казань")) });
        let mut seen = std::collections::HashSet::new();
        for step in 0..60 {
            v.step(1.0 / 60.0, Some((300.0, 5.0)), None);
            if step % 6 == 0 {
                seen.insert(v.key());
                let _ = v.draw(&mut f, 1.0);
            }
        }
        assert!(seen.len() > 3, "the cards come in one after another");
        assert_ne!(k0, v.key());
        let _ = v.draw(&mut f, 1.5);
        // the search card
        v.click(&mut f, WxHit::Add);
        run(&mut v, 0.5);
        let k1 = v.key();
        let _ = v.draw(&mut f, 1.0);
        v.receive_cities(CityResult { id: v.q_id, ok: true, items: vec![found("Казань"), found("Казань Другая")] });
        assert_ne!(k1, v.key());
        run(&mut v, 0.5);
        let pm = v.draw(&mut f, 1.0);
        assert_eq!((pm.width(), pm.height()), (608, 436));
        let _ = v.draw(&mut f, 1.25);
        // the card takes the clicks that fall on it
        let (x, y) = v.search_point(WxHit::Card);
        assert_eq!(v.hit_test(x, y), Some(WxHit::Card));
        let (x, y) = v.search_point(WxHit::Result(1));
        assert_eq!(v.hit_test(x, y), Some(WxHit::Result(1)));
        let (x, y) = v.search_point(WxHit::Close);
        assert_eq!(v.hit_test(x, y), Some(WxHit::Close));
        let (x, y) = v.search_point(WxHit::Query);
        assert_eq!(v.hit_test(x, y), Some(WxHit::Query));
        // the chips above the card still work
        let (cx, cy) = v.chip_point(0).unwrap();
        assert_eq!(v.hit_test(cx, cy), Some(WxHit::Chip(0)));
    }

    #[test]
    fn the_second_source_without_chance_of_rain_is_drawn_too() {
        let Some((mut v, mut f)) = view() else { return };
        v.enter(&mut f);
        requests(&mut v);
        let fc = crate::weather::parse_wttr(&wttr_body(), "auto", "Казань", 55.79, 49.12).unwrap();
        v.receive(&mut f, WxResult { seq: 1, key: "auto".into(), forecast: Some(fc) });
        run(&mut v, 1.0);
        let _ = v.draw(&mut f, 1.0);
        // three days instead of five: the days fill the whole width
        assert_eq!(v.shown().map(|f| f.days.len()), Some(3));
    }
}
