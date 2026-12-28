//! The "Полка" tab: three buttons of the screen (a screenshot, a piece of the screen, a recording) and a shelf where files
//! wait. They are dropped onto the island from any window, opened with a click and dragged into any other window.
//!
//! Platform independent. The Windows layer takes the screenshot and sends the keys (`ShelfEvent::Screen`), keeps the list in
//! a file (`text` / `load`), opens files (`ShelfEvent::Open`), fetches the pictures of the files (`ShelfEvent::Pic`,
//! `set_pic`) and starts the drag out of the window (`ShelfEvent::DragOut`). The layout, the colours and the animations come
//! from the PowerShell island (`mShelf` of `Island.xaml`, `New-ShelfTile`, `Build-Shelf`, `Shelf-Add`).

use crate::draw::*;
use crate::svgpath;
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use crate::widgets::*;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path as FsPath;
use tiny_skia::*;

pub const W: f32 = 608.0;
pub const H: f32 = 436.0;
/// the drop zone swells a little while files are over it: the picture of the tab has this much room around it
pub const BLEED: f32 = 8.0;
/// the oldest file leaves the shelf when one more is put on a full one
pub const MAX_FILES: usize = 24;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

// ---- layout (DIP from the top left corner of the section; whole numbers, so that nothing is resampled at 100 %) ----
/// the label "ЭКРАН"
const HEAD_H: f32 = 14.0;
const SHOT_Y: f32 = HEAD_H + 8.0;
const SHOT_H: f32 = 76.0;
const SHOT_GAP: f32 = 10.0;
const SHOT_W: f32 = (W - 2.0 * SHOT_GAP) / 3.0;
/// the label of the shelf and "Очистить"
const ROW_Y: f32 = SHOT_Y + SHOT_H + 16.0;
const ROW_H: f32 = 22.0;
/// the drop zone
const ZONE_Y: f32 = ROW_Y + ROW_H + 8.0;
const ZONE_H: f32 = H - ZONE_Y;
const ZONE_R: f32 = 22.0;
// the tiles, from the top left corner of the zone
const COLS: usize = 5;
const TILE_W: f32 = 104.0;
const TILE_H: f32 = 96.0;
const STEP_X: f32 = 112.0;
const STEP_Y: f32 = 104.0;
const LIST_X: f32 = 12.0;
const LIST_Y: f32 = 12.0;
/// how much of the zone the tiles scroll in
const LIST_H: f32 = ZONE_H - 18.0;
/// the tiles are cut off this close to the edge of the zone (a swollen tile is still whole)
const CLIP: f32 = 6.0;
/// the square the picture of a file sits in, its top and the baseline of the name (from the top of the tile)
const HOLDER: f32 = 44.0;
const HOLDER_Y: f32 = 15.0;
const ICON: f32 = 30.0;
const NAME_PX: f32 = 11.0;
const NAME_W: f32 = 92.0;
/// the "✕" of a tile
const XBTN: Rect4 = (TILE_W - 24.0, 4.0, 20.0, 20.0);
/// room around a tile in its own picture
const PAD: f32 = 2.0;
const WHEEL_STEP: f32 = 52.0;

const ACTS: [ScreenAct; 3] = [ScreenAct::Shot, ScreenAct::Area, ScreenAct::Record];
/// the words and the pictures (24 x 24) of the three buttons
const SHOTS: [(&str, &str); 3] = [
    ("Скриншот экрана", "M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z M12 17a4 4 0 1 0 0-8 4 4 0 0 0 0 8z"),
    ("Область экрана", "M6.13 1L6 16a2 2 0 0 0 2 2h15 M1 6.13L16 6a2 2 0 0 1 2 2v15"),
    ("Запись экрана", "M23 7l-7 5 7 5V7z M3 5h11a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z"),
];
const DROP_ICON: &str = "M12 3v12 M7 10l5 5 5-5 M4 19h16";
const FOLDER_ICON: &str = "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z";
const FILE_ICON: &str = "M13 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z M13 2v7h7";

/// A tile of a file of these kinds shows the picture itself.
const PICTURES: [&str; 8] = ["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"];

pub fn is_picture(path: &str) -> bool {
    FsPath::new(path).extension().and_then(|e| e.to_str()).map(|e| PICTURES.iter().any(|p| e.eq_ignore_ascii_case(p))).unwrap_or(false)
}

/// The last part of a path ("C:\a\b.txt" → "b.txt").
pub fn file_name(path: &str) -> &str {
    let t = path.trim_end_matches(['\\', '/']);
    let n = t.rsplit(['\\', '/']).next().unwrap_or(t);
    if n.is_empty() {
        path
    } else {
        n
    }
}

/// The same file (the names of Windows do not tell capitals apart).
fn same(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// What a button of the screen does.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ScreenAct {
    /// the whole screen becomes a picture: on the clipboard, in a file and on the shelf
    Shot,
    /// the tool of Windows for a piece of the screen (Win+Shift+S)
    Area,
    /// the recording of Windows (Win+Alt+R)
    Record,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShelfEvent {
    Screen(ScreenAct),
    /// open this file or folder
    Open(String),
    /// this file is being dragged out of the island: start a drag of the system
    DragOut(String),
    /// the list changed: write the file
    Save,
    /// the picture of this file is wanted (`set_pic` answers)
    Pic(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ShelfHit {
    Screen(ScreenAct),
    Clear,
    /// a file, by the number of its tile (it stays the same while the tiles move up)
    Tile(u32),
    /// the "✕" of a tile
    Remove(u32),
}

/// The picture of a file as the platform gives it.
pub struct FilePic {
    pub w: u32,
    pub h: u32,
    /// premultiplied RGBA
    pub rgba: Vec<u8>,
    /// a picture of what is in the file (it fills the square), not the icon of its kind
    pub thumb: bool,
}

struct Pic {
    img: FilePic,
    /// made once for the size of the square in pixels
    scaled: Option<(u32, Pixmap)>,
    /// it fades in when it arrives
    a: Tween,
}

impl Pic {
    /// Fills the square of `px` pixels (a thumbnail) or fits an icon of `icon` pixels into it.
    fn scaled(&mut self, px: u32, icon: u32) -> Option<&Pixmap> {
        if !matches!(&self.scaled, Some((p, _)) if *p == px) {
            let (w, h) = (self.img.w as f32, self.img.h as f32);
            let f = if self.img.thumb { px as f32 / w.min(h) } else { icon as f32 / w.max(h) };
            let (nw, nh) = ((w * f).round().max(1.0) as u32, (h * f).round().max(1.0) as u32);
            let data = if (nw, nh) == (self.img.w, self.img.h) {
                self.img.rgba.clone()
            } else {
                let img = image::RgbaImage::from_raw(self.img.w, self.img.h, self.img.rgba.clone())?;
                let mut data = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Lanczos3).into_raw();
                // (the sharp filter may overshoot: a premultiplied colour never exceeds its alpha)
                for c in data.chunks_exact_mut(4) {
                    let a = c[3];
                    c[0] = c[0].min(a);
                    c[1] = c[1].min(a);
                    c[2] = c[2].min(a);
                }
                data
            };
            let size = IntSize::from_wh(nw, nh)?;
            self.scaled = Some((px, Pixmap::from_vec(data, size)?));
        }
        self.scaled.as_ref().map(|(_, p)| p)
    }
}

struct Tile {
    id: u32,
    path: String,
    folder: bool,
    card: Btn,
    x: Btn,
    /// the "✕" shows while the pointer is over the tile
    x_a: Tween,
    alpha: Tween,
    /// it leaves to the right ...
    dx: Tween,
    /// ... and comes from below
    dy: Tween,
    // where it stands in the list (it glides when the others move)
    px: Tween,
    py: Tween,
    placed: bool,
    /// seconds until a tile that is leaving is taken away
    gone: Option<f32>,
}

impl Tile {
    fn live(&self) -> bool {
        self.gone.is_none()
    }

    fn leave_shelf(&mut self, after: f32) {
        self.gone = Some(after);
        self.alpha.go(0.0, 0.17, Ease::Linear);
        self.dx.go(14.0, 0.17, Ease::CubicOut);
    }

    fn moving(&self) -> bool {
        self.dx.active() || self.dy.active() || self.px.active() || self.py.active()
    }
}

pub struct ShelfView {
    tiles: Vec<Tile>,
    next_id: u32,
    pics: HashMap<String, Pic>,
    pending: HashSet<String>,
    btns: [Btn; 3],
    clear: Btn,
    clear_w: f32,
    scroll: Tween,
    /// files are dragged over the drop zone
    glow: Tween,
    glow_k: Tween,
    glow_on: bool,
    /// changes when something on the screen changes that no tween covers
    rev: u64,
    out: Vec<ShelfEvent>,
}

impl ShelfView {
    pub fn new(fonts: &mut Fonts) -> ShelfView {
        ShelfView {
            tiles: Vec::new(),
            next_id: 0,
            pics: HashMap::new(),
            pending: HashSet::new(),
            btns: [Btn::new(); 3],
            clear: Btn::new(),
            clear_w: fonts.measure("Очистить", 10.5, true) + 24.0,
            scroll: Tween::new(0.0),
            glow: Tween::new(0.0),
            glow_k: Tween::new(1.0),
            glow_on: false,
            rev: 0,
            out: Vec::new(),
        }
    }

    fn tile(&mut self, path: &str) -> Tile {
        self.next_id += 1;
        Tile {
            id: self.next_id,
            path: path.to_string(),
            folder: FsPath::new(path).is_dir(),
            card: Btn::new(),
            x: Btn::new(),
            x_a: Tween::new(0.0),
            alpha: Tween::new(1.0),
            dx: Tween::new(0.0),
            dy: Tween::new(0.0),
            px: Tween::new(0.0),
            py: Tween::new(0.0),
            placed: false,
            gone: None,
        }
    }

    fn find(&self, path: &str) -> Option<usize> {
        self.tiles.iter().position(|t| t.live() && same(&t.path, path))
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.tiles.iter().position(|t| t.live() && t.id == id)
    }

    // ------------------------------------------------------------------------------------------ the list

    /// The list as it is kept in the file: one path on a line, the newest first.
    pub fn load(&mut self, text: Option<&str>) {
        self.tiles.clear();
        for line in text.unwrap_or("").lines() {
            if line.is_empty() || self.tiles.len() >= MAX_FILES || self.find(line).is_some() {
                continue;
            }
            let t = self.tile(line);
            self.tiles.push(t);
        }
        self.place(false);
        self.rev += 1;
    }

    pub fn text(&self) -> String {
        self.files().iter().map(|p| format!("{p}\n")).collect()
    }

    pub fn files(&self) -> Vec<&str> {
        self.tiles.iter().filter(|t| t.live()).map(|t| t.path.as_str()).collect()
    }

    pub fn len(&self) -> usize {
        self.tiles.iter().filter(|t| t.live()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Puts files on the shelf (`Shelf-Add`): the last one given ends up first, one that is there already moves to the front,
    /// and there is room for 24. Returns the tiles that are new.
    pub fn add(&mut self, paths: &[String]) -> Vec<u32> {
        self.tiles.retain(Tile::live);
        let mut added = Vec::new();
        let mut changed = false;
        for p in paths {
            if p.is_empty() || !FsPath::new(p).exists() {
                continue;
            }
            if let Some(i) = self.find(p) {
                if i != 0 {
                    let t = self.tiles.remove(i);
                    self.tiles.insert(0, t);
                    changed = true;
                }
                continue;
            }
            let t = self.tile(p);
            added.push(t.id);
            self.tiles.insert(0, t);
            changed = true;
        }
        self.tiles.truncate(MAX_FILES);
        if changed {
            self.out.push(ShelfEvent::Save);
            self.scroll.go(0.0, 0.2, Ease::CubicOut);
        }
        self.place(true);
        self.prune_pics();
        self.want_pics();
        self.rev += 1;
        added.retain(|id| self.index(*id).is_some());
        added
    }

    /// Takes a tile away: it fades to the right, then the others close up.
    fn remove(&mut self, id: u32) {
        if let Some(i) = self.index(id) {
            self.tiles[i].leave_shelf(0.19);
            self.out.push(ShelfEvent::Save);
            self.rev += 1;
        }
    }

    fn clear_all(&mut self) {
        let mut any = false;
        for t in self.tiles.iter_mut().filter(|t| t.live()) {
            t.leave_shelf(0.2);
            any = true;
        }
        if any {
            self.out.push(ShelfEvent::Save);
            self.rev += 1;
        }
    }

    // ------------------------------------------------------------------------------------------ the tab is shown

    /// The tab comes up: files that are gone from the disk leave the shelf, the tiles pop in one after another.
    pub fn enter(&mut self) {
        self.tiles.retain(Tile::live);
        let before = self.tiles.len();
        self.tiles.retain(|t| FsPath::new(&t.path).exists());
        if self.tiles.len() != before {
            self.out.push(ShelfEvent::Save);
            self.prune_pics();
        }
        self.leave();
        self.scroll.set(0.0);
        for t in self.tiles.iter_mut() {
            t.alpha.set(1.0);
            t.dx.set(0.0);
            t.placed = false;
        }
        self.place(false);
        let ids: Vec<u32> = self.tiles.iter().map(|t| t.id).collect();
        self.pop_in(&ids);
        self.want_pics();
        self.rev += 1;
    }

    /// The tab goes: nothing stays pressed or lit.
    pub fn leave(&mut self) {
        self.btns = [Btn::new(); 3];
        self.clear = Btn::new();
        for t in self.tiles.iter_mut() {
            t.card = Btn::new();
            t.x = Btn::new();
            t.x_a.set(0.0);
        }
        self.glow.set(0.0);
        self.glow_k.set(1.0);
        self.glow_on = false;
    }

    /// These tiles come up from below, one after another (`Pop-In`).
    pub fn pop_in(&mut self, ids: &[u32]) {
        for (k, id) in ids.iter().enumerate() {
            if let Some(i) = self.index(*id) {
                let delay = (0.034 * k as f32).min(0.42);
                let t = &mut self.tiles[i];
                t.alpha.set(0.0);
                t.alpha.go_after(1.0, 0.32, delay, Ease::Linear);
                t.dy.set(8.0);
                t.dy.go_after(0.0, 0.32, delay, Ease::CubicOut);
            }
        }
    }

    /// Where each tile stands; one that was somewhere else glides there.
    fn place(&mut self, glide: bool) {
        for (i, t) in self.tiles.iter_mut().enumerate() {
            let (x, y) = ((i % COLS) as f32 * STEP_X, (i / COLS) as f32 * STEP_Y);
            if glide && t.placed {
                if t.px.target() != x || t.py.target() != y {
                    t.px.go(x, 0.24, Ease::CubicOut);
                    t.py.go(y, 0.24, Ease::CubicOut);
                }
            } else {
                t.px.set(x);
                t.py.set(y);
                t.placed = true;
            }
        }
    }

    // ------------------------------------------------------------------------------------------ the pictures

    fn want_pics(&mut self) {
        let want: Vec<String> = self.tiles.iter().filter(|t| t.live() && !self.pics.contains_key(&t.path) && !self.pending.contains(&t.path)).map(|t| t.path.clone()).collect();
        for p in want {
            self.pending.insert(p.clone());
            self.out.push(ShelfEvent::Pic(p));
        }
    }

    fn prune_pics(&mut self) {
        let tiles = &self.tiles;
        self.pics.retain(|p, _| tiles.iter().any(|t| &t.path == p));
    }

    /// The answer to `ShelfEvent::Pic` (`None`: there is no picture; the tab asks again the next time it is opened).
    pub fn set_pic(&mut self, path: &str, pic: Option<FilePic>) {
        self.pending.remove(path);
        if !self.tiles.iter().any(|t| t.path == path) {
            return;
        }
        let Some(img) = pic.filter(|p| p.w > 0 && p.h > 0 && p.rgba.len() == p.w as usize * p.h as usize * 4) else { return };
        let mut a = Tween::new(0.0);
        a.go(1.0, 0.18, Ease::Linear);
        self.pics.insert(path.to_string(), Pic { img, scaled: None, a });
        self.rev += 1;
    }

    // ------------------------------------------------------------------------------------------ the pointer

    pub fn take_events(&mut self) -> Vec<ShelfEvent> {
        std::mem::take(&mut self.out)
    }

    fn shot_rect(k: usize) -> Rect4 {
        (k as f32 * (SHOT_W + SHOT_GAP), SHOT_Y, SHOT_W, SHOT_H)
    }

    fn clear_rect(&self) -> Rect4 {
        (W - self.clear_w, ROW_Y, self.clear_w, ROW_H)
    }

    /// The top left corner of a tile in the section.
    fn tile_at(&self, t: &Tile) -> (f32, f32) {
        (LIST_X + t.px.v, ZONE_Y + LIST_Y + t.py.v - self.scroll.v)
    }

    pub fn in_zone(&self, x: f32, y: f32) -> bool {
        inside((0.0, ZONE_Y, W, ZONE_H), x, y)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<ShelfHit> {
        if let Some(k) = (0..3).find(|&k| inside(Self::shot_rect(k), x, y)) {
            return Some(ShelfHit::Screen(ACTS[k]));
        }
        if !self.is_empty() && inside(self.clear_rect(), x, y) {
            return Some(ShelfHit::Clear);
        }
        // a tile is only clickable where it can be seen
        if !inside((CLIP, ZONE_Y + CLIP, W - 2.0 * CLIP, ZONE_H - 2.0 * CLIP), x, y) {
            return None;
        }
        self.tiles.iter().filter(|t| t.live()).find_map(|t| {
            let (tx, ty) = self.tile_at(t);
            if !inside((tx, ty, TILE_W, TILE_H), x, y) {
                return None;
            }
            let on_x = inside((tx + XBTN.0, ty + XBTN.1, XBTN.2, XBTN.3), x, y);
            Some(if on_x { ShelfHit::Remove(t.id) } else { ShelfHit::Tile(t.id) })
        })
    }

    pub fn click(&mut self, h: ShelfHit) {
        match h {
            ShelfHit::Screen(a) => self.out.push(ShelfEvent::Screen(a)),
            ShelfHit::Clear => self.clear_all(),
            ShelfHit::Remove(id) => self.remove(id),
            ShelfHit::Tile(id) => {
                if let Some(i) = self.index(id) {
                    let path = self.tiles[i].path.clone();
                    // (deleted meanwhile: it leaves the shelf instead)
                    if FsPath::new(&path).exists() {
                        self.out.push(ShelfEvent::Open(path));
                    } else {
                        self.remove(id);
                    }
                }
            }
        }
    }

    /// The pointer pulls a tile away: its file goes with it.
    pub fn drag(&mut self, id: u32) {
        if let Some(i) = self.index(id) {
            let path = self.tiles[i].path.clone();
            if FsPath::new(&path).exists() {
                self.out.push(ShelfEvent::DragOut(path));
            } else {
                self.remove(id);
            }
        }
    }

    /// Files are over the drop zone (or not any more): it lights up and swells a little.
    pub fn set_glow(&mut self, on: bool) {
        if on == self.glow_on {
            return;
        }
        self.glow_on = on;
        self.glow.go(if on { 1.0 } else { 0.0 }, if on { 0.18 } else { 0.2 }, Ease::Linear);
        self.glow_k.go(if on { 1.012 } else { 1.0 }, 0.26, Ease::BackOut(0.6));
    }

    fn max_scroll(&self) -> f32 {
        let rows = self.tiles.len().div_ceil(COLS);
        (rows as f32 * STEP_Y - LIST_H).max(0.0)
    }

    /// The wheel over the zone scrolls the tiles. Returns false when there is nothing to scroll there.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) -> bool {
        if !self.in_zone(x, y) || self.max_scroll() <= 0.0 {
            return false;
        }
        let to = (self.scroll.target() - notches * WHEEL_STEP).clamp(0.0, self.max_scroll());
        self.scroll.go(to, 0.16, Ease::CubicOut);
        true
    }

    // ------------------------------------------------------------------------------------------ time moves

    /// Moves the animations. `pos` is the pointer in the section, `down` what the button went down on. Returns true while
    /// something moves.
    pub fn step(&mut self, dt: f32, pos: Option<(f32, f32)>, down: Option<ShelfHit>) -> bool {
        let hover = pos.and_then(|(x, y)| self.hit_test(x, y));
        let mut busy = false;
        for (b, act) in self.btns.iter_mut().zip(ACTS) {
            let me = Some(ShelfHit::Screen(act));
            b.update(Kind::Plate, hover == me, hover == me && down == me);
            busy |= b.step(dt);
        }
        let over = hover == Some(ShelfHit::Clear);
        self.clear.update(Kind::Ico, over, over && down == Some(ShelfHit::Clear));
        busy |= self.clear.step(dt);
        for t in self.tiles.iter_mut() {
            let on_tile = hover == Some(ShelfHit::Tile(t.id));
            let on_x = hover == Some(ShelfHit::Remove(t.id));
            // (the tile stays lit while the pointer is on its "✕")
            t.card.update(Kind::Tile, on_tile || on_x, on_tile && down == Some(ShelfHit::Tile(t.id)));
            t.x.update(Kind::Ico, on_x, on_x && down == Some(ShelfHit::Remove(t.id)));
            let want = if on_tile || on_x { 1.0 } else { 0.0 };
            if t.x_a.target() != want {
                t.x_a.go(want, if want > 0.5 { 0.14 } else { 0.2 }, Ease::Linear);
            }
            busy |= t.card.step(dt) | t.x.step(dt) | t.x_a.step(dt) | t.alpha.step(dt);
            busy |= t.dx.step(dt) | t.dy.step(dt) | t.px.step(dt) | t.py.step(dt);
            if let Some(g) = t.gone.as_mut() {
                *g -= dt;
                busy = true;
            }
        }
        // the tiles that left are taken away and the others close up
        let before = self.tiles.len();
        self.tiles.retain(|t| !matches!(t.gone, Some(g) if g <= 0.0));
        if self.tiles.len() != before {
            self.place(true);
            self.prune_pics();
            self.rev += 1;
            let max = self.max_scroll();
            if self.scroll.target() > max {
                self.scroll.go(max, 0.24, Ease::CubicOut);
            }
            busy = true;
        }
        for p in self.pics.values_mut() {
            busy |= p.a.step(dt);
        }
        busy |= self.scroll.step(dt) | self.glow.step(dt) | self.glow_k.step(dt);
        busy
    }

    /// Changes when the picture would.
    pub fn key(&self) -> u64 {
        let q = |v: f32| (v * 512.0).round() as i32;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.rev, q(self.scroll.v), q(self.glow.v), q(self.glow_k.v), q(self.clear.hov.v), q(self.clear.sc.v)).hash(&mut h);
        for b in &self.btns {
            (q(b.hov.v), q(b.sc.v)).hash(&mut h);
        }
        for t in &self.tiles {
            (t.id, q(t.card.hov.v), q(t.card.sc.v), q(t.x.hov.v), q(t.x.sc.v), q(t.x_a.v), q(t.alpha.v)).hash(&mut h);
            (q(t.dx.v), q(t.dy.v), q(t.px.v), q(t.py.v), t.gone.is_some()).hash(&mut h);
            if let Some(p) = self.pics.get(&t.path) {
                q(p.a.v).hash(&mut h);
            }
        }
        h.finish()
    }

    // ------------------------------------------------------------------------------------------ drawing

    /// The tab, with `BLEED` of room around the section.
    pub fn draw(&mut self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let size = |v: f32| ((v + 2.0 * BLEED) * s).round().max(1.0) as u32;
        let mut pm = Pixmap::new(size(W), size(H)).expect("pixmap");
        let o = BLEED * s;
        fonts.draw(&mut pm, "ЭКРАН", o + 2.0 * s, o + ASC * 10.5 * s, 10.5 * s, white(0.5), true);
        for k in 0..3 {
            self.draw_shot(fonts, &mut pm, s, k);
        }
        let n = self.len();
        let label = if n == 0 { "ПОЛКА ДЛЯ ФАЙЛОВ · ПЕРЕТАЩИ СЮДА".to_string() } else { format!("ПОЛКА · {n} · КЛИК — ОТКРЫТЬ · ТАЩИ В ЛЮБОЕ ОКНО") };
        let base = ROW_Y + ROW_H / 2.0 + ASC * 10.5 - 10.5 * LINE / 2.0;
        fonts.draw(&mut pm, &label, o + 2.0 * s, o + base * s, 10.5 * s, white(0.5), true);
        if n > 0 {
            let r = self.clear_rect();
            let r = (r.0 + BLEED, r.1 + BLEED, r.2, r.3);
            icon_button(&mut pm, s, r, self.clear, 34.0 / 255.0, 11.0);
            let k = self.clear.sc.v;
            let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
            fonts.draw_center(&mut pm, "Очистить", cx * s, (cy + (ASC * 10.5 - 10.5 * LINE / 2.0) * k) * s, 10.5 * k * s, [255, 255, 255, 255], true);
        }
        self.draw_zone(fonts, &mut pm, s);
        pm
    }

    /// One of the three buttons of the screen: the picture above the words, swelling around its middle.
    fn draw_shot(&self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32, i: usize) {
        let r = Self::shot_rect(i);
        let b = self.btns[i];
        let k = b.sc.v;
        let (cx, cy) = (r.0 + BLEED + r.2 / 2.0, r.1 + BLEED + r.3 / 2.0);
        let (w, h) = (r.2 * k, r.3 * k);
        if let Some(p) = rrect((cx - w / 2.0) * s, (cy - h / 2.0) * s, w * s, h * s, 14.0 * k * s) {
            fill(pm, &p, white(18.0 / 255.0), None);
            if b.hov.v > 0.003 {
                fill(pm, &p, white(b.hov.v), None);
            }
        }
        let (label, icon) = SHOTS[i];
        // 24 for the picture, 7 between, one line of words
        let top = -(24.0 + 7.0 + 11.5 * LINE) / 2.0;
        draw_icon(pm, icon, (cx - 12.0 * k) * s, (cy + top * k) * s, k * s, 1.8, white(242.0 / 255.0));
        fonts.draw_center(pm, label, cx * s, (cy + (top + 31.0 + ASC * 11.5) * k) * s, 11.5 * k * s, white(230.0 / 255.0), true);
    }

    fn draw_zone(&mut self, fonts: &mut Fonts, pm: &mut Pixmap, s: f32) {
        let m = BLEED;
        let size = |v: f32| ((v + 2.0 * m) * s).ceil().max(1.0) as u32;
        let Some(mut z) = Pixmap::new(size(W), size(ZONE_H)) else { return };
        let g = self.glow.v.clamp(0.0, 1.0);
        if let Some(p) = rrect(m * s, m * s, W * s, ZONE_H * s, ZONE_R * s) {
            fill(&mut z, &p, white(lerp(15.0, 42.0, g) / 255.0), None);
        }
        // the dashed frame, inside the zone (WPF counts the dashes in widths of the line: 5 and 4 of 1.4)
        if let Some(p) = rrect((m + 0.7) * s, (m + 0.7) * s, (W - 1.4) * s, (ZONE_H - 1.4) * s, (ZONE_R - 0.7) * s) {
            let mut paint = Paint::default();
            paint.set_color_rgba8(255, 255, 255, lerp(68.0, 224.0, g).round() as u8);
            paint.anti_alias = true;
            let stroke = Stroke { width: 1.4 * s, dash: StrokeDash::new(vec![7.0 * s, 5.6 * s], 0.0), ..Stroke::default() };
            z.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
        }
        if self.tiles.is_empty() {
            draw_hint(fonts, &mut z, s);
        } else {
            self.draw_tiles(fonts, &mut z, s);
        }
        // the whole zone swells a little while files are over it
        let k = self.glow_k.v;
        let (x, y) = (((BLEED - m) * s).round() as i32, ((ZONE_Y + BLEED - m) * s).round() as i32);
        let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
        let t = if (k - 1.0).abs() < 0.0005 {
            Transform::identity()
        } else {
            let (cx, cy) = ((BLEED + W / 2.0) * s, (BLEED + ZONE_Y + ZONE_H / 2.0) * s);
            Transform::from_row(k, 0.0, 0.0, k, cx - k * cx, cy - k * cy)
        };
        pm.draw_pixmap(x, y, z.as_ref(), &paint, t, None);
    }

    /// The tiles, cut off at the edge of the zone. `z` has `BLEED` of room around the zone.
    fn draw_tiles(&mut self, fonts: &mut Fonts, z: &mut Pixmap, s: f32) {
        let size = |v: f32| ((v - 2.0 * CLIP) * s).round().max(1.0) as u32;
        let Some(mut list) = Pixmap::new(size(W), size(ZONE_H)) else { return };
        let scrolling = self.scroll.active();
        let ShelfView { tiles, pics, scroll, .. } = self;
        for t in tiles.iter() {
            if t.alpha.v < 0.003 {
                continue;
            }
            // from the top left corner of the list
            let (mut x, mut y) = ((LIST_X - CLIP + t.px.v + t.dx.v) * s, (LIST_Y - CLIP + t.py.v + t.dy.v - scroll.v) * s);
            if y > ZONE_H * s || y + (TILE_H + PAD) * s < 0.0 {
                continue;
            }
            // (a tile that stands still is copied onto whole pixels: its words stay sharp)
            if !t.moving() && !scrolling {
                (x, y) = (x.round(), y.round());
            }
            let Some(tile) = draw_tile(fonts, s, t, pics.get_mut(&t.path)) else { continue };
            put(&mut list, &tile, x - PAD * s, y - PAD * s, t.card.sc.v, t.alpha.v, (x + TILE_W / 2.0 * s, y + TILE_H / 2.0 * s));
        }
        let at = ((BLEED + CLIP) * s).round() as i32;
        z.draw_pixmap(at, at, list.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    }

    // ------------------------------------------------------------------------------------------ for the tests

    /// The middle of a button of the screen, in the section.
    pub fn screen_point(act: ScreenAct) -> (f32, f32) {
        let k = ACTS.iter().position(|a| *a == act).unwrap_or(0);
        let r = Self::shot_rect(k);
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    pub fn clear_point(&self) -> (f32, f32) {
        let r = self.clear_rect();
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    /// The middle of the `i`-th tile, where it is going.
    pub fn tile_point(&self, i: usize) -> (f32, f32) {
        (LIST_X + (i % COLS) as f32 * STEP_X + TILE_W / 2.0, ZONE_Y + LIST_Y + (i / COLS) as f32 * STEP_Y + TILE_H / 2.0 - self.scroll.target())
    }

    pub fn remove_point(&self, i: usize) -> (f32, f32) {
        let (x, y) = self.tile_point(i);
        (x - TILE_W / 2.0 + XBTN.0 + XBTN.2 / 2.0, y - TILE_H / 2.0 + XBTN.1 + XBTN.3 / 2.0)
    }

    pub fn zone_point() -> (f32, f32) {
        (W / 2.0, ZONE_Y + ZONE_H / 2.0)
    }
}

/// A picture drawn with lines on a 24 x 24 grid: `k` pixels to a unit of the grid, the line `width` units wide.
fn draw_icon(pm: &mut Pixmap, d: &str, x: f32, y: f32, k: f32, width: f32, c: [u8; 4]) {
    let Some(path) = svgpath::parse(d) else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
    paint.anti_alias = true;
    let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
    pm.stroke_path(&path, &paint, &stroke, Transform::from_row(k, 0.0, 0.0, k, x, y), None);
}

/// What an empty shelf says.
fn draw_hint(fonts: &mut Fonts, z: &mut Pixmap, s: f32) {
    let first = fonts.wrap("Перетащи сюда файлы — они подождут, пока не понадобятся", 12.0 * s, false, 300.0 * s, 3);
    let second = fonts.wrap("Можно бросить файл прямо на островок, откуда угодно", 11.0 * s, false, 300.0 * s, 3);
    let total = 30.0 + 8.0 + first.len() as f32 * 12.0 * LINE + 4.0 + second.len() as f32 * 11.0 * LINE;
    let cx = BLEED + W / 2.0;
    let mut y = BLEED + (ZONE_H - total) / 2.0;
    draw_icon(z, DROP_ICON, (cx - 15.0) * s, y * s, 30.0 / 24.0 * s, 1.8, white(85.0 / 255.0));
    y += 38.0;
    for line in &first {
        fonts.draw_center(z, line, cx * s, (y + ASC * 12.0) * s, 12.0 * s, white(128.0 / 255.0), false);
        y += 12.0 * LINE;
    }
    y += 4.0;
    for line in &second {
        fonts.draw_center(z, line, cx * s, (y + ASC * 11.0) * s, 11.0 * s, white(85.0 / 255.0), false);
        y += 11.0 * LINE;
    }
}

/// One tile on a picture of its own (`PAD` of room around it); it is swollen and faded when it is put on the list.
fn draw_tile(fonts: &mut Fonts, s: f32, t: &Tile, pic: Option<&mut Pic>) -> Option<Pixmap> {
    let mut p = Pixmap::new(((TILE_W + 2.0 * PAD) * s).ceil() as u32, ((TILE_H + 2.0 * PAD) * s).ceil() as u32)?;
    let o = PAD * s;
    if let Some(r) = rrect(o, o, TILE_W * s, TILE_H * s, 19.0 * s) {
        fill(&mut p, &r, white(20.0 / 255.0), None);
        if t.card.hov.v > 0.003 {
            fill(&mut p, &r, white(t.card.hov.v), None);
        }
    }
    // the thin edge gets brighter under the pointer
    if let Some(r) = rrect(o + 0.5 * s, o + 0.5 * s, (TILE_W - 1.0) * s, (TILE_H - 1.0) * s, 18.5 * s) {
        let a = lerp(30.0, 82.0, (t.card.hov.v / 0.11).clamp(0.0, 1.0));
        stroke(&mut p, &r, white(a / 255.0), s, false, None);
    }
    // the square with the picture of the file
    let (hx, hy, hs) = (o + (TILE_W - HOLDER) / 2.0 * s, o + HOLDER_Y * s, HOLDER * s);
    let square = rrect(hx, hy, hs, hs, 11.0 * s)?;
    fill(&mut p, &square, white(31.0 / 255.0), None);
    let px = hs.round().max(1.0) as u32;
    let icon_px = (ICON * s).round().max(1.0) as u32;
    let mut shown = false;
    if let Some(pic) = pic {
        let a = pic.a.v.clamp(0.0, 1.0);
        let thumb = pic.img.thumb;
        if let Some(img) = pic.scaled(px, icon_px) {
            let at = ((hx + (hs - img.width() as f32) / 2.0).round(), (hy + (hs - img.height() as f32) / 2.0).round());
            if thumb {
                // it fills the square, cut at the round corners
                let shader = Pattern::new(img.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, a, Transform::from_translate(at.0, at.1));
                fill_shader(&mut p, &square, shader, None);
            } else {
                let paint = PixmapPaint { opacity: a, ..PixmapPaint::default() };
                p.draw_pixmap(at.0 as i32, at.1 as i32, img.as_ref(), &paint, Transform::identity(), None);
            }
            shown = a > 0.997;
        }
    }
    if !shown {
        let kind = if t.folder { FOLDER_ICON } else { FILE_ICON };
        let k = 22.0 / 24.0 * s;
        draw_icon(&mut p, kind, hx + hs / 2.0 - 12.0 * k, hy + hs / 2.0 - 12.0 * k, k, 1.6, white(0.45));
    }
    let name = fonts.fit(file_name(&t.path), NAME_PX * s, true, NAME_W * s);
    let base = HOLDER_Y + HOLDER + 7.0 + ASC * NAME_PX;
    fonts.draw_center(&mut p, &name, o + TILE_W / 2.0 * s, o + base * s, NAME_PX * s, white(230.0 / 255.0), true);
    // the "✕"
    let a = t.x_a.v.clamp(0.0, 1.0);
    if a > 0.01 {
        let k = t.x.sc.v;
        let (cx, cy) = (o + (XBTN.0 + XBTN.2 / 2.0) * s, o + (XBTN.1 + XBTN.3 / 2.0) * s);
        circle(&mut p, cx, cy, 10.0 * k * s, white(34.0 / 255.0 * a));
        if t.x.hov.v > 0.003 {
            circle(&mut p, cx, cy, 10.0 * k * s, white(t.x.hov.v * a));
        }
        icon_close(&mut p, cx, cy, 8.0 * k * s, white(a));
    }
    Some(p)
}

/// Puts a picture at (x, y), swollen by `k` around `c`, with opacity `a`.
fn put(dst: &mut Pixmap, src: &Pixmap, x: f32, y: f32, k: f32, a: f32, c: (f32, f32)) {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let paint = PixmapPaint { opacity: a.clamp(0.0, 1.0), quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    // (whole pixels and no swelling: a plain copy)
    let t = if (k - 1.0).abs() < 0.0005 && fx < 0.01 && fy < 0.01 {
        Transform::identity()
    } else {
        Transform::from_row(k, 0.0, 0.0, k, c.0 - k * c.0 + fx * k, c.1 - k * c.1 + fy * k)
    };
    dst.draw_pixmap(ix as i32, iy as i32, src.as_ref(), &paint, t, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("di-shelf-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn files(name: &str, n: usize) -> (std::path::PathBuf, Vec<String>) {
        let d = dir(name);
        let v = (0..n)
            .map(|i| {
                let p = d.join(format!("файл {i}.txt"));
                std::fs::write(&p, "x").unwrap();
                p.to_string_lossy().into_owned()
            })
            .collect();
        (d, v)
    }

    fn view() -> Option<(ShelfView, Fonts)> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        let mut f = Fonts::from_data(vec![data.clone()], vec![data])?;
        Some((ShelfView::new(&mut f), f))
    }

    fn run(v: &mut ShelfView, secs: f32) {
        for _ in 0..(secs / 0.016) as usize + 1 {
            v.step(0.016, None, None);
        }
    }

    #[test]
    fn names_and_kinds() {
        assert_eq!(file_name(r"C:\Users\a\отчёт.docx"), "отчёт.docx");
        assert_eq!(file_name(r"C:\Фото\"), "Фото");
        assert_eq!(file_name("/home/x/y.png"), "y.png");
        assert!(is_picture(r"C:\a\B.JPG") && is_picture("x.webp") && is_picture("x.tif"));
        assert!(!is_picture("x.txt") && !is_picture("png") && !is_picture(r"C:\a.png\readme"));
    }

    #[test]
    fn the_newest_file_comes_first_and_the_shelf_holds_24() {
        let (d, f) = files("add", 30);
        let Some((mut v, _)) = view() else { return };
        let added = v.add(&f[..2]);
        assert_eq!(added.len(), 2);
        assert_eq!(v.files(), [f[1].as_str(), f[0].as_str()], "the last one given is first");
        assert!(v.take_events().contains(&ShelfEvent::Save));
        // the same file again (the letters of the other case): it moves to the front, nothing is new
        assert!(v.add(&[f[0].to_uppercase(), f[0].clone()]).is_empty() || cfg!(not(windows)));
        assert_eq!(v.files()[0], f[0]);
        assert!(v.add(&["нет такого файла".into(), String::new()]).is_empty());
        v.take_events();
        v.add(&f);
        assert_eq!(v.len(), MAX_FILES);
        assert_eq!(v.files()[0], f[29]);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_file_keeps_the_list_and_deleted_files_leave_the_shelf() {
        let (d, f) = files("load", 3);
        let Some((mut v, _)) = view() else { return };
        v.add(&f);
        let text = v.text();
        let Some((mut w, _)) = view() else { return };
        w.load(Some(&text));
        assert_eq!(w.files(), v.files());
        std::fs::remove_file(&f[1]).unwrap();
        w.enter();
        assert_eq!(w.files(), [f[2].as_str(), f[0].as_str()]);
        assert!(w.take_events().contains(&ShelfEvent::Save));
        w.load(None);
        assert!(w.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_tile_opens_and_its_cross_takes_it_away() {
        let (d, f) = files("click", 7);
        let Some((mut v, _)) = view() else { return };
        v.add(&f);
        v.enter();
        run(&mut v, 1.0);
        v.take_events();
        let (x, y) = v.tile_point(0);
        let Some(ShelfHit::Tile(id)) = v.hit_test(x, y) else { panic!("no tile at {x} {y}") };
        v.click(ShelfHit::Tile(id));
        assert_eq!(v.take_events(), vec![ShelfEvent::Open(f[6].clone())]);
        v.drag(id);
        assert_eq!(v.take_events(), vec![ShelfEvent::DragOut(f[6].clone())]);
        // the "✕" of the second tile
        let (x, y) = v.remove_point(1);
        let Some(h @ ShelfHit::Remove(_)) = v.hit_test(x, y) else { panic!("no cross at {x} {y}") };
        v.click(h);
        assert_eq!(v.take_events(), vec![ShelfEvent::Save]);
        assert_eq!(v.len(), 6, "gone from the list at once");
        run(&mut v, 1.0);
        // the others closed up: the sixth tile is the first of the second row
        let (x, y) = v.tile_point(5);
        assert!(matches!(v.hit_test(x, y), Some(ShelfHit::Tile(_))));
        v.click(ShelfHit::Clear);
        assert_eq!(v.take_events(), vec![ShelfEvent::Save]);
        assert!(v.is_empty() && v.text().is_empty());
        run(&mut v, 1.0);
        assert_eq!(v.hit_test(x, y), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_full_shelf_scrolls_and_a_short_one_does_not() {
        let (d, f) = files("scroll", 24);
        let Some((mut v, _)) = view() else { return };
        v.add(&f[..5]);
        let (zx, zy) = ShelfView::zone_point();
        assert!(!v.wheel(zx, zy, -1.0), "one row: nothing to scroll");
        v.add(&f);
        v.enter();
        run(&mut v, 1.0);
        assert!(!v.wheel(zx, 30.0, -1.0), "not over the zone");
        for _ in 0..20 {
            assert!(v.wheel(zx, zy, -1.0));
        }
        run(&mut v, 1.0);
        // five rows of tiles, the last one can be reached and clicked
        let (x, y) = v.tile_point(23);
        assert!(y > ZONE_Y && y < H, "{y}");
        assert!(matches!(v.hit_test(x, y), Some(ShelfHit::Tile(_))));
        // the first row is scrolled out of the zone
        let (x, y) = v.tile_point(0);
        assert_eq!(v.hit_test(x, y), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn pictures_are_asked_for_once_and_drawn() {
        let (d, mut f) = files("pics", 1);
        let photo = d.join("снимок.png");
        std::fs::write(&photo, "x").unwrap();
        f.push(photo.to_string_lossy().into_owned());
        let Some((mut v, mut fonts)) = view() else { return };
        v.add(&f);
        let asked: Vec<_> = v.take_events().into_iter().filter(|e| matches!(e, ShelfEvent::Pic(_))).collect();
        assert_eq!(asked.len(), 2);
        v.enter();
        assert!(!v.take_events().iter().any(|e| matches!(e, ShelfEvent::Pic(_))), "asked already");
        let red = FilePic { w: 192, h: 108, rgba: [200, 0, 0, 255].repeat(192 * 108), thumb: true };
        v.set_pic(&f[1], Some(red));
        v.set_pic(&f[0], None);
        run(&mut v, 1.0);
        for s in [1.0, 1.25, 1.5] {
            let pm = v.draw(&mut fonts, s);
            // the thumbnail fills its square: red in the middle of the first tile
            let (x, y) = v.tile_point(0);
            let at = |dy: f32| pm.pixel(((x + BLEED) * s) as u32, ((y + dy + BLEED) * s) as u32).unwrap();
            let c = at(-12.0);
            assert!(c.red() > 180 && c.green() < 30, "{s}: {:?}", (c.red(), c.green(), c.blue()));
        }
        v.set_glow(true);
        run(&mut v, 1.0);
        v.draw(&mut fonts, 1.0);
        let _ = std::fs::remove_dir_all(d);
    }
}
