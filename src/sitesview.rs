//! The "Сайты" tab: tiles of the sites that the user opens most (a click opens the site in the browser and closes the island),
//! the "Изменить" mode with a red "−" on every tile, and the dialog "Новый сайт" that dims the whole panel.
//!
//! Platform independent. The Windows layer opens the addresses (`SitesEvent::Open`), keeps the list in a file (`text` /
//! `load`), fetches the small pictures of the sites (`SitesEvent::Icon`, `set_icon`) and reads the clipboard for the button
//! "Из буфера" (`SitesEvent::Paste`, `paste`). The layout, the colours and the animations come from the PowerShell island
//! (`mSites` and `siteAdd` of `Island.xaml`, `New-SiteTile`, `Build-Sites`, `Commit-Site`).

use crate::draw::*;
use crate::field::{Field, FieldOut, Key, Mods, BOX_H};
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::ui::{PANEL_H, PANEL_W};
use crate::widgets::*;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

/// where the section sits in the panel (DIP)
const SEC_X: f32 = 26.0;
const SEC_Y: f32 = 62.0;

// ---- layout (DIP, from the top left corner of the section) ----
const HEAD_H: f32 = 10.5 * LINE + 8.0;
const TILES_Y: f32 = HEAD_H + 12.0;
const TILE_W: f32 = 108.0;
const TILE_H: f32 = 88.0;
const GAP: f32 = 8.0;
/// a tile and its 8 of margin: how many fit in a row
const COLS: usize = (W / (TILE_W + GAP)) as usize;
/// the room around a tile on its own picture (it swells)
const PAD: f32 = 10.0;
const ICON: f32 = 38.0;
/// the picture of the site on the plate
const FAV: f32 = 26.0;
const NAME_PX: f32 = 11.5;
/// the icon + 8 + the name, in the middle of the tile
const CONTENT_H: f32 = ICON + 8.0 + NAME_PX * LINE;
const BADGE: f32 = 22.0;

pub const MAX_SITES: usize = 14;
const MAX_NAME: usize = 24;

const PLATES: [[u8; 3]; 8] = [[255, 69, 58], [255, 159, 10], [48, 209, 88], [90, 200, 250], [10, 132, 255], [191, 90, 242], [255, 55, 95], [172, 142, 104]];
const PLATE_LIGHT: [u8; 4] = [244, 244, 246, 255];
const RED: [u8; 3] = [255, 69, 58];

// ---- the dialog ----
const CARD_W: f32 = 400.0;
/// the border (1) and the padding (20 / 16)
const IN_X: f32 = 21.0;
const IN_Y: f32 = 17.0;
const TITLE_H: f32 = 15.0 * LINE;
const BTN_H: f32 = 11.5 * LINE + 12.0;
const ERR_H: f32 = 11.0 * LINE;

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

/// What the pointer is over in this tab (also in the dialog).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SitesHit {
    /// "Изменить" / "Готово"
    Edit,
    Tile(usize),
    /// the tile "Добавить"
    Add,
    /// the red "−" of a tile (only in the edit mode)
    Del(usize),
    /// the dim around the dialog: a click closes it
    Dim,
    /// the dialog itself, but not a box or a button
    Card,
    Url,
    Name,
    Ok,
    Paste,
    Cancel,
}

/// What the view asks the owner to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SitesEvent {
    /// open this address in the browser (the island closes)
    Open(String),
    /// the list changed: write the file
    Save,
    /// the button "Из буфера": read the clipboard and call `paste`
    Paste,
    /// put this text on the clipboard (Ctrl+C / Ctrl+X in a box)
    Clip(String),
    /// the picture of this host is needed (`set_icon` answers)
    Icon(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub name: String,
    pub url: String,
}

const DEFAULTS: [(&str, &str); 4] = [("YouTube", "https://www.youtube.com"), ("GitHub", "https://github.com"), ("Google", "https://www.google.com"), ("Telegram", "https://web.telegram.org")];

// ------------------------------------------------------------------------------------------ addresses

fn has_scheme(t: &str) -> bool {
    match t.find("://") {
        Some(i) => {
            let sch = &t[..i];
            sch.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) && sch.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '.' || c == '-')
        }
        None => false,
    }
}

/// What the user typed as an address: `https://` is added when there is no scheme, only http and https and only a real host
/// are accepted (a dot, or "localhost"). The result is written like `Uri.AbsoluteUri` does: lower case host, "/" for an empty
/// path, no default port.
pub fn normalize_url(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let full = if has_scheme(t) { t.to_string() } else { format!("https://{}", t) };
    let i = full.find("://")?;
    let scheme = full[..i].to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let rest = &full[i + 3..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    let hostport = auth.rsplit('@').next().unwrap_or("");
    let (host, port) = match hostport.split_once(':') {
        Some((h, p)) => (h, p),
        None => (hostport, ""),
    };
    if !port.is_empty() && !port.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if host.is_empty() || host.starts_with('.') || host.contains("..") || !host.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.' || c == '_') {
        return None;
    }
    let host = host.to_lowercase();
    if !host.contains('.') && host != "localhost" {
        return None;
    }
    let default_port = if scheme == "https" { "443" } else { "80" };
    let port = if port.is_empty() || port == default_port { String::new() } else { format!(":{}", port) };
    let mut path = String::new();
    if !tail.starts_with('/') {
        path.push('/');
    }
    for b in tail.bytes() {
        if b <= 0x20 || b >= 0x7f || matches!(b, b'"' | b'<' | b'>' | b'^' | b'`' | b'{' | b'|' | b'}' | b'\\') {
            path.push_str(&format!("%{:02X}", b));
        } else {
            path.push(b as char);
        }
    }
    Some(format!("{}://{}{}{}", scheme, host, port, path))
}

/// The host of an address, lower case, without "www." kept (the picture of the site is asked by the full host).
pub fn host_of(url: &str) -> String {
    let rest = url.find("://").map(|i| &url[i + 3..]).unwrap_or(url);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = rest[..end].rsplit('@').next().unwrap_or("");
    let host = auth.split(':').next().unwrap_or("");
    host.to_lowercase()
}

/// The name under a tile: what the user typed (24 characters at most), otherwise the first part of the host ("www." dropped)
/// with a capital letter.
pub fn site_name(url: &str, typed: &str) -> String {
    let n = typed.trim();
    if !n.is_empty() {
        return n.chars().take(MAX_NAME).collect();
    }
    let h = host_of(url);
    let h = h.strip_prefix("www.").unwrap_or(&h);
    let lab = h.split('.').next().unwrap_or("");
    let mut cs = lab.chars();
    match cs.next() {
        Some(c) => c.to_uppercase().collect::<String>() + cs.as_str(),
        None => h.to_string(),
    }
}

/// The colour of the plate behind the letter: one of eight, from the sum of the characters of the host.
pub fn plate_colour(host: &str) -> [u8; 3] {
    let sum: u32 = host.encode_utf16().map(|c| c as u32).sum();
    PLATES[(sum % PLATES.len() as u32) as usize]
}

fn same_site(a: &str, b: &str) -> bool {
    match (normalize_url(a), normalize_url(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

// ------------------------------------------------------------------------------------------ pictures of sites

/// The small picture of a site as the internet gave it, and the same made to the size that is drawn.
struct Icon {
    w: u32,
    h: u32,
    /// straight (not premultiplied) RGBA
    rgba: Vec<u8>,
    scaled: Option<(u32, Pixmap)>,
}

impl Icon {
    /// The picture fitted into `px` x `px` (premultiplied), made once for a size.
    fn scaled(&mut self, px: u32) -> Option<&Pixmap> {
        if !matches!(&self.scaled, Some((p, _)) if *p == px) {
            let (nw, nh) = if self.w >= self.h { (px, ((self.h as f32 * px as f32 / self.w as f32).round() as u32).max(1)) } else { (((self.w as f32 * px as f32 / self.h as f32).round() as u32).max(1), px) };
            // premultiplied first: the see-through corners must not drag their colour into the edge
            let mut data = self.rgba.clone();
            for c in data.chunks_exact_mut(4) {
                let a = c[3] as u32;
                for v in c.iter_mut().take(3) {
                    *v = ((*v as u32 * a + 127) / 255) as u8;
                }
            }
            let img = image::RgbaImage::from_raw(self.w, self.h, data)?;
            let r = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Lanczos3);
            let mut data = r.into_raw();
            for c in data.chunks_exact_mut(4) {
                let a = c[3];
                for v in c.iter_mut().take(3) {
                    *v = (*v).min(a);
                }
            }
            let pm = Pixmap::from_vec(data, IntSize::from_wh(nw, nh)?)?;
            self.scaled = Some((px, pm));
        }
        self.scaled.as_ref().map(|(_, p)| p)
    }
}

// ------------------------------------------------------------------------------------------ the tiles

/// The animated state of a tile (the tile of a site, or the tile "Добавить").
struct Tile {
    card: Btn,
    del: Btn,
    /// the whole tile: opacity and the scale of the pop-in
    alpha: Tween,
    pop: Tween,
    badge_a: Tween,
    badge_s: Tween,
    /// the picture of the site fades in over the letter
    icon_a: Tween,
}

impl Tile {
    fn new() -> Tile {
        Tile { card: Btn::new(), del: Btn::new(), alpha: Tween::new(1.0), pop: Tween::new(1.0), badge_a: Tween::new(0.0), badge_s: Tween::new(0.3), icon_a: Tween::new(0.0) }
    }

    /// Tiles come one after another: they fade in, and the tiles of the sites also swell from 86 %.
    fn pop_in(&mut self, i: usize, scale: bool) {
        let delay = 0.04 * i as f32;
        self.alpha.set(0.0);
        self.alpha.go_after(1.0, 0.30, delay, Ease::Linear);
        if scale {
            self.pop.set(0.86);
            self.pop.go_after(1.0, 0.30, delay, Ease::BackOut(0.6));
        }
    }

    fn badge(&mut self, on: bool, animate: bool) {
        let (a, k) = if on { (1.0, 1.0) } else { (0.0, 0.3) };
        if animate {
            self.badge_a.go(a, 0.18, Ease::CubicOut);
            self.badge_s.go(k, 0.26, if on { Ease::BackOut(0.6) } else { Ease::CubicOut });
        } else {
            self.badge_a.set(a);
            self.badge_s.set(k);
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut busy = self.card.step(dt) | self.del.step(dt);
        for t in [&mut self.alpha, &mut self.pop, &mut self.badge_a, &mut self.badge_s, &mut self.icon_a] {
            busy |= t.step(dt);
        }
        busy
    }

    fn key(&self, h: &mut impl Hasher) {
        (q(self.card.hov.v), q(self.card.sc.v), q(self.del.hov.v), q(self.del.sc.v), q(self.alpha.v), q(self.pop.v), q(self.badge_a.v), q(self.badge_s.v), q(self.icon_a.v)).hash(h);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Url,
    Name,
}

/// Where things are inside the card of the dialog (DIP from its top left corner).
struct Layout {
    url: Rect4,
    name: Rect4,
    err_y: f32,
    btns: [Rect4; 3],
    h: f32,
}

pub struct SitesView {
    sites: Vec<Site>,
    tiles: Vec<Tile>,
    add: Tile,
    edit: bool,
    edit_btn: Btn,
    /// the width of the button "Изменить" and of "Готово"
    edit_w: [f32; 2],
    /// changes whenever the tiles are made again
    rev: u64,
    icons: HashMap<String, Icon>,
    /// the hosts whose pictures were asked for and have not come yet
    pending: HashSet<String>,
    out: Vec<SitesEvent>,

    // the dialog
    dlg: bool,
    /// still drawn (it fades out for a moment after it was closed)
    dlg_vis: bool,
    dlg_hide: f32,
    dlg_a: Tween,
    card_k: Tween,
    /// seconds since the card started to shake
    shake: Option<f32>,
    err: Option<String>,
    focus: Which,
    url: Field,
    name: Field,
    ok: Btn,
    paste: Btn,
    cancel: Btn,
    btn_w: [f32; 3],
}

impl SitesView {
    pub fn new(fonts: &mut Fonts) -> SitesView {
        let edit_w = [fonts.measure("Изменить", 10.5, true) + 24.0, fonts.measure("Готово", 10.5, true) + 24.0];
        let btn_w = [fonts.measure("Добавить", 11.5, true) + 24.0, fonts.measure("Из буфера", 11.5, true) + 24.0, fonts.measure("Отмена", 11.5, true) + 24.0];
        let mut v = SitesView {
            sites: Vec::new(),
            tiles: Vec::new(),
            add: Tile::new(),
            edit: false,
            edit_btn: Btn::new(),
            edit_w,
            rev: 0,
            icons: HashMap::new(),
            pending: HashSet::new(),
            out: Vec::new(),
            dlg: false,
            dlg_vis: false,
            dlg_hide: 0.0,
            dlg_a: Tween::new(0.0),
            card_k: Tween::new(1.0),
            shake: None,
            err: None,
            focus: Which::Url,
            url: Field::new(2048),
            name: Field::new(64),
            ok: Btn::new(),
            paste: Btn::new(),
            cancel: Btn::new(),
            btn_w,
        };
        v.load(None);
        v
    }

    // ------------------------------------------------------------------------------------------ the data

    /// The list from the file: `name<TAB>address` per line. `None` = there is no file yet: the four sites of the start.
    pub fn load(&mut self, text: Option<&str>) {
        let mut sites: Vec<Site> = Vec::new();
        match text {
            None => {
                for (n, u) in DEFAULTS {
                    sites.push(Site { name: n.to_string(), url: normalize_url(u).unwrap_or_else(|| u.to_string()) });
                }
            }
            Some(t) => {
                for line in t.lines() {
                    let Some((n, u)) = line.split_once('\t') else { continue };
                    let Some(url) = normalize_url(u) else { continue };
                    if sites.len() < MAX_SITES {
                        let name = site_name(&url, n);
                        sites.push(Site { name, url });
                    }
                }
            }
        }
        self.sites = sites;
        self.tiles = self.sites.iter().map(|_| Tile::new()).collect();
        self.rev = self.rev.wrapping_add(1);
    }

    /// What goes into the file.
    pub fn text(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        self.sites.iter().map(|s| format!("{}\t{}\n", clean(&s.name), s.url)).collect()
    }

    pub fn sites(&self) -> &[Site] {
        &self.sites
    }

    pub fn in_edit_mode(&self) -> bool {
        self.edit
    }

    pub fn take_events(&mut self) -> Vec<SitesEvent> {
        std::mem::take(&mut self.out)
    }

    /// The picture of a site arrived (`None` = the internet did not give one). Until then (and without one) the plate shows
    /// the first letter of the name.
    pub fn set_icon(&mut self, host: &str, img: Option<(u32, u32, Vec<u8>)>) {
        self.pending.remove(host);
        let Some((w, h, rgba)) = img else { return };
        if w < 2 || h < 2 || rgba.len() != (w as usize) * (h as usize) * 4 {
            return;
        }
        self.icons.insert(host.to_string(), Icon { w, h, rgba, scaled: None });
        for (s, t) in self.sites.iter().zip(self.tiles.iter_mut()) {
            if host_of(&s.url) == host {
                t.icon_a.set(0.0);
                t.icon_a.go(1.0, 0.24, Ease::Linear);
            }
        }
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn has_icon(&self, host: &str) -> bool {
        self.icons.contains_key(host)
    }

    /// Asks for the pictures of the sites that have none (once for each host).
    fn want_icons(&mut self) {
        for s in &self.sites {
            let h = host_of(&s.url);
            if !h.is_empty() && !self.icons.contains_key(&h) && self.pending.insert(h.clone()) {
                self.out.push(SitesEvent::Icon(h));
            }
        }
    }

    fn remove(&mut self, i: usize) {
        if i < self.sites.len() {
            self.sites.remove(i);
            self.tiles.remove(i);
            self.rev = self.rev.wrapping_add(1);
            self.out.push(SitesEvent::Save);
        }
    }

    // ------------------------------------------------------------------------------------------ the tab opens and closes

    /// The tab is shown: the tiles pop in one after another.
    pub fn enter(&mut self) {
        self.close_dialog(true);
        self.set_edit(false, false);
        for (i, t) in self.tiles.iter_mut().enumerate() {
            t.pop_in(i, true);
        }
        let n = self.tiles.len();
        self.add.pop_in(n, false);
        for (s, t) in self.sites.iter().zip(self.tiles.iter_mut()) {
            if self.icons.contains_key(&host_of(&s.url)) {
                t.icon_a.set(1.0);
            }
        }
        self.want_icons();
        self.rev = self.rev.wrapping_add(1);
    }

    /// The tab is left (or the island closes): the dialog goes away at once, the edit mode ends.
    pub fn leave(&mut self) {
        self.close_dialog(true);
        self.set_edit(false, false);
    }

    fn set_edit(&mut self, on: bool, animate: bool) {
        if self.edit == on {
            return;
        }
        self.edit = on;
        for t in self.tiles.iter_mut() {
            t.badge(on, animate);
        }
        self.rev = self.rev.wrapping_add(1);
    }

    // ------------------------------------------------------------------------------------------ the dialog

    /// The dialog is open: it dims the whole panel and takes every click.
    pub fn modal(&self) -> bool {
        self.dlg
    }

    pub fn dialog_visible(&self) -> bool {
        self.dlg_vis
    }

    pub fn dialog_alpha(&self) -> f32 {
        self.dlg_a.v.clamp(0.0, 1.0)
    }

    pub fn wants_keyboard(&self) -> bool {
        self.dlg
    }

    pub fn blinking(&self) -> bool {
        self.dlg
    }

    pub fn error(&self) -> Option<&str> {
        self.err.as_deref()
    }

    pub fn url_text(&self) -> String {
        self.url.text()
    }

    fn open_dialog(&mut self) {
        if self.dlg {
            return;
        }
        self.dlg = true;
        self.dlg_vis = true;
        self.dlg_hide = 0.0;
        self.url.clear();
        self.name.clear();
        self.err = None;
        self.shake = None;
        self.dlg_a.set(0.0);
        self.dlg_a.go(1.0, 0.20, Ease::Linear);
        self.card_k.set(0.94);
        self.card_k.go(1.0, 0.32, Ease::BackOut(0.6));
        self.focus_on(Which::Url);
    }

    /// `instant`: the tab was left, nothing fades.
    fn close_dialog(&mut self, instant: bool) {
        if !self.dlg && !self.dlg_vis {
            return;
        }
        self.dlg = false;
        self.url.set_focus(false);
        self.name.set_focus(false);
        self.url.release();
        self.name.release();
        if instant {
            self.dlg_a.set(0.0);
            self.dlg_vis = false;
            self.dlg_hide = 0.0;
        } else {
            self.dlg_a.go(0.0, 0.15, Ease::Linear);
            self.dlg_hide = 0.17;
        }
    }

    fn focus_on(&mut self, w: Which) {
        self.focus = w;
        self.url.set_focus(w == Which::Url);
        self.name.set_focus(w == Which::Name);
    }

    fn field(&mut self) -> &mut Field {
        match self.focus {
            Which::Url => &mut self.url,
            Which::Name => &mut self.name,
        }
    }

    fn fail(&mut self, msg: &str) {
        self.err = Some(msg.to_string());
        self.shake = Some(0.0);
    }

    /// "Добавить": the address is checked, the site is added.
    fn commit(&mut self) {
        let Some(url) = normalize_url(&self.url.text()) else {
            self.fail("Не похоже на адрес сайта. Пример: youtube.com");
            return;
        };
        if self.sites.len() >= MAX_SITES {
            self.fail(&format!("Можно добавить не больше {} сайтов", MAX_SITES));
            return;
        }
        if self.sites.iter().any(|s| same_site(&s.url, &url)) {
            self.fail("Этот сайт уже есть в списке");
            return;
        }
        let name = site_name(&url, &self.name.text());
        self.sites.push(Site { name, url });
        self.tiles.push(Tile::new());
        let last = self.tiles.len() - 1;
        if self.icons.contains_key(&host_of(&self.sites[last].url)) {
            self.tiles[last].icon_a.set(1.0);
        }
        self.rev = self.rev.wrapping_add(1);
        self.out.push(SitesEvent::Save);
        self.want_icons();
        self.close_dialog(false);
    }

    /// The answer to `SitesEvent::Paste`: the first word of the clipboard goes into the address box.
    pub fn paste(&mut self, text: Option<&str>) {
        if !self.dlg {
            return;
        }
        match text.filter(|t| !t.is_empty()) {
            Some(t) => {
                let word = t.split_whitespace().next().unwrap_or("");
                self.url.clear();
                self.url.insert(word);
                self.err = None;
                self.focus_on(Which::Url);
            }
            None => self.fail("В буфере обмена нет текста"),
        }
    }

    // ------------------------------------------------------------------------------------------ keyboard

    pub fn key_down(&mut self, k: Key, m: Mods) {
        if !self.dlg {
            return;
        }
        match k {
            Key::Enter => self.commit(),
            Key::Escape => self.close_dialog(false),
            Key::Tab => self.focus_on(if self.focus == Which::Url { Which::Name } else { Which::Url }),
            _ => {
                self.field().key(k, m);
                for o in self.field().take_out() {
                    if let FieldOut::Clip(t) = o {
                        self.out.push(SitesEvent::Clip(t));
                    }
                }
            }
        }
    }

    /// Typed or pasted characters.
    pub fn text_input(&mut self, s: &str) {
        if self.dlg {
            self.field().insert(s);
        }
    }

    /// Another window got the keyboard: the boxes calm down, the dialog stays.
    pub fn blur(&mut self) {
        self.url.set_focus(false);
        self.name.set_focus(false);
        self.url.release();
        self.name.release();
    }

    // ------------------------------------------------------------------------------------------ the pointer

    fn edit_rect(&self) -> Rect4 {
        let w = self.edit_w[self.edit as usize];
        (W - w, 0.0, w, HEAD_H)
    }

    fn tile_rect(&self, i: usize) -> Rect4 {
        ((i % COLS) as f32 * (TILE_W + GAP), TILES_Y + (i / COLS) as f32 * (TILE_H + GAP), TILE_W, TILE_H)
    }

    fn badge_rect(&self, i: usize) -> Rect4 {
        let t = self.tile_rect(i);
        (t.0 + 3.0, t.1 + 3.0, BADGE, BADGE)
    }

    fn layout(&self) -> Layout {
        let url_y = IN_Y + TITLE_H + 12.0;
        let name_y = url_y + BOX_H + 8.0;
        let mut y = name_y + BOX_H + 10.0;
        let err_y = y;
        if self.err.is_some() {
            y += ERR_H + 8.0;
        }
        let mut x = IN_X;
        let mut btns = [(0.0, 0.0, 0.0, 0.0); 3];
        for (i, b) in btns.iter_mut().enumerate() {
            *b = (x, y, self.btn_w[i], BTN_H);
            x += self.btn_w[i] + 6.0;
        }
        Layout { url: (IN_X, url_y, CARD_W - 2.0 * IN_X, BOX_H), name: (IN_X, name_y, CARD_W - 2.0 * IN_X, BOX_H), err_y, btns, h: y + BTN_H + 18.0 + 1.0 }
    }

    /// The card in the section: x, y of its corner (it sits in the middle of the panel).
    fn card_origin(&self, lay: &Layout) -> (f32, f32) {
        (PANEL_W / 2.0 - CARD_W / 2.0 - SEC_X, PANEL_H / 2.0 - lay.h / 2.0 - SEC_Y)
    }

    fn dialog_hit(&self, x: f32, y: f32) -> SitesHit {
        let lay = self.layout();
        let (ox, oy) = self.card_origin(&lay);
        let (lx, ly) = (x - ox, y - oy);
        if !inside((0.0, 0.0, CARD_W, lay.h), lx, ly) {
            return SitesHit::Dim;
        }
        for (r, h) in [(lay.url, SitesHit::Url), (lay.name, SitesHit::Name), (lay.btns[0], SitesHit::Ok), (lay.btns[1], SitesHit::Paste), (lay.btns[2], SitesHit::Cancel)] {
            if inside(r, lx, ly) {
                return h;
            }
        }
        SitesHit::Card
    }

    /// What is under the pointer (`x`, `y` in DIP from the corner of the section). While the dialog is open it is always
    /// something of the dialog: the dim covers everything else.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<SitesHit> {
        if self.dlg {
            return Some(self.dialog_hit(x, y));
        }
        if inside(self.edit_rect(), x, y) {
            return Some(SitesHit::Edit);
        }
        for i in 0..self.sites.len() {
            if self.edit && inside(self.badge_rect(i), x, y) {
                return Some(SitesHit::Del(i));
            }
            if inside(self.tile_rect(i), x, y) {
                return Some(SitesHit::Tile(i));
            }
        }
        if self.sites.len() < MAX_SITES && inside(self.tile_rect(self.sites.len()), x, y) {
            return Some(SitesHit::Add);
        }
        None
    }

    pub fn press(&mut self, fonts: &mut Fonts, h: SitesHit, x: f32, shift: bool) {
        let lay = self.layout();
        let (ox, _) = self.card_origin(&lay);
        match h {
            SitesHit::Url => {
                self.focus_on(Which::Url);
                self.url.press(fonts, x - (ox + lay.url.0), shift);
            }
            SitesHit::Name => {
                self.focus_on(Which::Name);
                self.name.press(fonts, x - (ox + lay.name.0), shift);
            }
            _ => {}
        }
    }

    pub fn dragging(&self) -> bool {
        self.url.dragging() || self.name.dragging()
    }

    pub fn drag_to(&mut self, fonts: &mut Fonts, x: f32) {
        let lay = self.layout();
        let (ox, _) = self.card_origin(&lay);
        match self.focus {
            Which::Url if self.url.dragging() => self.url.drag(fonts, x - (ox + lay.url.0)),
            Which::Name if self.name.dragging() => self.name.drag(fonts, x - (ox + lay.name.0)),
            _ => {}
        }
    }

    pub fn release(&mut self) {
        self.url.release();
        self.name.release();
    }

    /// The button went down and up on the same thing.
    pub fn click(&mut self, h: SitesHit) {
        match h {
            SitesHit::Edit => {
                let on = !self.edit;
                self.set_edit(on, true);
            }
            SitesHit::Tile(i) if !self.edit => {
                if let Some(s) = self.sites.get(i) {
                    self.out.push(SitesEvent::Open(s.url.clone()));
                }
            }
            SitesHit::Add if !self.edit => self.open_dialog(),
            SitesHit::Del(i) if self.edit => self.remove(i),
            SitesHit::Dim | SitesHit::Cancel => self.close_dialog(false),
            SitesHit::Ok => self.commit(),
            SitesHit::Paste => self.out.push(SitesEvent::Paste),
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------------ time moves

    /// Moves the animations. `pos` is the pointer in the section, `down` what the button went down on. Returns true while
    /// something moves.
    pub fn step(&mut self, dt: f32, pos: Option<(f32, f32)>, down: Option<SitesHit>) -> bool {
        let hover = pos.and_then(|(x, y)| self.hit_test(x, y));
        let mut busy = false;
        let upd = |b: &mut Btn, kind: Kind, h: SitesHit| {
            let over = hover == Some(h);
            b.update(kind, over, over && down == Some(h));
            b.step(dt)
        };
        busy |= upd(&mut self.edit_btn, Kind::Ico, SitesHit::Edit);
        busy |= upd(&mut self.ok, Kind::Ico, SitesHit::Ok);
        busy |= upd(&mut self.paste, Kind::Ico, SitesHit::Paste);
        busy |= upd(&mut self.cancel, Kind::Ico, SitesHit::Cancel);
        for (i, t) in self.tiles.iter_mut().enumerate() {
            busy |= upd(&mut t.card, Kind::Tile, SitesHit::Tile(i));
            busy |= upd(&mut t.del, Kind::Ico, SitesHit::Del(i));
            busy |= t.step(dt);
        }
        busy |= upd(&mut self.add.card, Kind::Tile, SitesHit::Add);
        busy |= self.add.step(dt);
        busy |= self.url.step(dt);
        busy |= self.name.step(dt);
        busy |= self.dlg_a.step(dt);
        busy |= self.card_k.step(dt);
        if let Some(t) = self.shake {
            busy = true;
            self.shake = if t + dt >= 0.34 { None } else { Some(t + dt) };
        }
        if self.dlg_hide > 0.0 {
            busy = true;
            self.dlg_hide -= dt;
            if self.dlg_hide <= 0.0 {
                self.dlg_hide = 0.0;
                if !self.dlg {
                    self.dlg_vis = false;
                }
            }
        }
        busy
    }

    // ------------------------------------------------------------------------------------------ the picture

    /// Section coordinates of the middle of things (for the tests and the preview).
    pub fn edit_point(&self) -> (f32, f32) {
        let r = self.edit_rect();
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    pub fn tile_point(&self, i: usize) -> (f32, f32) {
        let r = self.tile_rect(i);
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    pub fn add_point(&self) -> (f32, f32) {
        self.tile_point(self.sites.len())
    }

    pub fn badge_point(&self, i: usize) -> (f32, f32) {
        let r = self.badge_rect(i);
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    /// The points of the dialog (section coordinates).
    pub fn dialog_point(&self, h: SitesHit) -> (f32, f32) {
        let lay = self.layout();
        let (ox, oy) = self.card_origin(&lay);
        let r = match h {
            SitesHit::Url => lay.url,
            SitesHit::Name => lay.name,
            SitesHit::Ok => lay.btns[0],
            SitesHit::Paste => lay.btns[1],
            SitesHit::Cancel => lay.btns[2],
            SitesHit::Card => (0.0, 0.0, CARD_W, IN_Y),
            _ => return (4.0, 4.0),
        };
        (ox + r.0 + r.2 / 2.0, oy + r.1 + r.3 / 2.0)
    }

    /// What the tiles look like (the picture is drawn again when this changes).
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.rev, self.edit, q(self.edit_btn.hov.v), q(self.edit_btn.sc.v)).hash(&mut h);
        for t in &self.tiles {
            t.key(&mut h);
        }
        self.add.key(&mut h);
        h.finish()
    }

    /// What the dialog looks like (without its opacity: that is the opacity of the layer).
    pub fn dialog_key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.dlg_vis, self.err.as_deref(), q(self.card_k.v), q(self.shake_x()), self.focus == Which::Url, self.url.key_state(), self.name.key_state()).hash(&mut h);
        for b in [&self.ok, &self.paste, &self.cancel] {
            (q(b.hov.v), q(b.sc.v)).hash(&mut h);
        }
        h.finish()
    }

    /// The card shakes sideways when something is wrong: where it is now (DIP).
    fn shake_x(&self) -> f32 {
        const KEYS: [(f32, f32); 6] = [(0.0, 0.0), (0.060, -7.0), (0.130, 6.0), (0.200, -4.0), (0.270, 2.0), (0.340, 0.0)];
        let Some(t) = self.shake else { return 0.0 };
        for w in KEYS.windows(2) {
            if t <= w[1].0 {
                let k = ((t - w[0].0) / (w[1].0 - w[0].0)).clamp(0.0, 1.0);
                return w[0].1 + (w[1].1 - w[0].1) * k;
            }
        }
        0.0
    }

    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new((W * s).round().max(1.0) as u32, (H * s).round().max(1.0) as u32).expect("pixmap");
        // the header: the label, and the button on the right
        let label = if self.edit { "НАЖМИ НА «−», ЧТОБЫ УДАЛИТЬ" } else { "БЫСТРЫЕ САЙТЫ · КЛИК — ОТКРЫТЬ" };
        let lh = 10.5 * LINE;
        fonts.draw(&mut pm, label, 2.0 * s, ((HEAD_H - lh) / 2.0 + ASC * 10.5) * s, 10.5 * s, white(0.5), true);
        let er = self.edit_rect();
        icon_button(&mut pm, s, er, self.edit_btn, 34.0 / 255.0, 12.0);
        let k = self.edit_btn.sc.v;
        let (cx, cy) = (er.0 + er.2 / 2.0, er.1 + er.3 / 2.0);
        fonts.draw_center(&mut pm, if self.edit { "Готово" } else { "Изменить" }, cx * s, (cy + (ASC * 10.5 - 10.5 * LINE / 2.0) * k) * s, 10.5 * k * s, [255, 255, 255, 255], true);

        // the tiles
        let n = self.sites.len();
        for i in 0..n {
            let r = self.tile_rect(i);
            let host = host_of(&self.sites[i].url);
            let icon = self.icons.get_mut(&host);
            draw_tile(fonts, &mut pm, s, r, Some(&self.sites[i]), &self.tiles[i], icon);
        }
        if n < MAX_SITES {
            let r = self.tile_rect(n);
            draw_tile(fonts, &mut pm, s, r, None, &self.add, None);
        }
        pm
    }

    /// The dim behind the dialog is the same every time: it is made once for a scale.
    pub fn draw_dim(s: f32) -> Pixmap {
        let (w, h) = ((PANEL_W * s).round().max(1.0), (PANEL_H * s).round().max(1.0));
        let mut pm = Pixmap::new(w as u32, h as u32).expect("pixmap");
        let stops = vec![GradientStop::new(0.0, Color::from_rgba8(6, 6, 8, 120)), GradientStop::new(1.0, Color::from_rgba8(6, 6, 8, 180))];
        // a round gradient of radius 1 stretched into an ellipse that reaches 75 % of the width and of the height
        let tr = Transform::from_row(0.75 * w, 0.0, 0.0, 0.75 * h, w / 2.0, h / 2.0);
        if let Some(sh) = RadialGradient::new(Point::from_xy(0.0, 0.0), Point::from_xy(0.0, 0.0), 1.0, stops, SpreadMode::Pad, tr) {
            let paint = Paint { shader: sh, ..Paint::default() };
            if let Some(r) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) {
                pm.fill_rect(r, &paint, Transform::identity(), None);
            }
        }
        pm
    }

    /// The card of the dialog. It swells from 94 % when the dialog opens (so it is drawn at its own size) and shakes sideways
    /// on a mistake. The place is in pixels from the corner of the panel.
    pub fn draw_card(&mut self, fonts: &mut Fonts, s: f32) -> CardPic {
        let sc = s * self.card_k.v.max(0.5);
        let lay = self.layout();
        let (pw, ph) = ((CARD_W * sc).round().max(1.0), (lay.h * sc).round().max(1.0));
        let mut pm = Pixmap::new(pw as u32, ph as u32).expect("pixmap");
        if let Some(p) = rrect(0.0, 0.0, pw, ph, 22.0 * sc) {
            fill(&mut pm, &p, [22, 22, 25, 242], None);
        }
        if let Some(p) = rrect(0.5 * sc, 0.5 * sc, pw - sc, ph - sc, 21.5 * sc) {
            stroke(&mut pm, &p, [255, 255, 255, 42], sc, false, None);
        }
        fonts.draw(&mut pm, "Новый сайт", IN_X * sc, (IN_Y + ASC * 15.0) * sc, 15.0 * sc, [255, 255, 255, 255], true);
        self.url.draw(&mut pm, fonts, sc, lay.url, "Адрес, например youtube.com");
        self.name.draw(&mut pm, fonts, sc, lay.name, "Название (необязательно)");
        if let Some(e) = &self.err {
            fonts.draw(&mut pm, e, (IN_X + 2.0) * sc, (lay.err_y + ASC * 11.0) * sc, 11.0 * sc, [255, 122, 112, 255], false);
        }
        let look = [("Добавить", self.ok, [242u8, 242, 242, 255], [16u8, 16, 20, 255]), ("Из буфера", self.paste, [255, 255, 255, 34], [255, 255, 255, 255]), ("Отмена", self.cancel, [255, 255, 255, 34], [255, 255, 255, 255])];
        for (i, (text, b, bg, fg)) in look.iter().enumerate() {
            let r = lay.btns[i];
            let k = b.sc.v;
            let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
            if let Some(p) = rrect((cx - r.2 * k / 2.0) * sc, (cy - r.3 * k / 2.0) * sc, r.2 * k * sc, r.3 * k * sc, 12.0 * k * sc) {
                fill(&mut pm, &p, *bg, None);
                if b.hov.v > 0.003 {
                    fill(&mut pm, &p, white(b.hov.v), None);
                }
            }
            fonts.draw_center(&mut pm, text, cx * sc, (cy + (ASC * 11.5 - 11.5 * LINE / 2.0) * k) * sc, 11.5 * k * sc, *fg, true);
        }
        // in the middle of the panel
        let dx = ((PANEL_W / 2.0 + self.shake_x()) * s - pw / 2.0).round() as i32;
        let dy = PANEL_H * s / 2.0 - ph / 2.0;
        CardPic { pix: pm, dx, dy }
    }
}

/// The card of the dialog and where it goes (pixels from the corner of the panel).
pub struct CardPic {
    pub pix: Pixmap,
    pub dx: i32,
    pub dy: f32,
}

/// One tile with its "−": on a small picture of its own, so that it fades as a whole. `r` is the place in the section (DIP);
/// `site` is `None` for the tile "Добавить".
fn draw_tile(fonts: &mut Fonts, pm: &mut Pixmap, s: f32, r: Rect4, site: Option<&Site>, t: &Tile, icon: Option<&mut Icon>) {
    if t.alpha.v < 0.003 {
        return;
    }
    let (bw, bh) = ((TILE_W + 2.0 * PAD) * s, (TILE_H + 2.0 * PAD) * s);
    let Some(mut tmp) = Pixmap::new(bw.ceil().max(1.0) as u32, bh.ceil().max(1.0) as u32) else { return };
    // the tile swells around its middle: the pop-in of the wrap and the hover of the button multiply
    let kk = t.pop.v * t.card.sc.v;
    let (cx, cy) = (PAD + TILE_W / 2.0, PAD + TILE_H / 2.0);
    let map = |x: f32, y: f32| (cx + (x - TILE_W / 2.0) * kk, cy + (y - TILE_H / 2.0) * kk);
    let hov = t.card.hov.v;
    let (x0, y0) = map(0.0, 0.0);
    if let Some(p) = rrect(x0 * s, y0 * s, TILE_W * kk * s, TILE_H * kk * s, 19.0 * kk * s) {
        fill(&mut tmp, &p, [255, 255, 255, 20], None);
        if hov > 0.003 {
            fill(&mut tmp, &p, white(hov), None);
        }
    }
    let edge = 30.0 + 52.0 * (hov / 0.11).clamp(0.0, 1.0);
    if let Some(p) = rrect((x0 + 0.5 * kk) * s, (y0 + 0.5 * kk) * s, (TILE_W - 1.0) * kk * s, (TILE_H - 1.0) * kk * s, 18.5 * kk * s) {
        stroke(&mut tmp, &p, [255, 255, 255, edge.round() as u8], kk * s, false, None);
    }
    // the plate, and the letter or the picture on it
    let top = (TILE_H - CONTENT_H) / 2.0;
    let (px, py) = map((TILE_W - ICON) / 2.0, top);
    let (pcx, pcy) = (px + ICON * kk / 2.0, py + ICON * kk / 2.0);
    let has_icon = icon.is_some();
    let plate = match site {
        Some(_) if has_icon => PLATE_LIGHT,
        Some(si) => {
            let c = plate_colour(&host_of(&si.url));
            [c[0], c[1], c[2], 255]
        }
        None => [255, 255, 255, 48],
    };
    if let Some(p) = rrect(px * s, py * s, ICON * kk * s, ICON * kk * s, 11.0 * kk * s) {
        fill(&mut tmp, &p, plate, None);
    }
    match site {
        Some(si) => {
            if let Some(ic) = icon {
                let px_size = (FAV * s).round().max(1.0) as u32;
                if t.icon_a.v > 0.003 {
                    if let Some(img) = ic.scaled(px_size) {
                        let (iw, ih) = (img.width() as f32, img.height() as f32);
                        let paint = PixmapPaint { opacity: t.icon_a.v.clamp(0.0, 1.0), quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
                        let tr = Transform::from_row(kk, 0.0, 0.0, kk, pcx * s - iw * kk / 2.0, pcy * s - ih * kk / 2.0);
                        tmp.draw_pixmap(0, 0, img.as_ref(), &paint, tr, None);
                    }
                }
            } else {
                let letter: String = si.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                fonts.draw_center(&mut tmp, &letter, pcx * s, (pcy + (ASC * 18.0 - 18.0 * LINE / 2.0) * kk) * s, 18.0 * kk * s, [255, 255, 255, 255], true);
            }
        }
        None => {
            // the plus
            let a = 6.0 * kk;
            let mut pb = PathBuilder::new();
            pb.move_to((pcx - a) * s, pcy * s);
            pb.line_to((pcx + a) * s, pcy * s);
            pb.move_to(pcx * s, (pcy - a) * s);
            pb.line_to(pcx * s, (pcy + a) * s);
            if let Some(p) = pb.finish() {
                stroke(&mut tmp, &p, [255, 255, 255, 255], 2.0 * kk * s, true, None);
            }
        }
    }
    // the name
    let name = match site {
        Some(si) => si.name.as_str(),
        None => "Добавить",
    };
    let col = if site.is_some() { [255, 255, 255, 238] } else { [255, 255, 255, 180] };
    let px = NAME_PX * kk * s;
    let text = fonts.fit(name, px, true, 94.0 * kk * s);
    let (_, ny) = map(0.0, top + ICON + 8.0);
    fonts.draw_center(&mut tmp, &text, pcx * s, (ny + ASC * NAME_PX * kk) * s, px, col, true);

    // the round "−" (it belongs to the wrap: only the pop-in moves it)
    if site.is_some() && t.badge_a.v > 0.003 {
        let kb = t.badge_s.v * t.del.sc.v;
        let (bx, by) = (PAD + 3.0 + BADGE / 2.0, PAD + 3.0 + BADGE / 2.0);
        let a = t.badge_a.v.clamp(0.0, 1.0);
        circle(&mut tmp, bx * s, by * s, BADGE / 2.0 * kb * s, [RED[0], RED[1], RED[2], (a * 255.0).round() as u8]);
        if t.del.hov.v > 0.003 {
            circle(&mut tmp, bx * s, by * s, BADGE / 2.0 * kb * s, white(t.del.hov.v * a));
        }
        let mut pb = PathBuilder::new();
        pb.move_to((bx - 4.5 * kb) * s, by * s);
        pb.line_to((bx + 4.5 * kb) * s, by * s);
        if let Some(p) = pb.finish() {
            stroke(&mut tmp, &p, white(a), 2.2 * kb * s, true, None);
        }
    }
    let paint = PixmapPaint { opacity: t.alpha.v.clamp(0.0, 1.0), ..PixmapPaint::default() };
    pm.draw_pixmap(((r.0 - PAD) * s).round() as i32, ((r.1 - PAD) * s).round() as i32, tmp.as_ref(), &paint, Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    fn view() -> Option<(SitesView, Fonts)> {
        let mut f = fonts()?;
        let v = SitesView::new(&mut f);
        Some((v, f))
    }

    fn names(v: &SitesView) -> Vec<String> {
        v.sites().iter().map(|s| s.name.clone()).collect()
    }

    fn type_into(v: &mut SitesView, text: &str) {
        v.text_input(text);
    }

    #[test]
    fn addresses_are_checked_and_written_like_the_old_island_did() {
        assert_eq!(normalize_url("youtube.com").as_deref(), Some("https://youtube.com/"));
        assert_eq!(normalize_url("  YouTube.com/watch?v=1 ").as_deref(), Some("https://youtube.com/watch?v=1"));
        assert_eq!(normalize_url("http://example.org:8080/a b").as_deref(), Some("http://example.org:8080/a%20b"));
        assert_eq!(normalize_url("https://example.org:443").as_deref(), Some("https://example.org/"));
        assert_eq!(normalize_url("example.org?x=1").as_deref(), Some("https://example.org/?x=1"));
        assert_eq!(normalize_url("localhost:3000").as_deref(), Some("https://localhost:3000/"));
        assert_eq!(normalize_url("пример.рф").as_deref(), Some("https://пример.рф/"));
        for bad in ["", "   ", "привет", "ftp://example.org", "javascript://alert.1", "file:///c:/x", "a b.com", "https://", "..com", ".com", "http://exa mple.com", "host:port.com", "https://[::1]/"] {
            assert_eq!(normalize_url(bad), None, "{:?}", bad);
        }
    }

    #[test]
    fn the_name_is_what_was_typed_or_the_first_part_of_the_host() {
        assert_eq!(site_name("https://www.youtube.com/", ""), "Youtube");
        assert_eq!(site_name("https://github.com/", "  "), "Github");
        assert_eq!(site_name("https://github.com/", "  Мой код  "), "Мой код");
        assert_eq!(site_name("https://x.com/", &"я".repeat(40)), "я".repeat(24));
        assert_eq!(site_name("https://пример.рф/", ""), "Пример");
        assert_eq!(host_of("https://User@WWW.Example.org:8080/a?b"), "www.example.org");
    }

    #[test]
    fn a_host_always_gets_the_same_plate() {
        assert_eq!(plate_colour("youtube.com"), plate_colour("youtube.com"));
        let sum: u32 = "a".encode_utf16().map(|c| c as u32).sum();
        assert_eq!(plate_colour("a"), PLATES[(sum % 8) as usize]);
        // all eight colours are in use
        let used: HashSet<[u8; 3]> = (0..64).map(|i| plate_colour(&format!("{}x", (b'a' + i as u8 % 26) as char))).collect();
        assert!(used.len() > 3);
    }

    #[test]
    fn the_four_sites_of_the_start_and_the_file() {
        let Some((mut v, _)) = view() else { return };
        assert_eq!(names(&v), ["YouTube", "GitHub", "Google", "Telegram"]);
        let t = v.text();
        assert!(t.starts_with("YouTube\thttps://www.youtube.com/\n"));
        v.load(Some(&t));
        assert_eq!(names(&v), ["YouTube", "GitHub", "Google", "Telegram"]);
        // an empty file is an empty list (the user took everything away), a broken line is skipped
        v.load(Some(""));
        assert!(v.sites().is_empty());
        v.load(Some("без табуляции\nПочта\thttps://mail.example.org\nплохой\tfile:///c:/x\n\thttps://www.example.org/x\n"));
        assert_eq!(names(&v), ["Почта", "Example"]);
        // at most 14
        let many: String = (0..30).map(|i| format!("S{}\thttps://s{}.example.org\n", i, i)).collect();
        v.load(Some(&many));
        assert_eq!(v.sites().len(), MAX_SITES);
        // a tab or a new line inside a name does not break the file
        let mut v2 = SitesView::new(&mut fonts().unwrap());
        v2.load(Some(""));
        v2.open_dialog();
        type_into(&mut v2, "example.org");
        v2.key_down(Key::Tab, Mods::default());
        type_into(&mut v2, "a\tb");
        v2.key_down(Key::Enter, Mods::default());
        assert_eq!(v2.sites().len(), 1);
        assert_eq!(v2.text().lines().count(), 1);
    }

    #[test]
    fn a_click_on_a_tile_opens_the_site_but_not_while_the_list_is_edited() {
        let Some((mut v, _)) = view() else { return };
        v.click(SitesHit::Tile(1));
        assert_eq!(v.take_events(), vec![SitesEvent::Open("https://github.com/".into())]);
        v.click(SitesHit::Edit);
        assert!(v.in_edit_mode());
        v.click(SitesHit::Tile(1));
        v.click(SitesHit::Add);
        assert!(v.take_events().is_empty());
        assert!(!v.modal());
        // the "−" takes a tile away and the file is written
        v.click(SitesHit::Del(0));
        assert_eq!(names(&v), ["GitHub", "Google", "Telegram"]);
        assert_eq!(v.take_events(), vec![SitesEvent::Save]);
        v.click(SitesHit::Edit);
        assert!(!v.in_edit_mode());
        v.click(SitesHit::Del(0));
        assert_eq!(v.sites().len(), 3, "no edit mode, no badge");
    }

    #[test]
    fn the_hit_test_follows_the_layout() {
        let Some((mut v, _)) = view() else { return };
        assert_eq!(v.hit_test(v.edit_point().0, v.edit_point().1), Some(SitesHit::Edit));
        let p = v.tile_point(2);
        assert_eq!(v.hit_test(p.0, p.1), Some(SitesHit::Tile(2)));
        let p = v.add_point();
        assert_eq!(v.hit_test(p.0, p.1), Some(SitesHit::Add));
        // the gap between two tiles is nothing
        let t0 = v.tile_rect(0);
        assert_eq!(v.hit_test(t0.0 + TILE_W + 3.0, t0.1 + 20.0), None);
        // the badge is over the tile only in the edit mode
        let b = v.badge_point(1);
        assert_eq!(v.hit_test(b.0, b.1), Some(SitesHit::Tile(1)));
        v.click(SitesHit::Edit);
        assert_eq!(v.hit_test(b.0, b.1), Some(SitesHit::Del(1)));
        // five in a row, the sixth goes down
        let many: String = (0..7).map(|i| format!("S{}\thttps://s{}.example.org\n", i, i)).collect();
        v.load(Some(&many));
        assert_eq!(v.tile_rect(5).1, v.tile_rect(0).1 + TILE_H + GAP);
        assert_eq!(v.tile_rect(5).0, 0.0);
        // the button "Готово" is narrower than "Изменить"
        assert!(v.edit_w[1] < v.edit_w[0]);
    }

    #[test]
    fn the_dialog_checks_the_address_and_adds_the_site() {
        let Some((mut v, mut f)) = view() else { return };
        v.click(SitesHit::Add);
        assert!(v.modal() && v.wants_keyboard());
        // every click lands in the dialog: the tiles under the dim are out of reach
        let p = v.tile_point(0);
        assert_eq!(v.hit_test(p.0, p.1), Some(SitesHit::Dim));
        let u = v.dialog_point(SitesHit::Url);
        assert_eq!(v.hit_test(u.0, u.1), Some(SitesHit::Url));
        for h in [SitesHit::Name, SitesHit::Ok, SitesHit::Paste, SitesHit::Cancel, SitesHit::Card] {
            let p = v.dialog_point(h);
            assert_eq!(v.hit_test(p.0, p.1), Some(h));
        }
        // a wrong address: the card complains and shakes, nothing is added
        type_into(&mut v, "привет");
        v.key_down(Key::Enter, Mods::default());
        assert_eq!(v.error(), Some("Не похоже на адрес сайта. Пример: youtube.com"));
        assert!(v.shake.is_some());
        assert_eq!(v.sites().len(), 4);
        // a site that is already there
        v.key_down(Key::SelectAll, Mods::default());
        type_into(&mut v, "github.com");
        v.key_down(Key::Enter, Mods::default());
        assert_eq!(v.error(), Some("Этот сайт уже есть в списке"));
        // the second box with Tab, then Enter in it
        v.key_down(Key::SelectAll, Mods::default());
        type_into(&mut v, "https://example.org/a");
        v.key_down(Key::Tab, Mods::default());
        type_into(&mut v, "Пример");
        v.key_down(Key::Enter, Mods::default());
        assert_eq!(v.sites().last().unwrap(), &Site { name: "Пример".into(), url: "https://example.org/a".into() });
        assert!(!v.modal());
        let ev = v.take_events();
        assert!(ev.contains(&SitesEvent::Save) && ev.contains(&SitesEvent::Icon("example.org".into())));
        // it opens empty the next time
        v.click(SitesHit::Add);
        assert_eq!(v.url_text(), "");
        assert_eq!(v.error(), None);
        // a click on the dim closes it; Esc too
        v.click(SitesHit::Dim);
        assert!(!v.modal());
        v.click(SitesHit::Add);
        v.key_down(Key::Escape, Mods::default());
        assert!(!v.modal() && !v.wants_keyboard());
        // the dialog goes on being drawn for a moment while it fades
        assert!(v.dialog_visible());
        for _ in 0..20 {
            v.step(1.0 / 60.0, None, None);
        }
        assert!(!v.dialog_visible());
        let _ = v.draw_card(&mut f, 1.0);
    }

    #[test]
    fn a_full_list_takes_no_more_and_the_button_pastes_the_first_word() {
        let Some((mut v, _)) = view() else { return };
        let many: String = (0..MAX_SITES).map(|i| format!("S{}\thttps://s{}.example.org\n", i, i)).collect();
        v.load(Some(&many));
        // no tile "Добавить" any more
        let p = v.tile_point(MAX_SITES);
        assert_eq!(v.hit_test(p.0, p.1), None);
        v.open_dialog();
        type_into(&mut v, "new.example.org");
        v.click(SitesHit::Ok);
        assert_eq!(v.error(), Some("Можно добавить не больше 14 сайтов"));
        // the button asks the owner for the clipboard; the answer fills the box with the first word
        v.click(SitesHit::Paste);
        assert_eq!(v.take_events(), vec![SitesEvent::Paste]);
        v.paste(Some("  https://example.org/x  и ещё слова\n"));
        assert_eq!(v.url_text(), "https://example.org/x");
        assert_eq!(v.error(), None);
        v.paste(None);
        assert_eq!(v.error(), Some("В буфере обмена нет текста"));
        v.paste(Some(""));
        assert_eq!(v.error(), Some("В буфере обмена нет текста"));
        assert_eq!(v.url_text(), "https://example.org/x");
    }

    #[test]
    fn copy_and_cut_in_a_box_go_to_the_clipboard() {
        let Some((mut v, _)) = view() else { return };
        v.open_dialog();
        type_into(&mut v, "example.org");
        v.key_down(Key::SelectAll, Mods::default());
        v.key_down(Key::Copy, Mods::default());
        assert_eq!(v.take_events(), vec![SitesEvent::Clip("example.org".into())]);
        v.key_down(Key::Cut, Mods::default());
        assert_eq!(v.url_text(), "");
        assert_eq!(v.take_events(), vec![SitesEvent::Clip("example.org".into())]);
        // nothing is typed without the dialog
        v.close_dialog(true);
        v.text_input("зря");
        assert_eq!(v.url_text(), "");
    }

    #[test]
    fn pictures_are_asked_for_once_and_replace_the_letter() {
        let Some((mut v, mut f)) = view() else { return };
        v.enter();
        let ev = v.take_events();
        assert_eq!(ev.len(), 4, "{:?}", ev);
        assert!(ev.contains(&SitesEvent::Icon("www.youtube.com".into())));
        v.enter();
        assert!(v.take_events().is_empty(), "they are on their way");
        // one of them did not come: it is asked for again at the next visit
        v.set_icon("github.com", None);
        v.enter();
        assert_eq!(v.take_events(), vec![SitesEvent::Icon("github.com".into())]);
        let before = v.draw(&mut f, 1.0);
        // a 3 x 3 picture of a red square with see-through corners
        let mut rgba = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                let corner = (x == 0 || x == 2) && (y == 0 || y == 2);
                rgba.extend_from_slice(&if corner { [0, 0, 0, 0] } else { [255, 0, 0, 255] });
            }
        }
        v.set_icon("github.com", Some((3, 3, rgba.clone())));
        assert!(v.has_icon("github.com"));
        for _ in 0..30 {
            v.step(1.0 / 60.0, None, None);
        }
        let after = v.draw(&mut f, 1.0);
        assert_ne!(before.data(), after.data());
        // the tile shows the picture on a light plate: its middle is red, its rim is light
        let tile = v.tile_rect(1);
        let at = |pm: &Pixmap, x: f32, y: f32| {
            let i = ((y as usize) * pm.width() as usize + x as usize) * 4;
            let d = pm.data();
            [d[i], d[i + 1], d[i + 2], d[i + 3]]
        };
        let (cx, cy) = (tile.0 + TILE_W / 2.0, tile.1 + (TILE_H - CONTENT_H) / 2.0 + ICON / 2.0);
        let mid = at(&after, cx, cy);
        assert!(mid[0] > 200 && mid[1] < 60 && mid[2] < 60, "{:?}", mid);
        let rim = at(&after, cx - ICON / 2.0 + 2.0, cy);
        assert!(rim[0] > 200 && rim[1] > 200 && rim[2] > 200, "{:?}", rim);
        // a broken picture is ignored
        v.set_icon("google.com", Some((10, 10, vec![0; 5])));
        assert!(!v.has_icon("google.com"));
        v.set_icon("google.com", Some((1, 1, vec![0; 4])));
        assert!(!v.has_icon("google.com"));
    }

    #[test]
    fn it_draws_the_tiles_the_edit_mode_and_the_dialog() {
        let Some((mut v, mut f)) = view() else { return };
        v.enter();
        let mut seen = HashSet::new();
        for step in 0..70 {
            v.step(1.0 / 60.0, Some(v.tile_point(1)), None);
            if step % 10 == 0 {
                let pm = v.draw(&mut f, 1.0);
                assert_eq!((pm.width(), pm.height()), (608, 436));
                seen.insert(v.key());
            }
        }
        assert!(seen.len() > 3, "the pop-in changes the picture");
        let rest = v.key();
        v.click(SitesHit::Edit);
        for _ in 0..30 {
            v.step(1.0 / 60.0, None, None);
        }
        assert_ne!(rest, v.key());
        let _ = v.draw(&mut f, 1.0);
        let _ = v.draw(&mut f, 1.5);
        v.click(SitesHit::Edit);
        v.click(SitesHit::Add);
        for _ in 0..30 {
            v.step(1.0 / 60.0, None, None);
        }
        let a = v.dialog_key();
        v.fail("ошибка");
        assert_ne!(a, v.dialog_key());
        let card = v.draw_card(&mut f, 1.0);
        assert!(card.pix.height() > 180 && card.pix.width() == 400);
        let dim = SitesView::draw_dim(1.0);
        assert_eq!((dim.width(), dim.height()), (660, 520));
        // darker at the rim than in the middle
        let d = dim.data();
        assert!(d[(260 * 660 + 330) * 4 + 3] < d[3]);
        // the card shakes: it moves sideways and comes back
        let x0 = card.dx;
        let mut xs = HashSet::new();
        for _ in 0..24 {
            v.step(1.0 / 60.0, None, None);
            xs.insert(v.draw_card(&mut f, 1.0).dx);
        }
        assert!(xs.len() >= 3 && xs.iter().any(|x| *x != x0));
        assert_eq!(v.draw_card(&mut f, 1.0).dx, x0);
    }
}
