//! The side drawer (Island Drawer 1.2.7 of the PowerShell version): a thin glass handle on the right edge of the screen;
//! a click opens a small glass drawer with shortcuts. It wears the colour, the glass and the transparency of the pill.
//! Platform independent: the platform gives the work area, the mouse, pictures of the screen and the icons, and shows
//! the frames.

use crate::compose::{self, GlassRef, LayerRef, Material, Shape, Sweep};
use crate::draw::{circle, fill, rrect, stroke};
use crate::liveglass::{self, Area, Blurred, LiveGlass, LivePic};
use crate::shelfview::FilePic;
use crate::spring::Spring;
use crate::text::Fonts;
use crate::tween::{Ease, Tween, Tween4};
use crate::ui::Frame;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use tiny_skia::{FilterQuality, IntSize, PathBuilder, Pixmap, PixmapPaint, Transform};

/// The window the drawer lives in (DIP); its right edge is the edge of the work area.
pub const WIN_W: f32 = 340.0;
pub const WIN_H: f32 = 520.0;
const EDGE: f32 = 4.0;
const TILE: f32 = 44.0;
const GAP: f32 = 6.0;
const PAD: f32 = 9.0;
const ROWS: usize = 7;
const COLS: usize = 3;
/// 7 rows and 3 columns, one place is taken by "+".
pub const MAX_ITEMS: usize = ROWS * COLS - 1;
const HANDLE: (f32, f32) = (9.0, 58.0);
/// The curved edge of the glass: narrower than the pill's, the drawer is narrow.
const BEVEL: f32 = 17.0;
const LIGHT: (f32, f32) = (-0.7071, -0.7071);
/// The plates of the letters (a site, a file without an icon).
const LETTERS: [[u8; 3]; 8] = [[0x5E, 0x8B, 0xFF], [0x34, 0xC2, 0x8A], [0xFF, 0x8A, 0x4C], [0xB4, 0x6B, 0xFF], [0xFF, 0x5E, 0x87], [0x3C, 0xB8, 0xE0], [0xE0, 0xA9, 0x3C], [0x7C, 0x8A, 0xA0]];

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub path: String,
}

/// What the drawer looks like: taken from the pill, or its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerLook {
    /// the colour of the theme, else of the cover of the song
    pub base: Option<[u8; 3]>,
    pub accent: [u8; 3],
    pub glass: bool,
    pub alpha: u8,
    pub refract: u8,
    pub hide_full: bool,
}

impl Default for DrawerLook {
    fn default() -> Self {
        DrawerLook { base: None, accent: [0xF2; 3], glass: true, alpha: 55, refract: 85, hide_full: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opts {
    /// where the handle sits: a part of the height of the work area
    pub pos_y: f32,
    pub auto_close: bool,
    /// colour, glass and transparency as the pill's
    pub sync: bool,
    /// what it looks like when they are not
    pub own: DrawerLook,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { pos_y: 0.5, auto_close: true, sync: true, own: DrawerLook::default() }
    }
}

impl Opts {
    /// From the keys of the settings file.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Opts {
        let d = Opts::default();
        let flag = |k: &str, d: bool| get(k).map_or(d, |v| v.trim() != "0");
        let num = |k: &str, d: f32| get(k).and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(d);
        Opts {
            pos_y: num("drawerPosY", d.pos_y).clamp(0.08, 0.92),
            auto_close: flag("drawerAutoClose", d.auto_close),
            sync: flag("drawerSync", d.sync),
            own: DrawerLook {
                glass: flag("drawerGlass", d.own.glass),
                alpha: num("drawerAlpha", d.own.alpha as f32).clamp(0.0, 100.0) as u8,
                refract: num("drawerRefract", d.own.refract as f32).clamp(0.0, 120.0) as u8,
                hide_full: flag("drawerHideFull", d.own.hide_full),
                ..d.own
            },
        }
    }

    pub fn pairs(&self) -> [(&'static str, String); 7] {
        let b = |v: bool| if v { "1" } else { "0" }.to_string();
        [
            ("drawerPosY", format!("{:.2}", self.pos_y)),
            ("drawerAutoClose", b(self.auto_close)),
            ("drawerSync", b(self.sync)),
            ("drawerGlass", b(self.own.glass)),
            ("drawerAlpha", self.own.alpha.to_string()),
            ("drawerRefract", self.own.refract.to_string()),
            ("drawerHideFull", b(self.own.hide_full)),
        ]
    }
}

pub fn is_url(p: &str) -> bool {
    let low = p.to_ascii_lowercase();
    let rest = low.strip_prefix("http://").or_else(|| low.strip_prefix("https://"));
    rest.is_some_and(|r| !r.is_empty()) && !p.chars().any(char::is_whitespace)
}

/// The host of a site without "www.", else the name of the file without its extension.
pub fn item_name(p: &str) -> String {
    if is_url(p) {
        let rest = p.split_once("://").map_or(p, |x| x.1);
        let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
        let host = host.rsplit('@').next().unwrap_or(host);
        let host = host.split(':').next().unwrap_or(host).to_lowercase();
        return host.strip_prefix("www.").unwrap_or(&host).to_string();
    }
    let trimmed = p.trim_end_matches(['\\', '/']);
    let last = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    match last.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem.to_string(),
        _ => last.to_string(),
    }
}

/// One shortcut a line: name, tab, path.
pub fn parse_items(text: &str) -> Vec<Item> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|l| {
            let (name, path) = l.split_once('\t')?;
            let (name, path) = (name.trim(), path.trim());
            (!path.is_empty()).then(|| Item { name: if name.is_empty() { item_name(path) } else { name.to_string() }, path: path.to_string() })
        })
        .take(MAX_ITEMS)
        .collect()
}

pub fn items_text(items: &[Item]) -> String {
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    items.iter().map(|i| format!("{}\t{}\n", clean(&i.name), clean(&i.path))).collect()
}

/// The settings file of the PowerShell drawer (`%LOCALAPPDATA%\IslandDrawer\settings.json`).
pub fn import_old(json: &str) -> Option<(Vec<Item>, Opts)> {
    use serde_json::Value;
    let v: Value = serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()?;
    let o = v.as_object()?;
    // (PowerShell writes a list of one in more than one way)
    let list = match o.get("items") {
        Some(Value::Array(a)) => a.clone(),
        Some(x) => x.get("value").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![x.clone()]),
        None => Vec::new(),
    };
    let items = list
        .iter()
        .filter_map(|i| {
            let path = i.get("p")?.as_str()?.trim();
            let name = i.get("n").and_then(Value::as_str).unwrap_or("").trim();
            (!path.is_empty()).then(|| Item { name: if name.is_empty() { item_name(path) } else { name.to_string() }, path: path.to_string() })
        })
        .take(MAX_ITEMS)
        .collect();
    let mut opts = Opts::default();
    let num = |k: &str| o.get(k).and_then(Value::as_f64);
    let flag = |k: &str| o.get(k).and_then(Value::as_bool);
    if let Some(v) = num("posY") {
        opts.pos_y = (v as f32).clamp(0.08, 0.92);
    }
    opts.auto_close = flag("autoClose").unwrap_or(opts.auto_close);
    opts.sync = flag("sync").unwrap_or(opts.sync);
    opts.own.glass = flag("glass").unwrap_or(opts.own.glass);
    opts.own.hide_full = flag("hideFull").unwrap_or(opts.own.hide_full);
    if let Some(v) = num("glassAlpha") {
        opts.own.alpha = v.clamp(0.0, 100.0) as u8;
    }
    if let Some(v) = num("glassRefract") {
        opts.own.refract = v.clamp(0.0, 120.0) as u8;
    }
    Some((items, opts))
}

/// Explorer, Notepad and the calculator, for the very first start.
pub fn first_items(windir: &str, exists: impl Fn(&str) -> bool) -> Vec<Item> {
    [("Проводник", "explorer.exe"), ("Блокнот", "System32\\notepad.exe"), ("Калькулятор", "System32\\calc.exe")]
        .iter()
        .map(|(n, f)| Item { name: n.to_string(), path: format!("{windir}\\{f}") })
        .filter(|i| exists(&i.path))
        .collect()
}

/// The answer of a file dialog that allows several files: "folder\0a\0b\0\0", or one full path.
pub fn parse_multi_select(buf: &[u16]) -> Vec<String> {
    let parts: Vec<String> = buf.split(|&c| c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
    if parts.len() < 2 {
        return parts;
    }
    let dir = parts[0].trim_end_matches('\\');
    parts[1..].iter().map(|f| format!("{dir}\\{f}")).collect()
}

enum Icon {
    Asked,
    Missing,
    Pic(Pixmap),
}

#[derive(Clone, Copy, PartialEq)]
enum Press {
    Tile(usize),
    Badge(usize),
}

/// The name shown next to a tile: its right end and its middle (window DIP).
struct Tip {
    text: String,
    right: f32,
    mid: f32,
}

struct Tile {
    op: Tween,
    sc: Tween,
    dx: Tween,
    hov: Tween,
    badge: Tween,
    /// seconds into the shake of a failed launch, below 0 = none
    shake: f32,
    base: Option<Pixmap>,
}

impl Tile {
    fn new() -> Tile {
        Tile { op: Tween::new(1.0), sc: Tween::new(1.0), dx: Tween::new(0.0), hov: Tween::new(0.0), badge: Tween::new(0.0), shake: -1.0, base: None }
    }

    fn active(&self) -> bool {
        self.op.active() || self.sc.active() || self.dx.active() || self.hov.active() || self.badge.active() || self.shake >= 0.0
    }

    fn step(&mut self, dt: f32) -> bool {
        let was = self.active();
        for t in [&mut self.op, &mut self.sc, &mut self.dx, &mut self.hov, &mut self.badge] {
            t.step(dt);
        }
        if self.shake >= 0.0 {
            self.shake += dt;
            if self.shake >= 0.275 {
                self.shake = -1.0;
            }
        }
        was
    }

    fn shake_x(&self) -> f32 {
        if self.shake < 0.0 {
            return 0.0;
        }
        const KEYS: [f32; 6] = [0.0, -5.0, 5.0, -3.0, 3.0, 0.0];
        let t = self.shake / 0.055;
        let i = (t as usize).min(4);
        KEYS[i] + (KEYS[i + 1] - KEYS[i]) * (t - i as f32).min(1.0)
    }
}

pub struct Drawer {
    fonts: Fonts,
    s: f32,
    work: (i32, i32, i32, i32),
    /// the corner of the window on the screen, its height and the middle of the handle in it
    ox: i32,
    oy: i32,
    win_h: f32,
    cy: f32,
    items: Vec<Item>,
    opts: Opts,
    pill: Option<DrawerLook>,
    transparency: bool,
    reduce: bool,
    expanded: bool,
    /// a click was made, the first picture of the screen is awaited
    waiting: bool,
    hover: bool,
    pressed: bool,
    edit: bool,
    busy: bool,
    w: Spring,
    h: Spring,
    r: Spring,
    cols: usize,
    rows: usize,
    pw: f32,
    ph: f32,
    tiles: Vec<Tile>,
    hot: Option<usize>,
    press: Option<Press>,
    tint: Tween4,
    wash: Tween,
    wash_rgb: [f32; 3],
    /// opacity of the glass picture and of the contents
    bd: Tween,
    body: Tween,
    sweep_x: Tween,
    sweep_a: Tween,
    tip: Option<Tip>,
    tip_a: Tween,
    light: (f32, f32),
    light_wait: f32,
    /// seconds until the drawer closes after a launch, below 0 = it does not
    close_in: f32,
    icons: HashMap<String, Icon>,
    ask_icons: Vec<String>,
    pic: Option<LivePic>,
    pic_id: u32,
    luma: f32,
    kept: Option<Blurred>,
    glass: Option<(u64, LiveGlass)>,
    ask_glass: bool,
    content: Option<Pixmap>,
    launch: Option<(usize, String)>,
    dialog: bool,
    changed: bool,
    watch: Option<(bool, bool)>,
    press_outside: Option<(i32, i32)>,
    dirty: bool,
}

impl Drawer {
    /// `s` = pixels per DIP, `work` = the work area of the screen (x, y, width, height in pixels).
    pub fn new(fonts: Fonts, s: f32, work: (i32, i32, i32, i32), mut items: Vec<Item>, opts: Opts) -> Drawer {
        items.truncate(MAX_ITEMS);
        let mut d = Drawer {
            fonts,
            s,
            work,
            ox: 0,
            oy: 0,
            win_h: WIN_H,
            cy: WIN_H / 2.0,
            items,
            opts,
            pill: None,
            transparency: true,
            reduce: false,
            expanded: false,
            waiting: false,
            hover: false,
            pressed: false,
            edit: false,
            busy: false,
            // it grows into the handle with a small pop
            w: Spring::new(4.0),
            h: Spring::new(20.0),
            r: Spring::new(2.0),
            cols: 1,
            rows: 1,
            pw: 0.0,
            ph: 0.0,
            tiles: Vec::new(),
            hot: None,
            press: None,
            tint: Tween4::new([11.0, 11.0, 15.0, 234.0]),
            wash: Tween::new(0.0),
            wash_rgb: [0.0; 3],
            bd: Tween::new(0.0),
            body: Tween::new(0.0),
            sweep_x: Tween::new(-140.0),
            sweep_a: Tween::new(0.0),
            tip: None,
            tip_a: Tween::new(0.0),
            light: LIGHT,
            light_wait: 0.0,
            close_in: -1.0,
            icons: HashMap::new(),
            ask_icons: Vec::new(),
            pic: None,
            pic_id: 0,
            luma: 0.3,
            kept: None,
            glass: None,
            ask_glass: false,
            content: None,
            launch: None,
            dialog: false,
            changed: false,
            watch: None,
            press_outside: None,
            dirty: true,
        };
        d.place();
        d.rebuild();
        d.tint.set(d.tint_target());
        d.retarget(0.62, 0.72);
        d
    }

    // ------------------------------------------------------------------ settings

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn opts(&self) -> &Opts {
        &self.opts
    }

    pub fn look(&self) -> DrawerLook {
        match self.pill {
            Some(p) if self.opts.sync => p,
            _ => DrawerLook { base: None, accent: [0xF2; 3], ..self.opts.own },
        }
    }

    fn glass_on(&self) -> bool {
        self.look().glass && self.transparency
    }

    fn change_look(&mut self, change: impl FnOnce(&mut Drawer)) {
        let (old, was_on) = (self.look(), self.glass_on());
        change(self);
        let (new, on) = (self.look(), self.glass_on());
        if old == new && was_on == on {
            return;
        }
        if old.refract != new.refract {
            self.glass = None;
            self.kept = None;
        }
        if !on {
            self.bd.go(0.0, 0.16, Ease::Linear);
        } else if self.expanded {
            if self.pic.is_none() {
                self.ask_glass = true;
            } else {
                self.bd.go(1.0, 0.26, Ease::Linear);
            }
        }
        self.retint(if was_on == on && old.alpha == new.alpha { 0.09 } else { 0.26 });
        self.rewash();
        self.content = None;
        self.dirty = true;
    }

    /// The look of the pill as it is now.
    pub fn set_pill(&mut self, look: DrawerLook) {
        self.change_look(|d| d.pill = Some(look));
    }

    pub fn toggle_sync(&mut self) {
        self.change_look(|d| d.opts.sync = !d.opts.sync);
    }

    /// The switches of Windows: "transparency effects" off = a dense panel, "animations" off = no springing.
    pub fn set_system(&mut self, transparency: bool, animations: bool) {
        self.change_look(|d| {
            d.transparency = transparency;
            d.reduce = !animations;
        });
    }

    pub fn toggle_auto_close(&mut self) {
        self.opts.auto_close = !self.opts.auto_close;
    }

    /// Up (below 0) or down, as a part of the height of the work area.
    pub fn move_by(&mut self, d: f32) {
        self.opts.pos_y = (self.opts.pos_y + d).clamp(0.08, 0.92);
        self.place();
        self.dirty = true;
    }

    pub fn set_screen(&mut self, s: f32, work: (i32, i32, i32, i32)) {
        if s == self.s && work == self.work {
            return;
        }
        if s != self.s {
            for t in &mut self.tiles {
                t.base = None;
            }
            (self.content, self.glass, self.kept) = (None, None, None);
        }
        (self.s, self.work) = (s, work);
        self.place();
        self.ask_glass = self.expanded;
        self.dirty = true;
    }

    fn place(&mut self) {
        let s = self.s;
        let (x, y, w, h) = self.work;
        self.win_h = WIN_H.min(h as f32 / s);
        self.ox = x + w - (WIN_W * s).round() as i32;
        let mid = y as f32 + self.opts.pos_y * h as f32;
        let top = (mid - self.win_h * s / 2.0).min((y + h) as f32 - self.win_h * s).max(y as f32);
        self.oy = top.round() as i32;
        self.cy = (mid - self.oy as f32) / s;
    }

    /// A point of the screen on the handle (for the platform: is something over it?).
    pub fn top_point(&self) -> (i32, i32) {
        let (l, t, w, h, _) = self.shape();
        ((self.ox as f32 + (l + w / 2.0) * self.s) as i32, (self.oy as f32 + (t + h / 2.0) * self.s) as i32)
    }

    // ------------------------------------------------------------------ shortcuts

    /// The layout and the tiles for the shortcuts there are now.
    fn rebuild(&mut self) {
        let total = self.items.len() + 1;
        self.cols = total.div_ceil(ROWS).clamp(1, COLS);
        self.rows = total.div_ceil(self.cols);
        self.pw = 2.0 * PAD + self.cols as f32 * TILE + (self.cols - 1) as f32 * GAP;
        self.ph = 2.0 * PAD + self.rows as f32 * TILE + (self.rows - 1) as f32 * GAP;
        self.tiles = (0..total).map(|_| Tile::new()).collect();
        self.content = None;
        for it in &self.items {
            if !is_url(&it.path) && !self.icons.contains_key(&it.path) {
                self.icons.insert(it.path.clone(), Icon::Asked);
                self.ask_icons.push(it.path.clone());
            }
        }
    }

    fn items_changed(&mut self) {
        self.changed = true;
        self.hot = None;
        self.press = None;
        self.tip_a.go(0.0, 0.11, Ease::Linear);
        self.rebuild();
        self.edit &= !self.items.is_empty();
        if self.expanded {
            self.ask_glass = self.glass_on();
            self.retarget(0.40, 0.82);
            self.show_tiles(0.0);
        }
        self.dirty = true;
    }

    /// Puts programs, files, folders and links in; `exists` says which files are there. Gives how many went in.
    pub fn add(&mut self, paths: &[String], exists: impl Fn(&str) -> bool) -> usize {
        let mut added = 0;
        for raw in paths {
            let p = raw.trim().trim_matches('"').trim();
            if self.items.len() >= MAX_ITEMS {
                break;
            }
            if p.is_empty() || (!is_url(p) && !exists(p)) {
                continue;
            }
            let low = p.to_lowercase();
            if self.items.iter().any(|i| i.path.to_lowercase() == low) {
                continue;
            }
            self.items.push(Item { name: item_name(p), path: p.to_string() });
            added += 1;
        }
        if added > 0 {
            self.items_changed();
        }
        added
    }

    fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
            self.items_changed();
        }
    }

    // ------------------------------------------------------------------ what the platform is asked for

    pub fn take_icon_requests(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ask_icons)
    }

    pub fn set_icon(&mut self, path: &str, pic: Option<FilePic>) {
        let icon = pic.and_then(|p| Pixmap::from_vec(p.rgba, IntSize::from_wh(p.w, p.h)?)).map_or(Icon::Missing, Icon::Pic);
        self.icons.insert(path.to_string(), icon);
        for (it, t) in self.items.iter().zip(&mut self.tiles) {
            if it.path == path {
                t.base = None;
            }
        }
        self.content = None;
        self.dirty = true;
    }

    /// The shortcut that was clicked: its place and its path.
    pub fn take_launch(&mut self) -> Option<(usize, String)> {
        self.launch.take()
    }

    /// What Windows said about a launch: a drawer set to close does so, a failed one shakes its tile.
    pub fn launched(&mut self, i: usize, ok: bool) {
        if ok {
            if self.opts.auto_close && self.expanded {
                self.close_in = 0.14;
            }
        } else if let Some(t) = self.tiles.get_mut(i) {
            t.shake = 0.0;
        }
        self.dirty = true;
    }

    /// "+" was clicked: the platform shows its file dialog.
    pub fn take_dialog(&mut self) -> bool {
        std::mem::take(&mut self.dialog)
    }

    /// While a file dialog is up nothing closes the drawer.
    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
        self.watch = None;
    }

    /// The text of the list of shortcuts, when it changed.
    pub fn take_changed(&mut self) -> Option<String> {
        std::mem::take(&mut self.changed).then(|| items_text(&self.items))
    }

    // ------------------------------------------------------------------ glass

    /// Where the screen has to be watched: the open drawer and what its edge pulls in. `None` = nowhere.
    pub fn live_area(&self) -> Option<(i32, i32, i32, i32)> {
        if !self.is_open() || !self.glass_on() {
            return None;
        }
        let a = self.panel_area();
        let m = liveglass::reach(a.h.min(48.0 * self.s), self.s).ceil();
        let (sx, sy, sw, sh) = self.work;
        let x0 = ((a.x - m).floor() as i32).max(sx);
        let y0 = ((a.y - m).floor() as i32).max(sy);
        let x1 = ((a.x + a.w + m).ceil() as i32).min(sx + sw);
        let y1 = ((a.y + a.h + m).ceil() as i32).min(sy + sh);
        (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
    }

    /// A picture of `live_area` is wanted at once.
    pub fn take_glass_request(&mut self) -> Option<(i32, i32, i32, i32)> {
        if !std::mem::take(&mut self.ask_glass) {
            return None;
        }
        self.live_area()
    }

    /// The open drawer on the screen.
    fn panel_area(&self) -> Area {
        let s = self.s;
        let (x, y) = (WIN_W - EDGE - self.pw, self.panel_top(self.ph));
        Area { x: self.ox as f32 + x * s, y: self.oy as f32 + y * s, w: self.pw * s, h: self.ph * s, r: self.pw.min(self.ph).min(48.0) * s / 2.0 }
    }

    /// A new picture of the screen under the drawer (the drawer itself is not in it).
    pub fn provide_live(&mut self, pic: LivePic) {
        if !self.is_open() || !self.glass_on() {
            return;
        }
        let first = self.pic.is_none();
        let mut lighter = false;
        if let Some(l) = pic.luma(&self.panel_area()) {
            // small changes are not worth moving the tint
            if first || (l - self.luma).abs() > 0.035 {
                self.luma = l;
                lighter = true;
            }
        }
        self.pic = Some(pic);
        self.pic_id = self.pic_id.wrapping_add(1);
        if self.waiting {
            self.begin_open();
        } else if first {
            self.bd.go(1.0, 0.26, Ease::Linear);
            self.retint(0.2);
        } else if lighter {
            self.retint(0.18);
        }
        self.dirty = true;
    }

    /// There is no picture to be had: it opens without glass.
    pub fn glass_failed(&mut self) {
        if self.waiting {
            self.pic = None;
            self.begin_open();
        }
    }

    fn ensure_glass(&mut self, a: Area) {
        let refract = self.look().refract;
        let Some(pic) = &self.pic else { return };
        let q = |v: f32| (v * 4.0).round() as i32;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.pic_id, refract, self.s.to_bits(), q(a.x), q(a.y), q(a.w), q(a.h), q(a.r)).hash(&mut h);
        let key = h.finish();
        if matches!(&self.glass, Some((k, _)) if *k == key) || (self.glass.is_some() && !pic.covers(&a)) {
            return;
        }
        if let Some(g) = liveglass::make_shaped(pic, self.pic_id, &mut self.kept, &a, self.s, refract, BEVEL * self.s) {
            self.glass = Some((key, g));
        }
    }

    // ------------------------------------------------------------------ colour

    fn tint_target(&self) -> [f32; 4] {
        let l = self.look();
        let (m, mut k) = match l.base {
            Some(t) => (t, 0.30),
            // no theme and no cover: the accent, the more colourful it is the stronger
            None => {
                let c = l.accent;
                let sat = (c.iter().max().copied().unwrap_or(0) - c.iter().min().copied().unwrap_or(0)) as f32 / 255.0;
                (c, 0.03 + 0.24 * sat)
            }
        };
        let on = self.glass_on();
        if !on {
            k *= 0.6;
        }
        let a = if !on {
            255.0
        } else if self.expanded && self.pic.is_some() {
            let al = (250.0 - 1.5 * l.alpha as f32).round().clamp(80.0, 246.0);
            if l.refract > 0 {
                (al * (0.50 + 0.42 * self.luma)).clamp(70.0, 236.0).round()
            } else {
                al
            }
        } else {
            234.0
        };
        let c = |base: f32, v: u8| (base + v as f32 * k).min(255.0).round();
        [c(11.0, m[0]), c(11.0, m[1]), c(15.0, m[2]), a]
    }

    fn retint(&mut self, dur: f32) {
        let to = self.tint_target();
        self.tint.go(to, dur, Ease::CubicOut);
    }

    /// Two soft glows in the colour of the theme or of the song: the handle shines with them as well.
    fn rewash(&mut self) {
        match self.look().base {
            Some(t) if self.glass_on() => {
                self.wash_rgb = [t[0] as f32, t[1] as f32, t[2] as f32];
                self.wash.go(if self.expanded { 0.72 } else { 0.6 }, 0.42, Ease::Linear);
            }
            _ => self.wash.go(0.0, 0.30, Ease::Linear),
        }
    }

    // ------------------------------------------------------------------ open and close

    pub fn is_open(&self) -> bool {
        self.expanded || self.waiting
    }

    pub fn hide_full(&self) -> bool {
        self.look().hide_full
    }

    fn retarget(&mut self, mut response: f32, mut damping: f32) {
        let (w, h, r) = if self.expanded {
            (self.pw, self.ph, self.pw.min(self.ph).min(48.0) / 2.0)
        } else {
            let (mut w, mut h) = HANDLE;
            if self.pressed {
                (w, h) = (w - 2.0, h - 6.0);
            } else if self.hover {
                (w, h) = (w + 4.0, h + 14.0);
            }
            (w, h, w / 2.0)
        };
        if self.reduce {
            (response, damping) = (0.18, 1.0);
        }
        for (sp, to) in [(&mut self.w, w), (&mut self.h, h), (&mut self.r, r)] {
            sp.tune(response, damping);
            sp.set_target(to);
        }
    }

    pub fn toggle(&mut self) {
        if self.is_open() {
            self.collapse();
        } else {
            self.expand();
        }
    }

    pub fn expand(&mut self) {
        if self.is_open() {
            return;
        }
        (self.hover, self.pressed) = (false, false);
        (self.watch, self.press_outside) = (None, None);
        if self.glass_on() {
            self.waiting = true;
            self.ask_glass = true;
            self.dirty = true;
        } else {
            self.begin_open();
        }
    }

    fn begin_open(&mut self) {
        self.waiting = false;
        self.expanded = true;
        self.edit = false;
        self.body.set(1.0);
        self.bd.set(0.0);
        if self.pic.is_some() {
            self.bd.go(1.0, 0.32, Ease::Linear);
        }
        self.retint(0.32);
        self.rewash();
        self.retarget(0.46, 0.80);
        if !self.reduce {
            self.sweep_x.set(-140.0);
            self.sweep_x.go(130.0, 0.64, Ease::CubicOut);
            self.sweep_a.set(1.0);
            self.sweep_a.go_after(0.0, 0.48, 0.16, Ease::Linear);
        }
        self.show_tiles(0.09);
        self.dirty = true;
    }

    /// The tiles come one after another.
    fn show_tiles(&mut self, after: f32) {
        let (reduce, edit, n) = (self.reduce, self.edit, self.items.len());
        for (i, t) in self.tiles.iter_mut().enumerate() {
            let delay = after + if reduce { 0.0 } else { (20 + 28 * i) as f32 / 1000.0 };
            t.hov.set(0.0);
            t.badge.set(if edit && i < n { 1.0 } else { 0.0 });
            t.op.set(0.0);
            t.op.go_after(1.0, 0.23, delay, Ease::CubicOut);
            t.sc.set(0.8);
            t.sc.go_after(1.0, 0.30, delay, Ease::CubicOut);
            t.dx.set(14.0);
            t.dx.go_after(0.0, 0.32, delay, Ease::CubicOut);
        }
        self.content = None;
    }

    pub fn collapse(&mut self) {
        if self.waiting {
            self.waiting = false;
            self.ask_glass = false;
            return;
        }
        if !self.expanded {
            return;
        }
        self.expanded = false;
        self.edit = false;
        self.hot = None;
        self.press = None;
        self.close_in = -1.0;
        self.tip_a.go(0.0, 0.11, Ease::Linear);
        for t in &mut self.tiles {
            t.hov.go(0.0, 0.2, Ease::Linear);
            t.badge.go(0.0, 0.17, Ease::Linear);
        }
        self.body.go(0.0, 0.11, Ease::Linear);
        self.bd.go(0.0, 0.22, Ease::Linear);
        self.light = LIGHT;
        self.retint(0.28);
        self.rewash();
        self.retarget(0.40, 0.84);
        self.dirty = true;
    }

    // ------------------------------------------------------------------ geometry

    /// The drawer as it is now: left, top, width, height, corner radius (DIP in the window).
    fn shape(&self) -> (f32, f32, f32, f32, f32) {
        let w = self.w.x.max(3.0);
        let h = self.h.x.max(3.0);
        let r = self.r.x.min(w.min(h) / 2.0).max(1.0);
        (WIN_W - EDGE - w, self.panel_top(h), w, h, r)
    }

    fn panel_top(&self, h: f32) -> f32 {
        (self.cy - h / 2.0).min(self.win_h - 6.0 - h).max(6.0)
    }

    fn local(&self, sx: i32, sy: i32) -> (f32, f32) {
        ((sx - self.ox) as f32 / self.s, (sy - self.oy) as f32 / self.s)
    }

    fn in_zone(&self, x: f32, y: f32) -> bool {
        x >= WIN_W - 26.0 && x <= WIN_W && y >= self.cy - 50.0 && y < self.cy + 50.0
    }

    /// Is the point on the drawer (with a margin)? While it opens, the place it opens to counts as well.
    fn in_drawer(&self, x: f32, y: f32, m: f32) -> bool {
        let inside = |l: f32, t: f32, w: f32, h: f32| x >= l - m && x <= l + w + m && y >= t - m && y <= t + h + m;
        let (l, t, w, h, _) = self.shape();
        inside(l, t, w, h) || (self.expanded && inside(WIN_W - EDGE - self.pw, self.panel_top(self.ph), self.pw, self.ph))
    }

    /// The corner of the contents: at the right edge, in the middle of the drawer.
    fn content_at(&self) -> (f32, f32) {
        let (_, t, _, h, _) = self.shape();
        (WIN_W - EDGE - self.pw, t + h / 2.0 - self.ph / 2.0)
    }

    /// The corner of a tile in the contents: columns are filled one after another.
    fn cell(&self, i: usize) -> (f32, f32) {
        let (c, r) = (i / self.rows, i % self.rows);
        (PAD + c as f32 * (TILE + GAP), PAD + r as f32 * (TILE + GAP))
    }

    fn tile_pos(&self, i: usize) -> (f32, f32) {
        let ((x, y), (cx, cy)) = (self.content_at(), self.cell(i));
        (x + cx, y + cy)
    }

    fn tile_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.expanded || !self.in_drawer(x, y, 0.0) {
            return None;
        }
        (0..self.tiles.len()).find(|&i| {
            let (tx, ty) = self.tile_pos(i);
            x >= tx && x < tx + TILE && y >= ty && y < ty + TILE
        })
    }

    /// The red cross under the point (it sticks out of its tile).
    fn badge_under(&self, x: f32, y: f32) -> Option<usize> {
        if !self.edit || !self.expanded {
            return None;
        }
        (0..self.items.len()).find(|&i| {
            let (tx, ty) = self.tile_pos(i);
            (x - tx - 38.0).hypot(y - ty - 6.0) <= 9.0
        })
    }

    // ------------------------------------------------------------------ mouse and keyboard

    fn set_hover(&mut self, on: bool) {
        if on == self.hover {
            return;
        }
        self.hover = on;
        self.pressed &= on;
        let (response, damping) = if on { (0.28, 0.78) } else { (0.30, 0.80) };
        self.retarget(response, damping);
        self.dirty = true;
    }

    fn set_hot(&mut self, hot: Option<usize>) {
        if hot == self.hot {
            return;
        }
        if let Some(t) = self.hot.and_then(|i| self.tiles.get_mut(i)) {
            t.hov.go(0.0, 0.28, Ease::Linear);
            t.sc.go(1.0, 0.17, Ease::CubicOut);
        }
        self.hot = hot;
        match hot {
            Some(i) => {
                if let Some(t) = self.tiles.get_mut(i) {
                    t.hov.go(0.14, 0.15, Ease::Linear);
                    if !self.reduce {
                        t.sc.go(1.08, 0.17, Ease::CubicOut);
                    }
                }
                let (x, y) = self.tile_pos(i);
                let name = self.items.get(i).map_or("Добавить", |it| it.name.as_str());
                let max = (x - 44.0).clamp(60.0, 200.0);
                let text = self.fonts.fit(name, 11.5 * self.s, true, max * self.s);
                self.tip = Some(Tip { text, right: x - 10.0, mid: y + TILE / 2.0 });
                self.tip_a.go(1.0, 0.13, Ease::Linear);
            }
            None => self.tip_a.go(0.0, 0.11, Ease::Linear),
        }
        self.dirty = true;
    }

    pub fn pointer_move(&mut self, sx: i32, sy: i32) {
        let (x, y) = self.local(sx, sy);
        if !self.expanded {
            self.set_hover(!self.waiting && self.in_zone(x, y));
            return;
        }
        let hot = self.tile_at(x, y);
        self.set_hot(hot);
        // the light on the rim follows the mouse
        if self.glass_on() && self.light_wait <= 0.0 {
            self.light_wait = 0.045;
            let (l, t, w, h, _) = self.shape();
            let dx = ((x - l - w / 2.0) / (w / 2.0).max(1.0)).clamp(-1.0, 1.0);
            let dy = ((y - t - h / 2.0) / (h / 2.0).max(1.0)).clamp(-1.0, 1.0);
            self.light.0 += (-0.22 + 0.9 * dx - self.light.0) * 0.55;
            self.light.1 += (-0.33 + 0.9 * dy - self.light.1) * 0.55;
            self.dirty = true;
        }
    }

    pub fn pointer_leave(&mut self) {
        if self.expanded {
            self.set_hot(None);
            self.light = LIGHT;
            self.dirty = true;
        } else {
            self.set_hover(false);
        }
    }

    pub fn pointer_down(&mut self, sx: i32, sy: i32) {
        let (x, y) = self.local(sx, sy);
        if !self.expanded {
            if !self.waiting && self.in_zone(x, y) {
                (self.hover, self.pressed) = (true, true);
                self.retarget(0.16, 0.90);
                self.dirty = true;
            }
            return;
        }
        if let Some(i) = self.badge_under(x, y) {
            self.press = Some(Press::Badge(i));
        } else if let Some(i) = self.tile_at(x, y) {
            self.press = Some(Press::Tile(i));
            self.set_hot(Some(i));
            let reduce = self.reduce;
            if let Some(t) = self.tiles.get_mut(i) {
                t.hov.go(0.26, 0.07, Ease::Linear);
                if !reduce {
                    t.sc.go(0.94, 0.08, Ease::CubicOut);
                }
            }
            self.dirty = true;
        }
    }

    pub fn pointer_up(&mut self, sx: i32, sy: i32) {
        let (x, y) = self.local(sx, sy);
        if !self.expanded {
            let go = self.pressed && self.in_zone(x, y);
            self.pressed = false;
            if go {
                self.expand();
            } else {
                self.retarget(0.30, 0.80);
            }
            return;
        }
        match self.press.take() {
            Some(Press::Badge(i)) => {
                if self.badge_under(x, y) == Some(i) {
                    self.remove(i);
                }
            }
            Some(Press::Tile(i)) => {
                let over = self.tile_at(x, y) == Some(i);
                let reduce = self.reduce;
                if let Some(t) = self.tiles.get_mut(i) {
                    t.hov.go(if over { 0.14 } else { 0.0 }, 0.2, Ease::Linear);
                    t.sc.go(if over && !reduce { 1.08 } else { 1.0 }, 0.2, Ease::CubicOut);
                }
                self.dirty = true;
                if !over {
                } else if i == self.items.len() {
                    self.dialog = true;
                } else if !self.edit {
                    self.launch = self.items.get(i).map(|it| (i, it.path.clone()));
                }
            }
            None => {}
        }
    }

    /// Is there something to click under the point (for the shape of the pointer)?
    pub fn pointing(&self, sx: i32, sy: i32) -> bool {
        let (x, y) = self.local(sx, sy);
        if self.expanded {
            self.tile_at(x, y).is_some() || self.badge_under(x, y).is_some()
        } else {
            self.in_zone(x, y)
        }
    }

    /// The right button switches the red crosses on and off.
    pub fn pointer_menu(&mut self, sx: i32, sy: i32) {
        let (x, y) = self.local(sx, sy);
        if !self.expanded || !self.in_drawer(x, y, 0.0) {
            return;
        }
        self.edit = !self.edit && !self.items.is_empty();
        let v = if self.edit { 1.0 } else { 0.0 };
        let n = self.items.len();
        for t in self.tiles.iter_mut().take(n) {
            t.badge.go(v, 0.17, Ease::Linear);
        }
        self.dirty = true;
    }

    /// Something that can be put in is dragged over the window: a closed drawer opens.
    pub fn drag_over(&mut self) {
        self.expand();
    }

    /// The main mouse button and Esc as they are now, wherever the mouse is (screen pixels): a click outside the open
    /// drawer closes it, and so does Esc. `tapped` = the button went down and up between two looks.
    pub fn watch_input(&mut self, down: bool, tapped: bool, esc: bool, sx: i32, sy: i32) -> bool {
        if !self.is_open() || self.busy {
            self.watch = None;
            return false;
        }
        // the first look: what is held now is not a click
        let Some((was_down, was_esc)) = self.watch.replace((down, esc)) else { return false };
        let (x, y) = self.local(sx, sy);
        let outside = !self.in_drawer(x, y, 4.0);
        if down && !was_down {
            self.press_outside = outside.then_some((sx, sy));
        }
        let mut close = false;
        if !down && (was_down || tapped) {
            let from = if was_down { self.press_outside.take() } else { Some((sx, sy)) };
            // a drag (a file on its way in, a window that is moved) is not a click
            let still = 8.0 * self.s;
            close = outside && from.is_some_and(|(a, b)| ((sx - a).abs() as f32) <= still && ((sy - b).abs() as f32) <= still);
        }
        close |= esc && !was_esc && !down;
        if close {
            self.collapse();
        }
        close
    }

    // ------------------------------------------------------------------ frames

    /// Moves the animations on by `dt` seconds; true = there is something new to show.
    pub fn tick(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.05);
        let mut moving = false;
        if !self.springs_settled() {
            for sp in [&mut self.w, &mut self.h, &mut self.r] {
                sp.step(dt);
            }
            if self.springs_settled() {
                for sp in [&mut self.w, &mut self.h, &mut self.r] {
                    sp.finish();
                }
            }
            moving = true;
        }
        for t in [&mut self.wash, &mut self.bd, &mut self.body, &mut self.sweep_x, &mut self.sweep_a, &mut self.tip_a] {
            // (the last step of a tween changes it as well)
            moving |= t.active();
            t.step(dt);
        }
        if self.tint.active() {
            self.tint.step(dt);
            moving = true;
        }
        self.light_wait -= dt;
        let mut tiles = false;
        for t in &mut self.tiles {
            tiles |= t.step(dt);
        }
        if tiles {
            self.content = None;
            moving = true;
        }
        if self.close_in >= 0.0 {
            self.close_in -= dt;
            if self.close_in < 0.0 {
                self.collapse();
            }
            moving = true;
        }
        if !self.is_open() && !self.bd.active() && self.bd.v <= 0.0 && self.pic.is_some() {
            (self.pic, self.glass, self.kept) = (None, None, None);
        }
        std::mem::take(&mut self.dirty) || moving
    }

    fn springs_settled(&self) -> bool {
        self.w.settled() && self.h.settled() && self.r.settled()
    }

    /// How soon the next `tick` is wanted (ms); `None` = nothing moves.
    pub fn next_tick_ms(&self) -> Option<u32> {
        let tweens = [&self.wash, &self.bd, &self.body, &self.sweep_x, &self.sweep_a, &self.tip_a].iter().any(|t| t.active());
        let busy = self.dirty || !self.springs_settled() || tweens || self.tint.active() || self.close_in >= 0.0 || self.tiles.iter().any(Tile::active);
        busy.then_some(7)
    }

    fn draw_tile(&mut self, i: usize) -> Option<Pixmap> {
        let s = self.s;
        let size = TILE * s;
        let c = size / 2.0;
        let mut pm = Pixmap::new(size.ceil() as u32, size.ceil() as u32)?;
        if let Some(p) = rrect(0.0, 0.0, size, size, 15.0 * s) {
            fill(&mut pm, &p, [255, 255, 255, 0x14], None);
        }
        if let Some(p) = rrect(0.5 * s, 0.5 * s, size - s, size - s, 14.5 * s) {
            stroke(&mut pm, &p, [255, 255, 255, 0x1C], s, false, None);
        }
        let Some(item) = self.items.get(i) else {
            let k = 6.4 * s;
            let mut pb = PathBuilder::new();
            pb.move_to(c - k, c);
            pb.line_to(c + k, c);
            pb.move_to(c, c - k);
            pb.line_to(c, c + k);
            if let Some(p) = pb.finish() {
                stroke(&mut pm, &p, [255, 255, 255, 0xBF], 1.8 * s, true, None);
            }
            return Some(pm);
        };
        match self.icons.get(&item.path) {
            Some(Icon::Pic(pic)) => {
                let to = (28.0 * s).round().max(1.0) as u32;
                if let Some(p) = resized(pic, to) {
                    let at = ((size - to as f32) / 2.0).round() as i32;
                    pm.draw_pixmap(at, at, p.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
                }
            }
            Some(Icon::Asked) => {}
            _ => {
                let k = item.name.encode_utf16().map(|u| u as usize).sum::<usize>() % LETTERS.len();
                let [r, g, b] = LETTERS[k];
                if let Some(p) = rrect(c - 14.0 * s, c - 14.0 * s, 28.0 * s, 28.0 * s, 9.0 * s) {
                    fill(&mut pm, &p, [r, g, b, 255], None);
                }
                let letter = item.name.chars().next().map(|ch| ch.to_uppercase().to_string()).unwrap_or_default();
                self.fonts.draw_center(&mut pm, &letter, c, c + 5.3 * s, 15.0 * s, [255; 4], true);
            }
        }
        Some(pm)
    }

    fn draw_content(&mut self) -> Option<Pixmap> {
        let s = self.s;
        let mut out = Pixmap::new((self.pw * s).ceil() as u32, (self.ph * s).ceil() as u32)?;
        let accent = self.look().accent;
        for i in 0..self.tiles.len() {
            if self.tiles[i].base.is_none() {
                self.tiles[i].base = self.draw_tile(i);
            }
            let (cx, cy) = self.cell(i);
            let t = &self.tiles[i];
            let op = t.op.v.clamp(0.0, 1.0);
            let Some(base) = t.base.as_ref().filter(|_| op > 0.004) else { continue };
            let sc = t.sc.v;
            let half = TILE * s / 2.0 * sc;
            let left = (cx + TILE / 2.0 + t.dx.v + t.shake_x()) * s - half;
            let top = (cy + TILE / 2.0) * s - half;
            let paint = PixmapPaint { opacity: op, quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
            out.draw_pixmap(0, 0, base.as_ref(), &paint, Transform::from_row(sc, 0.0, 0.0, sc, left, top), None);
            if t.hov.v > 0.004 {
                if let Some(p) = rrect(left, top, 2.0 * half, 2.0 * half, 15.0 * s * sc) {
                    fill(&mut out, &p, [accent[0], accent[1], accent[2], (255.0 * t.hov.v * op).round() as u8], None);
                }
            }
            let b = t.badge.v * op;
            if b > 0.004 && i < self.items.len() {
                let a = (255.0 * b).round() as u8;
                let u = s * sc;
                let (bx, by) = (left + 38.0 * u, top + 6.0 * u);
                circle(&mut out, bx, by, 8.0 * u, [255, 255, 255, a]);
                circle(&mut out, bx, by, 7.0 * u, [0xFF, 0x45, 0x3A, a]);
                let k = 3.0 * u;
                let mut pb = PathBuilder::new();
                pb.move_to(bx - k, by - k);
                pb.line_to(bx + k, by + k);
                pb.move_to(bx + k, by - k);
                pb.line_to(bx - k, by + k);
                if let Some(p) = pb.finish() {
                    stroke(&mut out, &p, [255, 255, 255, a], 1.5 * u, true, None);
                }
            }
        }
        Some(out)
    }

    /// The name next to the tile under the mouse: x, y, width, height (window pixels).
    fn tip_box(&mut self) -> Option<(f32, f32, f32, f32)> {
        let s = self.s;
        let t = self.tip.as_ref().filter(|_| self.tip_a.v > 0.004)?;
        let w = self.fonts.measure(&t.text, 11.5 * s, true) + 24.0 * s;
        let h = 28.0 * s;
        let y = (t.mid * s - h / 2.0).min(self.win_h * s - h - 4.0 * s).max(4.0 * s);
        Some((t.right * s - w, y, w, h))
    }

    pub fn render(&mut self) -> Frame {
        let s = self.s;
        let (l, t, w, h, r) = self.shape();
        let shape = Shape { x: l * s, y: t * s, w: w * s, h: h * s, r: r * s };
        // only the part of the window that shows something
        let m = 30.0 * s;
        let mut area = [shape.x - m, shape.y - m, shape.x + shape.w + m, shape.y + shape.h + m];
        let zone = (!self.expanded).then(|| [(WIN_W - 26.0) * s, (self.cy - 50.0) * s, WIN_W * s, (self.cy + 50.0) * s]);
        let tip = self.tip_box();
        for b in [zone, tip.map(|(x, y, w, h)| [x, y, x + w, y + h])].into_iter().flatten() {
            area = [area[0].min(b[0]), area[1].min(b[1]), area[2].max(b[2]), area[3].max(b[3])];
        }
        let (x0, y0) = (area[0].floor().max(0.0), area[1].floor().max(0.0));
        let (x1, y1) = (area[2].ceil().min((WIN_W * s).ceil()), area[3].ceil().min((self.win_h * s).ceil()));
        let (fw, fh) = ((x1 - x0).max(1.0) as u32, (y1 - y0).max(1.0) as u32);
        let Some(mut out) = Pixmap::new(fw, fh) else {
            return Frame { x: self.ox, y: self.oy, w: 1, h: 1, bgra: vec![0; 4] };
        };
        let sh = Shape { x: shape.x - x0, y: shape.y - y0, ..shape };
        compose::shadow_with(&mut out, sh, s, (-4.95 * s, 4.95 * s), 0.40);

        let body = self.body.v;
        if body > 0.004 && self.content.is_none() {
            self.content = self.draw_content();
        }
        let on = self.glass_on();
        let bd = if on { self.bd.v } else { 0.0 };
        if bd > 0.004 {
            self.ensure_glass(Area { x: self.ox as f32 + shape.x, y: self.oy as f32 + shape.y, w: shape.w, h: shape.h, r: shape.r });
        }
        let (cx, cy) = self.content_at();
        let glass = self.glass.as_ref().filter(|_| bd > 0.004).map(|(_, g)| GlassRef { pix: &g.pix, left: g.left - self.ox - x0 as i32, top: g.top - self.oy - y0 as i32, opacity: bd });
        let layers: Vec<LayerRef> = self.content.iter().filter(|_| body > 0.004).map(|pix| LayerRef { pix, left: (cx * s - x0).round() as i32, top: cy * s - y0, alpha: body }).collect();
        let mat = Material { glass, tint: self.tint.value(), wash: (self.wash.v > 0.004).then_some((self.wash_rgb, self.wash.v)), shine: if on { 1.0 } else { 0.5 } };
        let color = self.look().accent;
        let sweep = (self.sweep_a.v > 0.004).then(|| Sweep { x: self.sweep_x.v, alpha: self.sweep_a.v, width: 54.0, peak: 80.0 / 255.0, color });
        compose::compose(&mut out, sh, &mat, &layers, sweep, s);
        compose::rim(&mut out, sh, self.light, s, on);

        // the hit zone of the handle: invisible, but a window lets clicks through where it shows nothing at all
        if let Some(z) = zone {
            let (a, b) = ((z[0] - x0).max(0.0) as u32, (z[1] - y0).max(0.0) as u32);
            let (c, d) = (((z[2] - x0).max(0.0) as u32).min(fw), ((z[3] - y0).max(0.0) as u32).min(fh));
            let data = out.data_mut();
            for y in b..d {
                for x in a..c {
                    let alpha = &mut data[((y * fw + x) * 4 + 3) as usize];
                    *alpha = (*alpha).max(1);
                }
            }
        }

        if let (Some((x, y, w, h)), Some(tip)) = (tip, &self.tip) {
            let a = self.tip_a.v.clamp(0.0, 1.0);
            let (x, y) = (x - x0, y - y0);
            // (the frame is BGRA: the colours go in blue first)
            if let Some(p) = rrect(x + 0.5 * s, y + 0.5 * s, w - s, h - s, 11.0 * s) {
                fill(&mut out, &p, [0x22, 0x1C, 0x1C, (238.0 * a) as u8], None);
                stroke(&mut out, &p, [255, 255, 255, (46.0 * a) as u8], s, false, None);
            }
            self.fonts.draw(&mut out, &tip.text, x + 12.0 * s, y + h / 2.0 + 4.0 * s, 11.5 * s, [255, 255, 255, (255.0 * a) as u8], true);
        }
        Frame { x: self.ox + x0 as i32, y: self.oy + y0 as i32, w: fw, h: fh, bgra: out.take() }
    }
}

/// The picture made `to` x `to` pixels (an icon is square).
fn resized(p: &Pixmap, to: u32) -> Option<Pixmap> {
    if p.width() == to && p.height() == to {
        return Some(p.clone());
    }
    let img = image::RgbaImage::from_raw(p.width(), p.height(), p.data().to_vec())?;
    let out = image::imageops::resize(&img, to, to, image::imageops::FilterType::Triangle);
    Pixmap::from_vec(out.into_raw(), IntSize::from_wh(to, to)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: (i32, i32, i32, i32) = (0, 0, 1920, 1040);

    fn drawer(items: usize) -> Option<Drawer> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        let fonts = Fonts::from_data(vec![data.clone()], vec![data])?;
        let items = (0..items).map(|i| Item { name: format!("App {i}"), path: format!("C:\\apps\\app{i}.exe") }).collect();
        Some(Drawer::new(fonts, 1.0, WORK, items, Opts::default()))
    }

    fn run(d: &mut Drawer, seconds: f32) {
        for _ in 0..(seconds / 0.008) as usize {
            d.tick(0.008);
        }
    }

    /// A point of the screen on the middle of a tile.
    fn on_tile(d: &Drawer, i: usize) -> (i32, i32) {
        let (x, y) = d.tile_pos(i);
        (d.ox + (x + 22.0) as i32, d.oy + (y + 22.0) as i32)
    }

    fn open(d: &mut Drawer) {
        // the handle has to be a handle again
        run(d, 1.0);
        let (x, y) = d.top_point();
        d.pointer_move(x, y);
        d.pointer_down(x, y);
        d.pointer_up(x, y);
        d.glass_failed();
        run(d, 1.0);
    }

    fn click(d: &mut Drawer, at: (i32, i32)) {
        d.pointer_move(at.0, at.1);
        d.pointer_down(at.0, at.1);
        d.pointer_up(at.0, at.1);
    }

    #[test]
    fn names_of_shortcuts() {
        assert_eq!(item_name("https://www.YouTube.com/watch?v=1"), "youtube.com");
        assert_eq!(item_name("http://user@host.ru:8080/a"), "host.ru");
        assert_eq!(item_name("C:\\Games\\The Game.exe"), "The Game");
        assert_eq!(item_name("C:\\Users\\Me\\Documents\\"), "Documents");
        assert_eq!(item_name("C:\\.gitignore"), ".gitignore");
        assert!(is_url("HTTPS://a.b") && !is_url("https://") && !is_url("https://a b") && !is_url("C:\\http"));
    }

    #[test]
    fn columns_are_filled_one_after_another() {
        for (n, cols, rows, w, h) in [(0, 1, 1, 62.0, 62.0), (6, 1, 7, 62.0, 362.0), (7, 2, 4, 112.0, 212.0), (20, 3, 7, 162.0, 362.0)] {
            let Some(d) = drawer(n) else { return };
            assert_eq!((d.cols, d.rows, d.pw, d.ph), (cols, rows, w, h), "{n}");
        }
    }

    #[test]
    fn shortcuts_are_added_once_and_only_what_is_there() {
        let Some(mut d) = drawer(1) else { return };
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let n = d.add(&list(&["c:\\APPS\\app0.exe", "C:\\no\\file", "\"C:\\yes\\Tool.lnk\"", "https://ya.ru"]), |p| p.starts_with("C:\\yes") || p.starts_with("c:"));
        assert_eq!(n, 2);
        assert_eq!(d.items()[1].name, "Tool");
        assert_eq!(d.items()[2].name, "ya.ru");
        let text = d.take_changed().unwrap();
        assert_eq!(parse_items(&text), d.items());
        assert!(d.take_changed().is_none());
        let many: Vec<String> = (0..40).map(|i| format!("https://s{i}.ru")).collect();
        assert_eq!(d.add(&many, |_| false), MAX_ITEMS - 3);
    }

    #[test]
    fn a_click_opens_it_and_another_launches() {
        let Some(mut d) = drawer(3) else { return };
        run(&mut d, 1.0);
        let (x, y) = d.top_point();
        d.pointer_move(x, y);
        run(&mut d, 0.6);
        assert!((d.w.x - 13.0).abs() < 0.5, "the handle grows under the mouse");
        d.pointer_down(x, y);
        d.pointer_up(x, y);
        // with glass it waits for the picture of the screen
        assert!(d.is_open() && !d.expanded);
        let area = d.take_glass_request().unwrap();
        d.provide_live(LivePic { x: area.0, y: area.1, w: area.2 as usize, h: area.3 as usize, bgra: vec![128; (area.2 * area.3 * 4) as usize] });
        run(&mut d, 1.0);
        assert!(d.expanded && (d.h.x - 212.0).abs() < 1.0, "{}", d.h.x);
        let at = on_tile(&d, 1);
        click(&mut d, at);
        assert_eq!(d.take_launch(), Some((1, "C:\\apps\\app1.exe".to_string())));
        d.launched(1, false);
        assert!(d.tiles[1].active());
        run(&mut d, 0.5);
        assert!(d.is_open());
        d.launched(1, true);
        run(&mut d, 1.0);
        assert!(!d.is_open() && d.next_tick_ms().is_none() && d.pic.is_none());
    }

    #[test]
    fn a_click_outside_and_esc_close_it() {
        let Some(mut d) = drawer(3) else { return };
        open(&mut d);
        let at = on_tile(&d, 0);
        d.watch_input(false, false, false, at.0, at.1);
        d.watch_input(true, false, false, at.0, at.1);
        assert!(!d.watch_input(false, false, false, at.0, at.1));
        // a drag from outside is not a click
        d.watch_input(true, false, false, 500, 500);
        assert!(!d.watch_input(false, false, false, at.0 - 300, at.1));
        d.watch_input(true, false, false, 500, 500);
        assert!(d.watch_input(false, false, false, 500, 500));
        open(&mut d);
        d.set_busy(true);
        assert!(!d.watch_input(false, false, false, 1, 1) && !d.watch_input(false, false, true, 1, 1));
        d.set_busy(false);
        d.watch_input(false, false, false, 1, 1);
        assert!(d.watch_input(false, false, true, 1, 1));
    }

    #[test]
    fn the_right_button_shows_crosses_that_remove() {
        let Some(mut d) = drawer(3) else { return };
        open(&mut d);
        let at = on_tile(&d, 0);
        d.pointer_menu(at.0, at.1);
        run(&mut d, 0.3);
        let at = on_tile(&d, 1);
        click(&mut d, at);
        assert_eq!(d.take_launch(), None, "nothing starts while the crosses show");
        let (x, y) = d.tile_pos(1);
        let at = (d.ox + (x + 40.0) as i32, d.oy + (y + 3.0) as i32);
        click(&mut d, at);
        assert_eq!(d.items().len(), 2);
        assert_eq!(d.items()[1].name, "App 2");
        // "+" asks for the dialog
        run(&mut d, 1.0);
        let at = on_tile(&d, 2);
        click(&mut d, at);
        assert!(d.take_dialog());
    }

    #[test]
    fn the_colour_follows_the_pill() {
        let Some(mut d) = drawer(3) else { return };
        run(&mut d, 1.0);
        // its own: white accent, hardly any colour
        assert_eq!(d.tint.value(), [18.0, 18.0, 22.0, 234.0]);
        d.set_pill(DrawerLook { base: Some([200, 0, 100]), ..DrawerLook::default() });
        run(&mut d, 1.0);
        assert_eq!(d.tint.value(), [71.0, 11.0, 45.0, 234.0]);
        assert!((d.wash.v - 0.6).abs() < 1e-4);
        d.set_system(false, true);
        run(&mut d, 1.0);
        assert_eq!(d.tint.value()[3], 255.0);
        assert_eq!(d.wash.v, 0.0);
        d.toggle_sync();
        run(&mut d, 1.0);
        assert_eq!(d.look().base, None);
    }

    #[test]
    fn settings_and_the_old_drawer() {
        let o = Opts { pos_y: 0.3, auto_close: false, sync: false, own: DrawerLook { alpha: 10, glass: false, ..DrawerLook::default() } };
        let pairs = o.pairs();
        assert_eq!(Opts::load(|k| pairs.iter().find(|p| p.0 == k).map(|p| p.1.clone())), o);
        assert_eq!(Opts::load(|_| None), Opts::default());
        let (items, opts) = import_old("\u{feff}{\"items\":[{\"n\":\"Я\",\"p\":\"https://ya.ru\"},{\"n\":\"\",\"p\":\"C:\\\\a\\\\b.exe\"}],\"posY\":0.2,\"autoClose\":false,\"glassAlpha\":30}").unwrap();
        assert_eq!((items.len(), items[0].name.as_str(), items[1].name.as_str()), (2, "Я", "b"));
        assert_eq!((opts.pos_y, opts.auto_close, opts.own.alpha), (0.2, false, 30));
        assert!(import_old("not json").is_none());
        assert_eq!(first_items("C:\\Windows", |p| !p.ends_with("calc.exe")).len(), 2);
        let w = |s: &str| s.encode_utf16().collect::<Vec<_>>();
        assert_eq!(parse_multi_select(&w("C:\\d\0a.exe\0b.lnk\0\0\0")), ["C:\\d\\a.exe", "C:\\d\\b.lnk"]);
        assert_eq!(parse_multi_select(&w("C:\\d\\a.exe\0\0")), ["C:\\d\\a.exe"]);
    }

    #[test]
    fn frames_stay_at_the_right_edge() {
        let Some(mut d) = drawer(8) else { return };
        run(&mut d, 1.0);
        let f = d.render();
        assert!(f.x + f.w as i32 <= 1920 && f.w < 90 && f.h < 140, "{} {} {}", f.x, f.w, f.h);
        // the hit zone takes clicks
        let (x, y) = (1920 - 24 - f.x, 520 - 46 - f.y);
        assert!(f.bgra[((y as u32 * f.w + x as u32) * 4 + 3) as usize] >= 1);
        open(&mut d);
        let hover = on_tile(&d, 2);
        d.pointer_move(hover.0, hover.1);
        run(&mut d, 0.5);
        let f = d.render();
        assert!(f.w > 150 && f.h > 200 && f.x + f.w as i32 <= 1920, "{} {}", f.w, f.h);
    }
}
