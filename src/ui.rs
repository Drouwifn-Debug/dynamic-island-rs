//! The island itself: state machine, springs, animations, layout, hit testing and drawing.
//!
//! Platform independent: the Windows layer feeds it with pointer events, media snapshots and screen grabs,
//! calls `tick`, and presents the `Frame` that `render` returns.
//!
//! Everything moves like in the PowerShell (WPF) version: the size and the corner radius are springs, the layers of the
//! island (glass, tint, colour wash, contents, sweep light) are timed animations, the buttons have their own hover / press
//! animations. The numbers come from that version's XAML and script.

use crate::backdrop;
use crate::calendar::Now;
use crate::compose::{self, GlassRef, LayerRef, Material, Shape, Sweep};
use crate::draw::*;
use crate::drawer::DrawerLook;
use crate::field::{Key, Mods};
use crate::lens::{render_lens, LensParams};
use crate::liquid::{self, Capsule, Source};
use crate::liveglass::{self, Area, LiveGlass, LivePic};
use crate::lyrics::{LyrRequest, LyrResult};
use crate::lookview::{dark_ink, Look, LookEvent, LookHit, LookView};
use crate::lyrview::LyrView;
use crate::media::{Cmd, Cover, MediaState};
use crate::field::FieldOut;
use crate::ics::IcsEvent;
use crate::moreview::{MoreEvent, MoreHit, MoreView, Prefs};
use crate::timer::{Timer, TimerEvent};
use crate::timerview::{TimerHit, TimerView};
use crate::pill::{self, Battery, Clock, Pill};
use crate::spring::Spring;
use crate::soundview::{Master, MixCmd, MixItem, SndEvent, SndHit, SoundView};
use crate::sysview::{self, SysSample, SysView};
use crate::text::Fonts;
use crate::theme;
use crate::todoview::{TodoEvent, TodoHit, TodoView};
use crate::clipview::{ClipEvent, ClipHit, ClipView};
use crate::shelfview::{self, FilePic, ScreenAct, ShelfEvent, ShelfHit, ShelfView};
use crate::sitesview::{CardPic, SitesEvent, SitesHit, SitesView};
use crate::weather::{CityRequest, CityResult, WxRequest, WxResult};
use crate::wxview::{WeatherView, WxEvent, WxHit};
use crate::tween::{Ease, Tween, Tween4};
use crate::widgets::*;
use tiny_skia::*;

// ---- geometry in DIP (1 DIP = 1 pixel at 96 dpi) ----
pub const PANEL_W: f32 = 660.0;
pub const PANEL_H: f32 = 520.0;
pub const PANEL_R: f32 = 36.0;
pub const PILL_W: f32 = pill::REST_W;
pub const PILL_H: f32 = pill::H;
pub const TOP: f32 = 10.0;
pub const MARGIN: f32 = 40.0;

const TABS: [&str; 10] = ["Музыка", "Дела", "Погода", "Система", "Звук", "Буфер", "Сайты", "Полка", "Вид", "Ещё"];

const TAB_MUSIC: usize = 0;
const TAB_TODO: usize = 1;
const TAB_WEATHER: usize = 2;
const TAB_SYS: usize = 3;
const TAB_SND: usize = 4;
const TAB_CLIP: usize = 5;
const TAB_SITES: usize = 6;
const TAB_SHELF: usize = 7;
const TAB_LOOK: usize = 8;
const TAB_MORE: usize = 9;
/// not a tab of the bar: while a timer runs the open panel shows it instead of the tabs
const TAB_TIMER: usize = 10;
/// where "Обновления" leads until the island can update itself
pub const UPDATES_URL: &str = "https://github.com/Drouwifn-Debug/dynamic-island-rs/actions";

// Segoe UI as WPF lays it out: the line is 1.33 em high, the baseline 1.079 em below its top
const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

// tab bar
const TAB_Y: f32 = 15.0;
const TAB_FONT: f32 = 11.5;
const TAB_H: f32 = TAB_FONT * LINE + 14.0;
// with liquid glass the tabs sit in a capsule of glass
const BAR_PAD: f32 = 5.0;
const BAR_H: f32 = TAB_H + 2.0 * BAR_PAD;
const BAR_CY: f32 = TAB_Y + TAB_H / 2.0;
/// where a click counts as a click on the bar (from, to): more than the bar itself, so that it is not missed
const TAB_HIT: (f32, f32) = (2.0, 58.0);
/// the droplet looks at a picture drawn this many times finer than the screen, so that what it magnifies stays sharp
const LENS_K: f32 = 1.2;
/// how long the droplet stays lifted after a click (s)
const LENS_HOLD: f32 = 0.16;
/// the round glass button that closes the panel: its middle and diameter
const CLOSE_C: (f32, f32) = (631.0, BAR_CY);
const CLOSE_D: f32 = 30.0;
/// the dark ink on the light glass
const INK: [u8; 3] = [24, 24, 30];

// The music tab: the player is a stack of 286 px that is centred in the free height (62 .. 498).
const PL_X: f32 = 26.0;
const PL_W: f32 = 286.0;
const PL_CX: f32 = PL_X + PL_W / 2.0;
const STACK_H: f32 = 176.0 + 16.0 + 17.0 * LINE + 3.0 + 12.5 * LINE + 6.0 + 28.0 - 6.0 + 10.5 * LINE + 6.0 + 62.0 + 10.0 + 28.0;
const COVER_Y: f32 = 62.0 + (436.0 - STACK_H) / 2.0;
const TITLE_TOP: f32 = COVER_Y + 176.0 + 16.0;
const ARTIST_TOP: f32 = TITLE_TOP + 17.0 * LINE + 3.0;
const PROG_TOP: f32 = ARTIST_TOP + 12.5 * LINE + 6.0;
const TIME_TOP: f32 = PROG_TOP + 28.0 - 6.0;
const CTRL_TOP: f32 = TIME_TOP + 10.5 * LINE + 6.0;
const VOL_TOP: f32 = CTRL_TOP + 62.0 + 10.0;

/// (x, y, w, h) of a clickable thing
const CLOSE_R: Rect4 = (618.0, 16.0, 26.0, 26.0);
const PREV_R: Rect4 = (76.0, CTRL_TOP + 6.0, 50.0, 50.0);
const PLAY_R: Rect4 = (138.0, CTRL_TOP, 62.0, 62.0);
const NEXT_R: Rect4 = (212.0, CTRL_TOP + 6.0, 50.0, 50.0);
const PROG_R: Rect4 = (PL_X, PROG_TOP, PL_W, 28.0);
const VOL_R: Rect4 = (58.0, VOL_TOP, 206.0, 28.0);
const MUTE_R: Rect4 = (26.0, VOL_TOP + 3.0, 26.0, 22.0);
const CARD_R: Rect4 = (330.0, 62.0, 304.0, 436.0);
/// The region of the player that is drawn as its own layer (DIP): x, y, width, height. Wide enough for the shadow of the cover.
const PL_BOX: Rect4 = (20.0, 62.0, 300.0, 436.0);
/// The middle of the player: it grows and moves around this point
const PL_MID: (f32, f32) = (PL_CX, 280.0);
/// With the lyrics off the player glides to the middle of the panel and grows a little
const LYR_SHIFT: f32 = 161.0;
const LYR_GROW: f32 = 1.1;
/// The strip of the panel with the tabs and the close button
const CHROME_H: f32 = 110.0;
/// Where a tab shows its contents (DIP): the section of the old island, margin 26, 62, 26, 22
const SEC: Rect4 = (26.0, 62.0, sysview::W, sysview::H);
/// The "Текст" button may grow and overshoot a little: this much room around it
const LB_PAD: f32 = 5.0;

fn inside(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Hit {
    None,
    Pill,
    Panel,
    Close,
    Tab(usize),
    Prev,
    Play,
    Next,
    Prog,
    Vol,
    Mute,
    Lyr,
    /// something in the "Звук" tab
    Snd(SndHit),
    /// something in the "Дела" tab
    Todo(TodoHit),
    /// something in the "Буфер" tab
    Clip(ClipHit),
    /// something in the "Сайты" tab (or in its dialog)
    Sites(SitesHit),
    Shelf(ShelfHit),
    /// something in the "Погода" tab (or on its search card)
    Weather(WxHit),
    /// something in the "Вид" tab
    Look(LookHit),
    /// something in the "Ещё" tab
    More(MoreHit),
    /// pause / stop of the running timer
    Timer(TimerHit),
}

/// What only the platform can do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Request {
    Autostart(bool),
    /// the hotkey of `prefs()` has to be registered
    Hotkey,
    /// "hide over full screen" was switched
    HideFull,
    /// the calendar link of `prefs()` changed: download it
    Ics,
    Backup,
    Restore,
    Quit,
}

impl Hit {
    fn idx(self) -> Option<usize> {
        match self {
            Hit::Pill => Some(0),
            Hit::Close => Some(1),
            Hit::Prev => Some(2),
            Hit::Play => Some(3),
            Hit::Next => Some(4),
            Hit::Prog => Some(5),
            Hit::Vol => Some(6),
            Hit::Tab(i) => Some(7 + i),
            Hit::Mute => Some(17),
            Hit::Lyr => Some(18),
            _ => None,
        }
    }
}
const HV: usize = 19;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Collapsed,
    /// waiting for the screen grab
    Wait,
    Opening,
    Open,
    /// the panel fades while the shape holds still (a moment), then the shape springs shut
    Closing,
}

/// What the platform has to grab from the screen (physical pixels).
#[derive(Clone, Debug)]
pub struct BackdropRequest {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// the island itself (x, y, w, h) relative to the grab: it is in the picture and gets painted over
    pub hole: (i32, i32, i32, i32),
}

/// A picture for the layered window: premultiplied BGRA at the screen position (x, y).
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

struct Glass {
    /// opaque, panel size
    pix: Pixmap,
    luma: f32,
    /// made with the lens (not plain frosted glass): the tint follows the brightness behind it
    lens: bool,
}

/// The grab of the screen behind the open panel.
struct Grab {
    raw: Vec<u8>,
    w: usize,
    h: usize,
    hole: Option<backdrop::Hole>,
}

/// The glass from a grab, as wide and high as the panel: with `refract` above zero the edge bends the picture (the lens),
/// with zero it is the plain frosted glass.
fn make_glass(g: &Grab, s: f32, refract: u8) -> Option<Glass> {
    let lens = refract > 0;
    let down = if lens { (2.0 * s).floor().max(2.0) as usize } else { (4.0 * s).round().max(2.0) as usize };
    let (snap_w, snap_h, luma, data) = if lens {
        let snap = backdrop::prepare(&g.raw, g.w, g.h, g.hole, down)?;
        let soft = backdrop::soften(&snap, 6, 3);
        let p = LensParams { strength: (refract as f32 / 100.0).min(1.2), bevel_px: 34.0 * snap.w as f32 / 660.0, ..LensParams::default() };
        let data = render_lens(&snap, Some(&soft), &p, 0.0, 0.0, snap.w as f32, snap.h as f32, PANEL_R * s / down as f32);
        (snap.w, snap.h, snap.luma, data)
    } else {
        // as blurred as the old 4 px Gaussian on a picture reduced four times
        let snap = backdrop::prepare_with(&g.raw, g.w, g.h, g.hole, down, 24, 1.55)?;
        (snap.w, snap.h, snap.luma, snap.rgba)
    };
    let small = Pixmap::from_vec(data, IntSize::from_wh(snap_w as u32, snap_h as u32)?)?;
    // enlarge once to the size of the panel, so drawing it later is a plain copy
    let (gw, gh) = ((PANEL_W * s).round() as u32, (PANEL_H * s).round() as u32);
    let mut pix = Pixmap::new(gw, gh)?;
    let tr = Transform::from_row(gw as f32 / small.width() as f32, 0.0, 0.0, gh as f32 / small.height() as f32, 0.0, 0.0);
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    pix.draw_pixmap(0, 0, small.as_ref(), &paint, tr, None);
    // opaque: what was left see-through is filled with the dark base colour
    for px in pix.data_mut().chunks_exact_mut(4) {
        let inv = 255 - px[3] as u32;
        px[0] = (px[0] as u32 + 9 * inv / 255).min(255) as u8;
        px[1] = (px[1] as u32 + 9 * inv / 255).min(255) as u8;
        px[2] = (px[2] as u32 + 12 * inv / 255).min(255) as u8;
        px[3] = 255;
    }
    Some(Glass { pix, luma, lens })
}

/// How long drawing took (milliseconds, summed over `frames`): the platform writes it to the log.
#[derive(Default, Clone, Copy, Debug)]
pub struct RenderStats {
    pub frames: u32,
    pub build_ms: f32,
    pub rim_ms: f32,
    /// the shadow under the island
    pub shadow_ms: f32,
    pub max_ms: f32,
    /// how many times the contents of the panel had to be drawn again, and how long that took
    pub panel_builds: u32,
    pub panel_ms: f32,
}

// ---------------------------------------------------------------------------------------------- buttons and sliders


fn kind_of(i: usize) -> Option<Kind> {
    match i {
        1 | 17 | 18 => Some(Kind::Ico),
        2..=4 => Some(Kind::Transport),
        7..=16 => Some(Kind::Tab),
        _ => None,
    }
}



/// How far a skip arrow is pushed when it is clicked: 0 -> 7 px -> 0 in 110 + 110 ms (the arrow moves, then comes back).
#[derive(Clone, Copy, Default)]
struct Nudge {
    t: f32,
    dir: f32,
}

impl Nudge {
    fn start(&mut self, dir: f32) {
        self.t = 0.0;
        self.dir = dir;
    }
    fn active(&self) -> bool {
        self.dir != 0.0 && self.t < 0.22
    }
    fn step(&mut self, dt: f32) -> bool {
        if self.active() {
            self.t += dt;
            if self.t >= 0.22 {
                self.dir = 0.0;
            }
            true
        } else {
            false
        }
    }
    fn x(&self) -> f32 {
        if !self.active() {
            return 0.0;
        }
        let p = if self.t < 0.11 { self.t / 0.11 } else { (0.22 - self.t) / 0.11 };
        self.dir * 7.0 * Ease::CubicOut.at(p)
    }
}

pub struct App {
    fonts: Fonts,
    scale: f32,
    screen: (i32, i32, i32, i32),
    tabs: Vec<(f32, f32)>,
    lyr_w: f32,

    // the tabs: which one is open, how "active" the text of each one looks, and the fade / slide of the contents that appear
    // when the tab changes
    tab: usize,
    tab_a: [Tween; 10],
    // the droplet (or the light plate without glass) on the open tab: its middle and width (DIP), how far it is lifted off
    // the bar (0..1) and how pressed the bar is
    lens_x: Spring,
    lens_w: Spring,
    lift: Spring,
    lens_hold: f32,
    /// where the pointer went down on the bar, and whether the droplet follows it now
    lens_from: f32,
    lens_drag: bool,
    /// the panel under the bar as it looks when open, with its own tint and with a lighter one (RGBA)
    strip: Option<(u64, Pixmap, Pixmap)>,
    /// the glass of the bar and the close button (with their shadows), and the picture the droplet looks at
    bar: Option<(u64, Pixmap)>,
    lens_src: Option<(u64, Pixmap)>,
    /// the strip with the tabs is dark: its labels are written light
    bar_dark: bool,
    sec_a: Tween,
    sec_dy: Tween,
    /// the contents that were on the screen when the tab changed, fading out over the new ones: picture, pixels from the
    /// left of the panel and from the top of the contents, opacity
    gone: Vec<(Pixmap, i32, f32, f32)>,
    gone_a: Tween,
    // the tab "Система"
    sys: SysView,
    /// the tab "Вид": the settings of the look (the settings file has to be written)
    look: LookView,
    look_save: bool,
    /// the grab of the screen behind the open panel, so that the glass can be made again when its settings change
    grab: Option<Grab>,
    /// the tab "Ещё": the settings (the file has to be written), what only the platform can do
    more: MoreView,
    more_save: bool,
    requests: Vec<Request>,
    timer: Timer,
    timer_view: TimerView,
    /// what the pill shows of the timer: seconds, word in front, paused
    timer_shown: (Option<u32>, &'static str, bool),
    /// the tab to come back to after the timer screen
    tab_before: usize,
    /// The watch of the main mouse button and of Esc while the panel is open (the island does not take the focus, so
    /// Windows tells it nothing about clicks elsewhere): what they were at the last look. None = no look since it opened.
    watch: Option<(bool, bool)>,
    /// where the main button went down outside the island
    press_outside: Option<(i32, i32)>,
    /// Esc was taken by a text box: that press does not close the panel
    esc_for_field: bool,
    /// the lens has to be drawn again (not more often than every 40 ms while a slider is dragged)
    glass_stale: bool,
    glass_at: f32,
    snd: SoundView,
    mix_cmds: Vec<MixCmd>,
    todo: TodoView,
    /// the tab "Дела" wants the files written, the clipboard filled, a sound played
    todo_save: bool,
    clip_out: Option<String>,
    beep: Option<bool>,
    /// the tab "Буфер": the history of the clipboard and the pinned texts (the file of pins has to be written)
    clip: ClipView,
    pins_save: bool,
    /// the tab "Сайты": the list (the file has to be written), an address to open, pictures to fetch, the clipboard to read
    sites: SitesView,
    sites_save: bool,
    open_out: Option<String>,
    icon_req: Vec<String>,
    paste_req: bool,
    /// the tab "Полка": the files (the file of the list has to be written), a file to open or to drag out of the window,
    /// pictures to fetch, a button of the screen that was pressed
    shelf: ShelfView,
    shelf_save: bool,
    open_path: Option<String>,
    drag_path: Option<String>,
    pic_req: Vec<String>,
    screen_req: Option<ScreenAct>,
    /// files of another window are over the island: where the pointer is (screen pixels)
    drop_at: Option<(f32, f32)>,
    /// a file of the shelf is being dragged out of the island
    dragging_out: bool,
    /// where the button went down (screen pixels): a tile pulled a little further is dragged out
    press_at: (f32, f32),
    /// the panel closes this many seconds after a file went to another window
    close_in: Option<f32>,
    /// the tab "Погода": the forecast and the cities (the file has to be written), the questions for the internet
    weather: WeatherView,
    wx_req: Option<WxRequest>,
    city_req: Option<CityRequest>,
    cities_save: bool,
    /// the dim behind the dialog "Новый сайт" (for a scale) and its card (for a look)
    dim: Option<(u32, Pixmap)>,
    dlg_card: Option<(u64, CardPic)>,
    sys_key: u64,
    /// the contents of a tab other than the music (and a key of what it looks like)
    tab_pix: Option<(u64, Pixmap)>,
    /// the "Текст" button of the music tab
    lyrbtn: Option<(u64, Pixmap)>,

    phase: Phase,
    t_phase: f32,
    /// the shape of the island: width, height and corner radius are three springs with the same feel
    w: Spring,
    h: Spring,
    r: Spring,
    clock: f32,
    /// the panel is open, opening or closing (it holds until the shape has shut)
    expanded: bool,
    /// the window keeps one size from the start of the opening until the shape is small again
    big: bool,

    // the layers of the island, each with its own animation
    bd: Tween,
    tint: Tween4,
    wash: Tween,
    wash_rgb: [f32; 3],
    content: Tween,
    content_dy: Tween,
    compact: Tween,
    sweep_x: Tween,
    sweep_a: Tween,

    media: MediaState,
    pos_base: f32,
    pos_clock: f32,
    cover_big: Option<Pixmap>,
    cover_small: Option<Pixmap>,
    /// the colour of the cover that tints the glass (`None` = no cover)
    cover_tint: Option<[u8; 3]>,
    volume: f32,
    vol_disp: Tween,
    muted: bool,
    volume_known: bool,
    pill: Pill,
    pill_hover: bool,
    /// nothing is written on the pill (its live glass is clearer then)
    pill_bare: bool,
    pill_pressed: bool,

    glass: Option<Glass>,
    /// live glass: pictures of the screen under the island keep coming, the glass of the shape of now is made from them
    live: Option<LivePic>,
    live_id: u32,
    /// a picture that came while a tab was being changed: it is taken when the change is over
    live_next: Option<LivePic>,
    live_glass: Option<(u64, Area, LiveGlass)>,
    /// the blurred picture, kept for the shapes of a spring
    live_soft: Option<liveglass::Blurred>,
    /// what a frame of the open panel over live glass costs to draw (ms, smoothed)
    frame_ms: f32,
    /// the shadow of the shape, kept while it holds still
    shade: Option<([u32; 7], Pixmap)>,
    /// how bright it is under the island (0..1): the tint follows it
    live_luma: f32,
    /// the strip with the tabs is made from a newer picture at most every 0.1 s
    strip_stale: bool,
    strip_at: f32,
    strip_epoch: u32,
    cache: Option<(u64, Pixmap)>,
    panel: Option<(u64, Pixmap)>,
    cover_shadow: Option<(u32, Pixmap)>,
    cover_id: u32,
    glass_id: u32,
    pending: Option<BackdropRequest>,
    asked: Option<BackdropRequest>,

    pointer: Option<(f32, f32)>,
    down: Option<Hit>,
    drag_frac: Option<f32>,

    // buttons, sliders and small effects of the music tab
    btn: [Btn; HV],
    sl: [Slider; 2],
    /// bubble of a slider: place (DIP from the left of the slider) and the fraction under the pointer
    tip: [(f32, f32); 2],
    glyph_playing: bool,
    pause_a: Tween,
    pause_s: Tween,
    play_a: Tween,
    play_s: Tween,
    nudge: [Nudge; 2],
    title_pop: Tween,
    cover_pop: Tween,

    // the lyrics: the card, and where the player is (shift in DIP, size factor), how the card is (shift, opacity), the look of the button
    lyr: LyrView,
    lyr_on: bool,
    lyr_save: Option<bool>,
    lyr_req: Option<LyrRequest>,
    pl_dx: Tween,
    pl_k: Tween,
    card_dx: Tween,
    card_a: Tween,
    lyr_btn: Tween,
    card: Option<Pixmap>,
    card_s: u32,
    card_rev: u32,
    player: Option<(u64, Pixmap)>,

    // the light of the rim follows the pointer
    light: (f32, f32),
    rim_dir: (f32, f32),
    rim: compose::RimCache,
    light_at: f32,
    light_dirty: bool,

    cmds: Vec<Cmd>,
    dirty: bool,
    busy: bool,
    last_key: u64,
    stats: RenderStats,
}

const RIM_DEFAULT: (f32, f32) = (-0.7071, -0.7071);
const LIGHT_DEFAULT: (f32, f32) = (-0.55, -0.83);

/// The colour of the open tab on the light glass: the accent, darkened until it reads there; a grey or white accent gives
/// the blue of iOS.
fn tab_ink(accent: [u8; 3]) -> [u8; 3] {
    let f = |v: u8| v as f32 / 255.0;
    let (h, sat, mut v) = theme::rgb_to_hsv(f(accent[0]), f(accent[1]), f(accent[2]));
    if sat < 0.3 || v < 0.3 {
        return [0, 86, 200];
    }
    let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    loop {
        let (r, g, b) = theme::hsv_to_rgb(h, sat, v);
        if 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b) <= 0.08 || v < 0.25 {
            return [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8];
        }
        v *= 0.95;
    }
}

/// The colour of the open tab on a dark strip: the accent, made light; a grey or white accent gives white.
fn tab_ink_light(accent: [u8; 3]) -> [u8; 3] {
    let f = |v: u8| v as f32 / 255.0;
    let (h, sat, v) = theme::rgb_to_hsv(f(accent[0]), f(accent[1]), f(accent[2]));
    if sat < 0.3 || v < 0.3 {
        return [255, 255, 255];
    }
    let (r, g, b) = theme::hsv_to_rgb(h, sat.min(0.55), 1.0);
    [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
}

/// The mean brightness (0..1) of a part of an opaque RGBA picture.
fn luma_of(p: &Pixmap, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let (mut sum, mut n) = (0u64, 0u64);
    for y in (y0..y1.min(p.height())).step_by(3) {
        for x in (x0..x1.min(p.width())).step_by(5) {
            let c = &p.data()[((y * p.width() + x) * 4) as usize..][..3];
            sum += 77 * c[0] as u64 + 150 * c[1] as u64 + 29 * c[2] as u64;
            n += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        sum as f32 / (n as f32 * 256.0 * 255.0)
    }
}

/// The cross of the close button: `d` = half of its size, in pixels.
fn cross(pm: &mut Pixmap, cx: f32, cy: f32, d: f32, color: [u8; 4], width: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - d, cy - d);
    pb.line_to(cx + d, cy + d);
    pb.move_to(cx + d, cy - d);
    pb.line_to(cx - d, cy + d);
    if let Some(p) = pb.finish() {
        stroke(pm, &p, color, width, true, None);
    }
}

fn pm(w: u32, h: u32) -> Pixmap {
    Pixmap::new(w.max(1), h.max(1)).expect("pixmap")
}

fn cover_pix(c: &Cover, size: u32) -> Option<Pixmap> {
    let img = image::RgbaImage::from_raw(c.w as u32, c.h as u32, c.rgba.clone())?;
    let r = image::imageops::resize(&img, size, size, image::imageops::FilterType::Triangle);
    let mut p = Pixmap::new(size, size)?;
    for (d, s) in p.data_mut().chunks_exact_mut(4).zip(r.as_raw().chunks_exact(4)) {
        d[0] = s[0];
        d[1] = s[1];
        d[2] = s[2];
        d[3] = 255;
    }
    Some(p)
}

fn fmt_time(ms: f32) -> String {
    let s = (ms.max(0.0) / 1000.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The soft shadow of the cover, drawn once: a rounded square blurred (the blur reaches 24 px).
fn make_cover_shadow(s: f32) -> Option<Pixmap> {
    let pad = (26.0 * s).ceil();
    let side = (176.0 * s + 2.0 * pad) as u32;
    let mut p = Pixmap::new(side, side)?;
    let path = rrect(pad, pad, 176.0 * s, 176.0 * s, 28.0 * s)?;
    fill(&mut p, &path, [0, 0, 0, 255], None);
    blur_alpha(&mut p, (8.0 * s).round().max(1.0) as usize);
    Some(p)
}

fn q(v: f32) -> i32 {
    (v * 512.0).round() as i32
}

impl App {
    /// `screen` = the primary monitor (x, y, width, height) in physical pixels, `scale` = dpi / 96.
    pub fn new(mut fonts: Fonts, scale: f32, screen: (i32, i32, i32, i32)) -> App {
        // tabs: buttons with 9 px of padding, 2 px apart, centred
        let widths: Vec<f32> = TABS.iter().map(|t| fonts.measure(t, TAB_FONT, true)).collect();
        let total: f32 = widths.iter().map(|w| w + 18.0 + 2.0).sum();
        let mut x = (PANEL_W - total) / 2.0;
        let mut tabs = Vec::new();
        for w in &widths {
            tabs.push((x, w + 18.0));
            x += w + 18.0 + 2.0;
        }
        let lyr_w = 12.0 + 14.0 + 7.0 + fonts.measure("Текст", 11.5, true) + 13.0;
        let clip = ClipView::new(&mut fonts);
        let sites = SitesView::new(&mut fonts);
        let shelf = ShelfView::new(&mut fonts);
        let weather = WeatherView::new(&mut fonts);
        let first = tabs[TAB_MUSIC];
        let mut tab_a = [Tween::new(0.0); 10];
        tab_a[TAB_MUSIC].set(1.0);
        let mut look = LookView::new();
        look.prepare(&mut fonts);
        let mut more = MoreView::new();
        more.prepare(&mut fonts);
        let mut timer_view = TimerView::new();
        timer_view.prepare(&mut fonts);
        let mut a = App {
            fonts,
            scale,
            screen,
            tabs,
            lyr_w,
            tab: TAB_MUSIC,
            tab_a,
            lens_x: Spring::new(first.0 + first.1 / 2.0),
            lens_w: Spring::new(first.1),
            lift: Spring::new(0.0),
            lens_hold: 0.0,
            lens_from: 0.0,
            lens_drag: false,
            strip: None,
            bar: None,
            lens_src: None,
            bar_dark: true,
            sec_a: Tween::new(1.0),
            sec_dy: Tween::new(0.0),
            gone: Vec::new(),
            gone_a: Tween::new(0.0),
            sys: SysView::new(),
            snd: SoundView::new(),
            look,
            look_save: false,
            grab: None,
            more,
            more_save: false,
            requests: Vec::new(),
            timer: Timer::new(),
            timer_view,
            timer_shown: (None, "", false),
            tab_before: TAB_MUSIC,
            watch: None,
            press_outside: None,
            esc_for_field: false,
            glass_stale: false,
            glass_at: 0.0,
            mix_cmds: Vec::new(),
            todo: TodoView::new(),
            todo_save: false,
            clip_out: None,
            beep: None,
            clip,
            pins_save: false,
            sites,
            sites_save: false,
            open_out: None,
            icon_req: Vec::new(),
            paste_req: false,
            shelf,
            shelf_save: false,
            open_path: None,
            drag_path: None,
            pic_req: Vec::new(),
            screen_req: None,
            drop_at: None,
            dragging_out: false,
            press_at: (0.0, 0.0),
            close_in: None,
            weather,
            wx_req: None,
            city_req: None,
            cities_save: false,
            dim: None,
            dlg_card: None,
            sys_key: 0,
            tab_pix: None,
            lyrbtn: None,
            phase: Phase::Collapsed,
            t_phase: 0.0,
            w: Spring::new(PILL_W),
            h: Spring::new(PILL_H),
            r: Spring::new(PILL_H / 2.0),
            clock: 0.0,
            expanded: false,
            big: false,
            bd: Tween::new(0.0),
            tint: Tween4::new([18.0, 18.0, 22.0, 234.0]),
            wash: Tween::new(0.0),
            wash_rgb: [242.0, 242.0, 242.0],
            content: Tween::new(0.0),
            content_dy: Tween::new(0.0),
            compact: Tween::new(1.0),
            sweep_x: Tween::new(-260.0),
            sweep_a: Tween::new(0.0),
            media: MediaState::default(),
            pos_base: 0.0,
            pos_clock: 0.0,
            cover_big: None,
            cover_small: None,
            cover_tint: None,
            volume: 0.5,
            vol_disp: Tween::new(0.5),
            muted: false,
            volume_known: false,
            pill: Pill::new(),
            pill_hover: false,
            pill_bare: true,
            pill_pressed: false,
            glass: None,
            live: None,
            live_id: 0,
            live_next: None,
            live_glass: None,
            live_soft: None,
            frame_ms: 0.0,
            shade: None,
            live_luma: 0.5,
            strip_stale: false,
            strip_at: -1.0,
            strip_epoch: 0,
            cache: None,
            panel: None,
            cover_shadow: None,
            cover_id: 0,
            glass_id: 0,
            pending: None,
            asked: None,
            pointer: None,
            down: None,
            drag_frac: None,
            btn: [Btn::new(); HV],
            sl: [Slider::new(); 2],
            tip: [(0.0, 0.0); 2],
            glyph_playing: false,
            pause_a: Tween::new(0.0),
            pause_s: Tween::new(0.55),
            play_a: Tween::new(1.0),
            play_s: Tween::new(1.0),
            nudge: [Nudge::default(); 2],
            title_pop: Tween::new(1.0),
            cover_pop: Tween::new(1.0),
            lyr: LyrView::new(),
            lyr_on: true,
            lyr_save: None,
            lyr_req: None,
            pl_dx: Tween::new(0.0),
            pl_k: Tween::new(1.0),
            card_dx: Tween::new(0.0),
            card_a: Tween::new(1.0),
            lyr_btn: Tween::new(1.0),
            card: None,
            card_s: 0,
            card_rev: 0,
            player: None,
            light: LIGHT_DEFAULT,
            rim_dir: RIM_DEFAULT,
            rim: Default::default(),
            light_at: 0.0,
            light_dirty: false,
            cmds: Vec::new(),
            dirty: true,
            busy: false,
            last_key: 0,
            stats: RenderStats::default(),
        };
        a.tune_all(0.38, 0.8);
        a
    }

    // ------------------------------------------------------------------ input from the platform

    pub fn set_media(&mut self, m: MediaState) {
        if m == self.media {
            return;
        }
        let was_active = self.media.active;
        let changed_track = m.title != self.media.title || m.artist != self.media.artist;
        self.pos_base = m.position_ms as f32;
        self.pos_clock = self.clock;
        self.media = m;
        self.pill.set_music(&mut self.fonts, self.media.active, &self.media.title, &self.media.artist);
        if changed_track {
            self.title_pop.set(0.0);
            self.title_pop.go(1.0, 0.24, Ease::CubicOut);
        }
        let anim = self.phase == Phase::Open;
        self.sync_glyph(anim);
        if was_active != self.media.active {
            self.retint(0.32, false);
            self.rewash();
        }
        self.dirty = true;
    }

    /// A cover found on the internet for a track the player gave none for; by now another track may be playing.
    pub fn set_net_cover(&mut self, title: &str, artist: &str, c: Cover) {
        if self.media.title == title && self.media.artist == artist && self.cover_big.is_none() {
            self.set_cover(Some(c));
        }
    }

    pub fn has_cover(&self) -> bool {
        self.cover_big.is_some()
    }

    pub fn set_cover(&mut self, c: Option<Cover>) {
        let s = self.scale;
        self.cover_id = self.cover_id.wrapping_add(1);
        match c {
            Some(c) => {
                self.cover_big = cover_pix(&c, (176.0 * s).round() as u32);
                self.cover_small = cover_pix(&c, (22.0 * s).round() as u32);
                self.cover_tint = theme::tint_from_rgba(&c.rgba, c.w, c.h);
                self.cover_pop.set(0.0);
                self.cover_pop.go(1.0, 0.30, Ease::CubicOut);
            }
            None => {
                self.cover_big = None;
                self.cover_small = None;
                self.cover_tint = None;
            }
        }
        self.retint(0.32, false);
        self.rewash();
        self.dirty = true;
    }

    /// The system volume (and whether it is muted). A change made elsewhere (keys, another program) shows the volume bar in the pill.
    pub fn set_volume(&mut self, v: f32, muted: bool) {
        if self.down == Some(Hit::Vol) || self.snd.dragging_master() {
            return;
        }
        let v = v.clamp(0.0, 1.0);
        if (v - self.volume).abs() > 0.004 || muted != self.muted {
            let flash = self.volume_known && matches!(self.phase, Phase::Collapsed | Phase::Wait);
            self.volume = v;
            // a change made elsewhere (keys, another program): the slider of the open panel glides there
            if self.volume_known && self.phase == Phase::Open {
                self.vol_disp.go(v, 0.17, Ease::CubicOut);
            } else {
                self.vol_disp.set(v);
            }
            self.muted = muted;
            self.pill.show_volume(v, muted, flash);
            self.dirty = true;
        }
        self.volume_known = true;
    }

    /// Local time (the platform calls it about once a second).
    /// The user's choice at the start: lyrics on or off (no animation).
    pub fn set_lyrics_on(&mut self, on: bool) {
        self.lyr_on = on;
        self.snap_lyr_layout();
        self.dirty = true;
    }

    pub fn lyrics_on(&self) -> bool {
        self.lyr_on
    }

    /// A question for the internet thread: the text of the song that plays now.
    pub fn take_lyrics_request(&mut self) -> Option<LyrRequest> {
        self.lyr_req.take()
    }

    /// Set when the user pressed "Текст": the new choice has to be saved.
    pub fn take_lyrics_setting(&mut self) -> Option<bool> {
        self.lyr_save.take()
    }

    /// The answer of the internet thread.
    pub fn set_lyrics(&mut self, r: LyrResult) {
        self.lyr.receive(&mut self.fonts, r);
        self.dirty = true;
    }

    /// The "Система" tab is open: the platform has to read the load of the system (once a second). It costs nothing otherwise.
    pub fn sys_wanted(&self) -> bool {
        self.tab == TAB_SYS && matches!(self.phase, Phase::Opening | Phase::Open)
    }

    /// A reading of the load of the system (it is dropped if the tab is not open any more).
    pub fn set_sys(&mut self, s: SysSample) {
        if self.sys_wanted() {
            self.sys.receive(&s);
            self.dirty = true;
        }
    }

    /// The "Звук" tab is open: the platform has to list the programs that make sound (every 700 ms). It costs nothing otherwise.
    pub fn sound_wanted(&self) -> bool {
        self.tab == TAB_SND && matches!(self.phase, Phase::Opening | Phase::Open)
    }

    /// The list of programs that make sound (it is dropped if the tab is not open any more).
    pub fn set_mix(&mut self, items: Vec<MixItem>) {
        if self.sound_wanted() {
            self.snd.receive(&items);
            self.dirty = true;
        }
    }

    /// What the user did with the sliders and mute buttons of the programs.
    pub fn take_mix_commands(&mut self) -> Vec<MixCmd> {
        std::mem::take(&mut self.mix_cmds)
    }

    // ------------------------------------------------------------------ the tab "Дела"

    /// The local time (once a second): the nearest event, the reminders ("Через 5 мин · Созвон" in the pill, a sound).
    pub fn set_now(&mut self, n: Now) {
        let due = self.todo.set_now(n);
        for r in due {
            self.pill.flash_event(&r.text, 7.0);
            self.beep = Some(r.now);
        }
        self.weather.set_clock(n.mins * 60_000 + n.secs as i64 * 1000);
        self.apply_todo();
        if self.tab == TAB_TODO {
            self.dirty = true;
        }
    }

    /// The saved tasks and events (the text of the two files), once at the start.
    pub fn load_todo(&mut self, todos: &str, events: &str) {
        self.todo.load(&mut self.fonts, todos, events);
    }

    /// The files of tasks and events have to be written: `(tasks, events)`.
    pub fn take_todo_save(&mut self) -> Option<(String, String)> {
        if std::mem::take(&mut self.todo_save) {
            Some((self.todo.todos_text(), self.todo.events_text()))
        } else {
            None
        }
    }

    /// A text box has the keyboard: the platform has to give it to the island window (and take it back afterwards).
    pub fn keyboard_wanted(&self) -> bool {
        self.phase == Phase::Open && ((self.tab == TAB_TODO && self.todo.wants_keyboard()) || (self.tab == TAB_CLIP && self.clip.wants_keyboard()) || (self.tab == TAB_SITES && self.sites.wants_keyboard()) || (self.tab == TAB_WEATHER && self.weather.wants_keyboard()) || (self.tab == TAB_MORE && self.more.field.has_focus()))
    }

    /// A key that is not a letter (Backspace, arrows, Enter, Ctrl+C ...).
    pub fn key_down(&mut self, k: Key, m: Mods) {
        if !self.keyboard_wanted() {
            return;
        }
        if k == Key::Escape {
            self.esc_for_field = true;
        }
        if self.tab == TAB_MORE {
            self.more.field.key(k, m);
            for o in self.more.after_key() {
                match o {
                    FieldOut::Clip(t) => self.clip_out = Some(t),
                    FieldOut::Release => self.more.field.set_focus(false),
                    FieldOut::Submit => {}
                }
            }
            self.apply_more();
            self.dirty = true;
        } else if self.tab == TAB_CLIP {
            self.clip.key_down(k, m);
            self.apply_clip();
        } else if self.tab == TAB_SITES {
            self.sites.key_down(k, m);
            self.apply_sites();
        } else if self.tab == TAB_WEATHER {
            self.weather.key_down(&mut self.fonts, k, m);
            self.apply_weather();
        } else {
            self.todo.key_down(&mut self.fonts, k, m);
            self.apply_todo();
        }
    }

    /// Typed or pasted characters.
    pub fn text_input(&mut self, s: &str) {
        if !self.keyboard_wanted() {
            return;
        }
        if self.tab == TAB_MORE {
            self.more.field.insert(s);
        } else if self.tab == TAB_CLIP {
            self.clip.text(s);
        } else if self.tab == TAB_SITES {
            self.sites.text_input(s);
        } else if self.tab == TAB_WEATHER {
            self.weather.text_input(s);
        } else {
            self.todo.text(s);
        }
        self.dirty = true;
    }

    /// The island window lost the keyboard (the user clicked into another program).
    pub fn keyboard_lost(&mut self) {
        self.todo.blur();
        self.clip.blur();
        self.sites.blur();
        self.weather.blur();
        self.more.field.set_focus(false);
        self.dirty = true;
    }

    // ------------------------------------------------------------------ the tab "Сайты"

    /// The list of sites from its file (`None` = no file yet), once at the start.
    pub fn load_sites(&mut self, text: Option<&str>) {
        self.sites.load(text);
    }

    /// The file of sites has to be written.
    pub fn take_sites_save(&mut self) -> Option<String> {
        if std::mem::take(&mut self.sites_save) {
            Some(self.sites.text())
        } else {
            None
        }
    }

    /// A site was clicked: open this address in the browser.
    pub fn take_open_url(&mut self) -> Option<String> {
        self.open_out.take()
    }

    /// Hosts whose small pictures are needed (the platform fetches them and calls `set_icon`).
    pub fn take_icon_requests(&mut self) -> Vec<String> {
        std::mem::take(&mut self.icon_req)
    }

    /// The small picture of a site (RGBA, straight), or `None` when the internet did not give one.
    pub fn set_icon(&mut self, host: &str, img: Option<(u32, u32, Vec<u8>)>) {
        self.sites.set_icon(host, img);
        if self.tab == TAB_SITES {
            self.dirty = true;
        }
    }

    /// The button "Из буфера" of the dialog wants the text of the clipboard.
    pub fn take_paste_request(&mut self) -> bool {
        std::mem::take(&mut self.paste_req)
    }

    /// The answer to `take_paste_request` (`None` = no text on the clipboard).
    pub fn paste_text(&mut self, text: Option<&str>) {
        self.sites.paste(text);
        self.dirty = true;
    }

    pub fn sites(&self) -> &SitesView {
        &self.sites
    }

    /// The files of the shelf from their file, once at the start.
    pub fn load_shelf(&mut self, text: Option<&str>) {
        self.shelf.load(text);
    }

    /// The list of the shelf has to be written.
    pub fn take_shelf_save(&mut self) -> Option<String> {
        if std::mem::take(&mut self.shelf_save) {
            Some(self.shelf.text())
        } else {
            None
        }
    }

    /// A tile was clicked: open this file.
    pub fn take_open_path(&mut self) -> Option<String> {
        self.open_path.take()
    }

    /// A tile was pulled away: the platform starts a drag with this file, and answers with `dragged_out`.
    pub fn take_drag_out(&mut self) -> Option<String> {
        self.drag_path.take()
    }

    /// Pictures of files that the platform should fetch (`set_file_pic` answers).
    pub fn take_pic_requests(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pic_req)
    }

    /// A button of the screen was pressed (the island is closing).
    pub fn take_screen_request(&mut self) -> Option<ScreenAct> {
        self.screen_req.take()
    }

    pub fn set_file_pic(&mut self, path: &str, pic: Option<FilePic>) {
        self.shelf.set_pic(path, pic);
        if self.tab == TAB_SHELF {
            self.dirty = true;
        }
    }

    pub fn shelf(&self) -> &ShelfView {
        &self.shelf
    }

    /// Files of another window are over the island (screen pixels): the closed pill swells, the drop zone lights up.
    pub fn drag_over(&mut self, sx: i32, sy: i32) {
        if self.dragging_out {
            return;
        }
        let p = Some((sx as f32, sy as f32));
        if self.drop_at != p {
            self.drop_at = p;
            self.drop_glow();
            self.dirty = true;
        }
    }

    /// The files left the island, or were dropped on it.
    pub fn drag_leave(&mut self) {
        if self.drop_at.take().is_some() {
            self.shelf.set_glow(false);
            self.dirty = true;
        }
    }

    fn drop_glow(&mut self) {
        let on = match self.drop_at {
            Some(p) if self.tab == TAB_SHELF && matches!(self.phase, Phase::Open | Phase::Opening) => {
                let (x, y) = self.local(p);
                self.shelf.in_zone(x - SEC.0, y - self.content_dy.v - SEC.1)
            }
            _ => false,
        };
        self.shelf.set_glow(on);
    }

    /// Files were dropped on the island: they go on the shelf. An open panel shows it, a closed one says so in the pill.
    pub fn drop_files(&mut self, paths: &[String]) {
        self.drag_leave();
        let paths: Vec<String> = paths.iter().filter(|p| !p.is_empty()).cloned().collect();
        let Some(first) = paths.first() else { return };
        let added = self.shelf.add(&paths);
        self.apply_shelf_quiet();
        if matches!(self.phase, Phase::Open | Phase::Opening) {
            if self.tab == TAB_SHELF {
                self.shelf.pop_in(&added);
            } else if self.tab != TAB_TIMER {
                self.set_tab(TAB_SHELF);
                self.aim_lens(TAB_SHELF);
            }
        } else {
            let n = paths.len();
            let text = if n == 1 {
                format!("На полке: {}", shelfview::file_name(first))
            } else {
                let word = if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) { "файла" } else if n % 10 == 1 && n % 100 != 11 { "файл" } else { "файлов" };
                format!("На полке: {n} {word}")
            };
            let text = if text.chars().count() > 26 { text.chars().take(25).collect::<String>() + "…" } else { text };
            self.flash_done(&text, 2.2);
        }
        self.dirty = true;
    }

    /// The drag that the platform started is over; `dropped` = some window took the file.
    pub fn dragged_out(&mut self, dropped: bool) {
        self.dragging_out = false;
        self.down = None;
        // the pointer is wherever the drag ended: the next move tells
        self.pointer = None;
        if dropped && matches!(self.phase, Phase::Open | Phase::Opening) {
            self.close_in = Some(0.15);
        }
        self.dirty = true;
    }

    /// The screenshot is taken: the file goes on the shelf, the pill says how it went.
    pub fn screenshot_done(&mut self, file: Option<&str>, on_clipboard: bool) {
        if let Some(f) = file {
            let added = self.shelf.add(&[f.to_string()]);
            self.apply_shelf_quiet();
            if self.tab == TAB_SHELF {
                self.shelf.pop_in(&added);
            }
        }
        let text = if file.is_some() { "Скриншот готов" } else if on_clipboard { "Скриншот в буфере" } else { "Не получилось" };
        self.flash_done(text, 2.4);
        self.beep = Some(false);
    }

    /// Like `apply_shelf`, but without waking the interface (it runs in every tick).
    fn apply_shelf_quiet(&mut self) {
        for e in self.shelf.take_events() {
            match e {
                ShelfEvent::Screen(a) => {
                    self.screen_req = Some(a);
                    self.collapse();
                }
                ShelfEvent::Open(p) => {
                    self.open_path = Some(p);
                    self.collapse();
                }
                ShelfEvent::DragOut(p) => {
                    self.drag_path = Some(p);
                    self.dragging_out = true;
                }
                ShelfEvent::Save => self.shelf_save = true,
                ShelfEvent::Pic(p) => self.pic_req.push(p),
            }
        }
    }

    fn apply_shelf(&mut self) {
        self.apply_shelf_quiet();
        self.dirty = true;
    }

    /// Like `apply_sites`, but without waking the interface (it runs in every tick).
    fn apply_sites_quiet(&mut self) {
        for e in self.sites.take_events() {
            match e {
                SitesEvent::Open(u) => {
                    self.open_out = Some(u);
                    self.collapse();
                }
                SitesEvent::Save => self.sites_save = true,
                SitesEvent::Paste => self.paste_req = true,
                SitesEvent::Clip(t) => self.clip_out = Some(t),
                SitesEvent::Icon(h) => self.icon_req.push(h),
            }
        }
    }

    fn apply_sites(&mut self) {
        self.apply_sites_quiet();
        self.dirty = true;
    }

    // ------------------------------------------------------------------ the tab "Погода"

    /// The saved cities from their file (`None` = no file yet), once at the start.
    pub fn load_cities(&mut self, text: Option<&str>) {
        self.weather.load(&mut self.fonts, text);
    }

    /// The file of cities has to be written.
    pub fn take_cities_save(&mut self) -> Option<String> {
        if std::mem::take(&mut self.cities_save) {
            Some(self.weather.text())
        } else {
            None
        }
    }

    /// The forecast is wanted (the platform asks the internet and calls `weather_result`). Only the newest question matters.
    pub fn take_weather_request(&mut self) -> Option<WxRequest> {
        self.wx_req.take()
    }

    /// A city is being searched (the platform asks the internet and calls `cities_result`).
    pub fn take_city_request(&mut self) -> Option<CityRequest> {
        self.city_req.take()
    }

    /// The answer to `take_weather_request`.
    pub fn weather_result(&mut self, r: WxResult) {
        self.weather.receive(&mut self.fonts, r);
        self.apply_weather_quiet();
        if self.tab == TAB_WEATHER {
            self.dirty = true;
        }
    }

    /// The answer to `take_city_request`.
    pub fn cities_result(&mut self, r: CityResult) {
        self.weather.receive_cities(r);
        self.apply_weather_quiet();
        if self.tab == TAB_WEATHER {
            self.dirty = true;
        }
    }

    pub fn weather(&self) -> &WeatherView {
        &self.weather
    }

    /// Like `apply_weather`, but without waking the interface (it runs in every tick).
    fn apply_weather_quiet(&mut self) {
        for e in self.weather.take_events() {
            match e {
                WxEvent::Request(r) => self.wx_req = Some(r),
                WxEvent::Search(r) => self.city_req = Some(r),
                WxEvent::Save => self.cities_save = true,
                WxEvent::Clip(t) => self.clip_out = Some(t),
            }
        }
    }

    fn apply_weather(&mut self) {
        self.apply_weather_quiet();
        self.dirty = true;
    }

    // ------------------------------------------------------------------ the tab "Буфер"

    /// A text appeared on the clipboard (the platform reads it): it goes to the top of the history.
    pub fn clipboard_changed(&mut self, text: &str) {
        self.clip.record(text);
        if self.tab == TAB_CLIP {
            self.dirty = true;
        }
    }

    /// The pinned texts from their file (the text of the file), once at the start.
    pub fn load_pins(&mut self, text: &str) {
        self.clip.load_pins(text);
    }

    /// The file of pinned texts has to be written.
    pub fn take_pins_save(&mut self) -> Option<String> {
        if std::mem::take(&mut self.pins_save) {
            Some(self.clip.pins_text())
        } else {
            None
        }
    }

    pub fn clip(&self) -> &ClipView {
        &self.clip
    }

    /// Like `apply_clip`, but without waking the interface (it runs in every tick).
    fn apply_clip_quiet(&mut self) {
        for e in self.clip.take_events() {
            match e {
                ClipEvent::Clip(t) => self.clip_out = Some(t),
                ClipEvent::SavePins => self.pins_save = true,
                ClipEvent::Release => {}
            }
        }
    }

    fn apply_clip(&mut self) {
        self.apply_clip_quiet();
        self.dirty = true;
    }

    /// Text for the clipboard (Ctrl+C / Ctrl+X in a text box).
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clip_out.take()
    }

    /// A reminder sound is due: `true` = the event starts now, `false` = in five minutes.
    pub fn take_beep(&mut self) -> Option<bool> {
        self.beep.take()
    }

    /// Like `apply_todo`, but without waking the interface (it runs in every tick).
    fn apply_todo_quiet(&mut self) {
        for e in self.todo.take_events() {
            match e {
                TodoEvent::Save => self.todo_save = true,
                TodoEvent::Clip(t) => self.clip_out = Some(t),
                TodoEvent::Release => {}
            }
        }
    }

    fn apply_todo(&mut self) {
        for e in self.todo.take_events() {
            match e {
                TodoEvent::Save => self.todo_save = true,
                TodoEvent::Clip(t) => self.clip_out = Some(t),
                TodoEvent::Release => {}
            }
        }
        self.dirty = true;
    }

    /// The volume of Windows as the "Звук" tab shows it.
    fn master(&self) -> Master {
        Master { frac: self.vol_disp.v, vol: self.volume, muted: self.muted }
    }

    /// The pointer in the section of the tab (DIP).
    fn snd_local(&self) -> Option<(f32, f32)> {
        self.pointer.map(|p| {
            let (x, y) = self.local(p);
            (x - SEC.0, y - SEC.1)
        })
    }

    /// The new volume of Windows, set by the user (a slider, the wheel): it is sent on, and a muted Windows is un-muted.
    fn set_master(&mut self, v: f32, glide: bool) {
        let v = v.clamp(0.0, 1.0);
        if (v - self.volume).abs() > 0.0005 {
            self.volume = v;
            if glide {
                self.vol_disp.go(v, 0.17, Ease::CubicOut);
            } else {
                self.vol_disp.set(v);
            }
            self.cmds.push(Cmd::Volume(v));
        }
        if self.muted && v > 0.0 {
            self.cmds.push(Cmd::ToggleMute);
            self.muted = false;
        }
        self.dirty = true;
    }

    /// What the "Звук" tab wants done.
    fn apply_snd(&mut self) {
        for e in self.snd.take_events() {
            match e {
                SndEvent::Master(v, glide) => self.set_master(v, glide),
                SndEvent::ToggleMute => {
                    self.cmds.push(Cmd::ToggleMute);
                    self.muted = !self.muted;
                }
                SndEvent::Mix(c) => self.mix_cmds.push(c),
            }
        }
        self.dirty = true;
    }

    pub fn set_clock(&mut self, c: Clock) {
        if self.pill.set_clock(c) {
            self.dirty = true;
        }
    }

    /// The battery, `None` on a PC without one.
    pub fn set_battery(&mut self, b: Option<Battery>) {
        if self.pill.set_battery(b) {
            self.dirty = true;
        }
        // a plug-in sign is a reason to wake up
        self.dirty = true;
    }

    /// Seconds left on a timer (`None` = no timer): the pill shows it.
    pub fn set_timer(&mut self, secs: Option<u32>) {
        self.pill.set_timer(secs);
        self.dirty = true;
    }

    /// The pill shows a green check and `text` for `secs` seconds.
    pub fn flash_done(&mut self, text: &str, secs: f32) {
        self.pill.flash_done(&mut self.fonts, text, secs);
        self.dirty = true;
    }

    /// The pill shows a bell and `text` for `secs` seconds.
    pub fn flash_event(&mut self, text: &str, secs: f32) {
        self.pill.flash_event(text, secs);
        self.dirty = true;
    }

    pub fn pill_options(&self) -> pill::Options {
        self.pill.opts
    }

    pub fn set_pill_options(&mut self, o: pill::Options) {
        self.pill.set_options(&mut self.fonts, o);
        self.dirty = true;
    }

    /// The middle of a tab on the screen (physical pixels), for tests and the preview.
    pub fn tab_point(&self, i: usize) -> (i32, i32) {
        let s = self.scale;
        let (cx, top) = self.anchor();
        let (tx, tw) = self.tabs[i];
        ((cx - PANEL_W * s / 2.0 + (tx + tw / 2.0) * s).round() as i32, (top + (TAB_Y + TAB_H / 2.0) * s).round() as i32)
    }

    /// A point of the section of a tab (DIP from its top left corner) on the screen (physical pixels), for tests and the preview.
    pub fn section_point(&self, p: (f32, f32)) -> (i32, i32) {
        let s = self.scale;
        let (cx, top) = self.anchor();
        ((cx - PANEL_W * s / 2.0 + (SEC.0 + p.0) * s).round() as i32, (top + (SEC.1 + p.1) * s).round() as i32)
    }

    /// The tab "Звук" as the island knows it (for tests and the preview).
    pub fn sound(&self) -> &SoundView {
        &self.snd
    }

    /// The tab "Дела" as the island knows it (for tests and the preview).
    pub fn todo(&self) -> &TodoView {
        &self.todo
    }

    /// Which tab is open (0 = "Музыка").
    pub fn tab(&self) -> usize {
        self.tab
    }

    /// The contents of the tab that was left are still fading out; a live picture waits for the change of tabs to end.
    #[cfg(test)]
    pub fn changing(&self) -> (bool, bool) {
        (!self.gone.is_empty(), self.live_next.is_some())
    }

    pub fn take_stats(&mut self) -> RenderStats {
        std::mem::take(&mut self.stats)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn take_commands(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.cmds)
    }

    pub fn take_backdrop_request(&mut self) -> Option<BackdropRequest> {
        let r = self.pending.take();
        if r.is_some() {
            self.asked = r.clone();
        }
        r
    }

    /// The raw grab (BGRA, `w * h`) of the area that `take_backdrop_request` asked for.
    pub fn provide_backdrop(&mut self, raw_bgra: &[u8], w: usize, h: usize) {
        if self.phase != Phase::Wait {
            return;
        }
        // where pictures of the screen keep coming, this one stands in for the next of them: the glass of every frame is
        // made from the last picture, and that is the one of the pill, too small for the panel
        if let (true, Some(r)) = (self.live.is_some(), &self.asked) {
            let pic = LivePic { x: r.x, y: r.y, w, h, bgra: raw_bgra.to_vec() };
            self.provide_live(pic);
            if self.phase != Phase::Wait {
                return;
            }
        }
        let hole = self.asked.as_ref().map(|r| (r.hole.0.max(0) as usize, r.hole.1.max(0) as usize, r.hole.2.max(0) as usize, r.hole.3.max(0) as usize));
        self.grab = Some(Grab { raw: raw_bgra.to_vec(), w, h, hole });
        self.build_glass();
        self.begin_open();
    }

    /// The grab did not work: open without glass (the tint alone, a little see-through).
    pub fn backdrop_failed(&mut self) {
        if self.phase == Phase::Wait {
            self.grab = None;
            self.glass = None;
            self.glass_id = self.glass_id.wrapping_add(1);
            self.begin_open();
        }
    }

    // ------------------------------------------------------------------ live glass

    /// The glass follows the screen under the island: it is on, and pictures of the screen are coming.
    fn live_on(&self) -> bool {
        self.look.look.glass && self.live.is_some()
    }

    /// Where the platform has to watch the screen (x, y, width, height in physical pixels). `None` = nowhere: the glass
    /// is off.
    pub fn live_area(&self) -> Option<(i32, i32, i32, i32)> {
        if !self.look.look.glass {
            return None;
        }
        let s = self.scale;
        let (cx, top) = self.anchor();
        let tall = self.big || self.phase != Phase::Collapsed;
        let (w, h) = if tall { (PANEL_W * s, PANEL_H * s) } else { (self.w.x.max(self.w.target) * s, self.h.x.max(self.h.target) * s) };
        // room for what the edge of the glass pulls in
        let m = liveglass::reach(h, s).ceil();
        let (sx, sy, sw, sh) = self.screen;
        // whole steps of 16 and 8 pixels, so that a swelling pill does not resize the magnifier at every frame
        let w = ((w + 2.0 * m) / 16.0).ceil() as i32 * 16;
        let x0 = (cx.round() as i32 - w / 2).max(sx);
        let y0 = ((top - m).floor() as i32).max(sy);
        let h = ((top + h + m).ceil() as i32 - y0 + 7) / 8 * 8;
        Some((x0, y0, w.min(sx + sw - x0), h.min(sy + sh - y0)))
    }

    /// How often the picture may change (ms). The pill follows the screen at once. So does the open panel while drawing
    /// it leaves half of the time free: 60 times a second on a quick computer, 30 at the least.
    pub fn live_pace(&self) -> u32 {
        if self.big || self.phase != Phase::Collapsed {
            ((2.0 * self.frame_ms).ceil() as u32).clamp(16, 33)
        } else {
            16
        }
    }

    /// The panel is opening or closing. It does so over the picture it has: new ones would only cost time.
    pub fn springing(&self) -> bool {
        matches!(self.phase, Phase::Opening | Phase::Closing) || (self.phase == Phase::Collapsed && self.big)
    }

    /// The live glass is given up: the platform has no pictures without the island in them.
    pub fn drop_live(&mut self) {
        self.live_next = None;
        if self.live.take().is_some() {
            self.live_glass = None;
            self.live_soft = None;
            self.collapse();
            self.retint(0.2, false);
            self.rewash();
            self.dirty = true;
        }
    }

    /// A new picture of the screen under the island (the island itself is not in it).
    pub fn provide_live(&mut self, pic: LivePic) {
        if !self.look.look.glass {
            return;
        }
        // drawing the glass of the whole panel from a new picture takes several frames' worth of time: in the middle of a
        // change of tabs that shows as a stutter, so the picture waits until the change is over (under half a second)
        if self.live.is_some() && self.switching() {
            self.live_next = Some(pic);
            return;
        }
        self.live_next = None;
        let first = self.live.is_none();
        self.live = Some(pic);
        self.live_id = self.live_id.wrapping_add(1);
        self.strip_stale = true;
        self.follow_light();
        if first {
            // the tint and the colour of the song are lighter over live glass
            self.retint(0.2, false);
            self.rewash();
        }
        if self.phase == Phase::Wait && self.live.as_ref().is_some_and(|p| p.covers(&self.panel_area())) {
            self.grab = None;
            self.glass = None;
            self.glass_id = self.glass_id.wrapping_add(1);
            self.begin_open();
        }
        self.dirty = true;
    }

    /// The open panel on the screen.
    fn panel_area(&self) -> Area {
        let s = self.scale;
        let (cx, top) = self.anchor();
        Area { x: cx - PANEL_W * s / 2.0, y: top, w: PANEL_W * s, h: PANEL_H * s, r: PANEL_R * s }
    }

    /// The tint follows the brightness under the island (where it is, or is opening to).
    fn follow_light(&mut self) {
        let a = if self.expanded || self.phase == Phase::Wait {
            self.panel_area()
        } else {
            let s = self.scale;
            let (cx, top) = self.anchor();
            let (w, h) = (self.w.target * s, self.h.target * s);
            Area { x: cx - w / 2.0, y: top, w, h, r: h / 2.0 }
        };
        let Some(l) = self.live.as_ref().and_then(|p| p.luma(&a)) else { return };
        // small changes are not worth moving the tint
        if (l - self.live_luma).abs() > 0.035 {
            self.live_luma = l;
            self.retint(0.18, false);
        }
    }

    /// The live glass for the shape `a` (screen pixels), made again when the picture or the shape changed.
    fn ensure_live_glass(&mut self, a: Area) {
        use std::hash::{Hash, Hasher};
        let Some(pic) = &self.live else { return };
        let q4 = |v: f32| (v * 4.0).round() as i32;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.live_id, self.look.look.refract, self.scale.to_bits(), q4(a.x), q4(a.y), q4(a.w), q4(a.h), q4(a.r)).hash(&mut h);
        let key = h.finish();
        if matches!(&self.live_glass, Some((k, ..)) if *k == key) {
            return;
        }
        // the picture does not have the whole shape yet (the pill swelled): the glass of a moment ago stays
        if self.live_glass.is_some() && !pic.covers(&a) {
            return;
        }
        if let Some(g) = liveglass::make_kept(pic, self.live_id, &mut self.live_soft, &a, self.scale, self.look.look.refract) {
            self.live_glass = Some((key, a, g));
        }
    }

    /// Makes the picture of the glass from the grab, as the settings say: the lens, plain frosted glass or nothing.
    fn build_glass(&mut self) {
        self.glass_id = self.glass_id.wrapping_add(1);
        let l = self.look.look;
        self.glass = if l.glass { self.grab.as_ref().and_then(|g| make_glass(g, self.scale, l.refract)) } else { None };
        self.dirty = true;
    }

    // ------------------------------------------------------------------ the tab "Вид"

    /// The settings of the look from the file (`get` returns the value of a name).
    pub fn load_look(&mut self, get: impl Fn(&str) -> Option<String>) {
        self.look.load(Look::parse(get));
        self.pill_look();
        self.retint(0.0, false);
        self.rewash();
        self.dirty = true;
    }

    /// The settings file has to be written: `name, value` pairs.
    pub fn take_look_save(&mut self) -> Option<Vec<(&'static str, String)>> {
        if std::mem::take(&mut self.look_save) {
            Some(self.look.look.pairs())
        } else {
            None
        }
    }

    // ------------------------------------------------------------------ the tab "Ещё" and the timer

    /// The settings of this tab from the settings file, once at the start.
    pub fn load_more(&mut self, get: impl Fn(&str) -> Option<String>) {
        self.more.load(Prefs::parse(get));
        self.pill_prefs();
    }

    /// The settings file has to be written: `name, value` pairs.
    pub fn take_more_save(&mut self) -> Option<Vec<(&'static str, String)>> {
        if std::mem::take(&mut self.more_save) {
            Some(self.more.prefs.pairs())
        } else {
            None
        }
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn prefs(&self) -> &Prefs {
        &self.more.prefs
    }

    /// The colour, the glass and the transparency as the side drawer takes them over.
    pub fn drawer_look(&self) -> DrawerLook {
        let l = self.look.look;
        DrawerLook {
            base: l.theme_color().or(self.cover_tint.filter(|_| self.media.active)),
            accent: l.accent,
            glass: l.glass,
            alpha: l.alpha,
            refract: l.refract,
            hide_full: self.more.prefs.hide_full,
        }
    }

    /// The tab "Ещё" (for tests and the preview).
    pub fn more(&self) -> &MoreView {
        &self.more
    }

    pub fn timer_view(&self) -> &TimerView {
        &self.timer_view
    }

    pub fn timer(&self) -> &Timer {
        &self.timer
    }

    /// Does the island start with Windows (the registry knows).
    pub fn set_autostart(&mut self, on: bool) {
        self.more.set_autostart(on);
        self.dirty = true;
    }

    /// The hotkey could not be registered: another program has it.
    pub fn set_hotkey_busy(&mut self, busy: bool) {
        self.more.set_hotkey_busy(busy);
        self.dirty = true;
    }

    /// The calendar by link: its events, or `None` when it could not be loaded.
    pub fn ics_loaded(&mut self, events: Option<Vec<IcsEvent>>) {
        if self.more.prefs.ics_url.is_empty() {
            return;
        }
        match events {
            Some(list) => {
                self.more.set_info(&format!("Подключено. Событий на 45 дней вперёд: {}", list.len()), false);
                self.todo.set_imported(list.into_iter().map(|e| (e.t, e.name, e.all_day)).collect());
                self.apply_todo();
            }
            None => self.more.set_info("Не удалось загрузить календарь. Проверь ссылку и интернет", true),
        }
        self.dirty = true;
    }

    /// Opens the panel without a click on it (the tray, the hotkey).
    pub fn show(&mut self) {
        if self.phase == Phase::Collapsed {
            self.request_open();
        }
    }

    /// The hotkey: open, or close what is open.
    pub fn toggle(&mut self) {
        match self.phase {
            Phase::Collapsed => self.show(),
            Phase::Open | Phase::Opening => self.collapse(),
            _ => {}
        }
    }

    /// The parts of the pill follow the switches.
    fn pill_prefs(&mut self) {
        let p = &self.more.prefs;
        let mut o = self.pill.opts;
        o.equalizer = p.equalizer;
        o.charge_alerts = p.charge;
        o.hover_clock = p.hover_clock;
        self.set_pill_options(o);
    }

    fn apply_more(&mut self) {
        for e in self.more.take_events() {
            match e {
                MoreEvent::Start(secs) => {
                    self.timer.start(secs);
                    self.sync_timer();
                    self.collapse();
                }
                MoreEvent::StartPomo => {
                    self.timer.start_pomo();
                    self.sync_timer();
                    self.collapse();
                }
                MoreEvent::Backup => {
                    self.requests.push(Request::Backup);
                    self.collapse();
                }
                MoreEvent::Restore => {
                    self.requests.push(Request::Restore);
                    self.collapse();
                }
                MoreEvent::Quit => self.requests.push(Request::Quit),
                MoreEvent::Update => {
                    self.open_out = Some(UPDATES_URL.to_string());
                    self.collapse();
                }
                MoreEvent::Autostart(on) => self.requests.push(Request::Autostart(on)),
                MoreEvent::Pill => self.pill_prefs(),
                MoreEvent::HideFull => self.requests.push(Request::HideFull),
                MoreEvent::Hotkey => self.requests.push(Request::Hotkey),
                MoreEvent::Ics => {
                    // the events of the old link go at once
                    self.todo.set_imported(Vec::new());
                    self.apply_todo();
                    self.requests.push(Request::Ics);
                }
                MoreEvent::Save => self.more_save = true,
            }
        }
        self.dirty = true;
    }

    /// The pill, the big digits and the dots of the pomodoro follow the timer.
    fn sync_timer(&mut self) {
        let secs = self.timer.secs();
        let shown = (secs, self.timer.prefix(), self.timer.paused());
        self.more.set_rounds(self.timer.rounds());
        if shown == self.timer_shown {
            return;
        }
        self.timer_shown = shown;
        self.pill.set_timer_prefix(shown.1);
        self.pill.set_timer(secs);
        if let Some(secs) = secs {
            let (title, rest) = self.timer.title();
            self.timer_view.set(secs, &title, rest, shown.2);
        }
        self.dirty = true;
    }

    fn step_timer(&mut self, dt: f32) {
        if let Some(e) = self.timer.step(dt) {
            if let TimerEvent::Done(text) = e {
                self.sync_timer();
                self.flash_done(text, 2.8);
                self.beep = Some(false);
                self.collapse();
            }
        }
        if self.timer.running() || self.timer_shown.0.is_some() {
            self.sync_timer();
        }
    }

    /// The picture behind the panel is there (for tests).
    pub fn has_glass(&self) -> bool {
        self.glass.is_some() || self.live_on()
    }

    /// The tab "Вид" as the island knows it (for tests and the preview).
    pub fn look(&self) -> &LookView {
        &self.look
    }

    /// The texts and the colour of the pill follow the settings.
    fn pill_look(&mut self) {
        let l = self.look.look;
        let mut o = self.pill.opts;
        o.music_text = l.music_text;
        o.idle_text = l.idle_text;
        self.pill.set_options(&mut self.fonts, o);
        self.pill.set_accent(l.accent);
    }

    fn apply_look(&mut self) {
        let events = self.look.take_events();
        if events.is_empty() {
            return;
        }
        let open = matches!(self.phase, Phase::Opening | Phase::Open);
        for e in events {
            match e {
                LookEvent::Tint(dur) => {
                    self.pill.set_accent(self.look.look.accent);
                    self.retint(dur, false);
                    self.rewash();
                }
                LookEvent::Glass => {
                    if self.look.look.glass {
                        if open {
                            self.build_glass();
                            self.bd.set(0.0);
                            self.bd.go(1.0, 0.26, Ease::Linear);
                        }
                    } else {
                        self.live = None;
                        self.live_next = None;
                        self.live_glass = None;
                        self.live_soft = None;
                        self.bd.go(0.0, 0.16, Ease::Linear);
                    }
                    self.retint(0.26, false);
                    self.rewash();
                }
                LookEvent::Refract => {
                    if open {
                        self.glass_stale = true;
                        self.strip_stale = true;
                    }
                }
                // the pictures of the strip with the tabs have the settings in their keys: they are drawn again by themselves
                LookEvent::Bar => {}
                LookEvent::Pill => self.pill_look(),
                LookEvent::Save => self.look_save = true,
            }
        }
        self.dirty = true;
    }

    pub fn pointer_move(&mut self, sx: i32, sy: i32) {
        let p = Some((sx as f32, sy as f32));
        if self.pointer == p {
            // Windows sends a move when the window moves under a still mouse: not a reason to redraw
            return;
        }
        self.pointer = p;
        self.light_dirty = true;
        self.dirty = true;
        match self.down {
            Some(Hit::Shelf(ShelfHit::Tile(id))) => {
                let far = 8.0 * self.scale;
                if (sx as f32 - self.press_at.0).abs() >= far || (sy as f32 - self.press_at.1).abs() >= far {
                    self.down = None;
                    self.shelf.drag(id);
                    self.apply_shelf();
                }
            }
            Some(Hit::Tab(_)) => self.drag_lens(),
            Some(Hit::Prog) => self.drag_progress(),
            Some(Hit::Vol) => self.drag_volume(),
            Some(Hit::More(_)) if self.more.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.more.drag_to(&mut self.fonts, x);
                }
            }
            Some(Hit::Look(_)) if self.look.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.look.drag_to(x);
                    self.apply_look();
                }
            }
            Some(Hit::Snd(_)) if self.snd.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.snd.drag_to(x);
                    self.apply_snd();
                }
            }
            Some(Hit::Todo(_)) if self.todo.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.todo.drag_to(&mut self.fonts, x);
                }
            }
            Some(Hit::Clip(_)) if self.clip.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.clip.drag_to(&mut self.fonts, x);
                }
            }
            Some(Hit::Sites(_)) if self.sites.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.sites.drag_to(&mut self.fonts, x);
                }
            }
            Some(Hit::Weather(_)) if self.weather.dragging() => {
                if let Some((x, _)) = self.snd_local() {
                    self.weather.drag_to(&mut self.fonts, x);
                }
            }
            _ => {}
        }
    }

    pub fn pointer_leave(&mut self) {
        self.pointer = None;
        self.dirty = true;
    }

    pub fn pointer_down(&mut self, sx: i32, sy: i32) {
        self.pointer = Some((sx as f32, sy as f32));
        self.press_at = (sx as f32, sy as f32);
        let h = self.hit();
        self.down = Some(h);
        if self.tab == TAB_MORE && !matches!(h, Hit::More(_)) {
            self.more.field.set_focus(false);
        }
        match h {
            Hit::Tab(i) => {
                // the tab opens at once (not when the button is let go), the droplet lifts off the bar and goes there; held
                // and moved along the bar, it follows the pointer
                self.lens_from = self.local((sx as f32, sy as f32)).0;
                self.lens_drag = false;
                self.set_tab(i);
                self.aim_lens(i);
            }
            Hit::More(mh) => {
                if let Some((x, _)) = self.snd_local() {
                    self.more.press(&mut self.fonts, Some(mh), x, false);
                }
            }
            Hit::Prog if self.media.active => self.drag_progress(),
            Hit::Vol => self.drag_volume(),
            Hit::Look(lh) => {
                if let Some((x, _)) = self.snd_local() {
                    self.look.press(lh, x);
                    self.apply_look();
                }
            }
            Hit::Snd(sh) => {
                if let Some((x, _)) = self.snd_local() {
                    self.snd.press(sh, x);
                    self.apply_snd();
                }
            }
            Hit::Todo(th) => {
                if let Some((x, _)) = self.snd_local() {
                    self.todo.press(&mut self.fonts, th, x, false);
                }
            }
            Hit::Clip(ch) => {
                if let Some((x, _)) = self.snd_local() {
                    self.clip.press(&mut self.fonts, ch, x, false);
                }
            }
            Hit::Sites(sh) => {
                if let Some((x, _)) = self.snd_local() {
                    self.sites.press(&mut self.fonts, sh, x, false);
                }
            }
            Hit::Weather(wh) => {
                if let Some((x, _)) = self.snd_local() {
                    self.weather.press(&mut self.fonts, wh, x, false);
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    pub fn pointer_up(&mut self, sx: i32, sy: i32) {
        self.pointer = Some((sx as f32, sy as f32));
        let h = self.hit();
        let d = self.down.take();
        self.dirty = true;
        self.snd.release();
        self.todo.release();
        self.clip.release();
        self.sites.release();
        self.weather.release();
        self.look.release();
        self.apply_look();
        self.more.release();
        if let Some(f) = self.drag_frac.take() {
            if self.media.duration_ms > 0 {
                let ms = (f * self.media.duration_ms as f32) as u64;
                self.cmds.push(Cmd::SeekMs(ms));
                self.pos_base = ms as f32;
                self.pos_clock = self.clock;
            }
            return;
        }
        if let Some(Hit::Tab(_)) = d {
            self.release_lens();
            return;
        }
        if d != Some(h) {
            return;
        }
        match h {
            Hit::Pill => self.request_open(),
            Hit::Close => self.collapse(),
            Hit::Play => {
                self.cmds.push(Cmd::TogglePlay);
                // optimistic: the real state arrives with the next snapshot
                let p = self.position_ms();
                self.media.playing = !self.media.playing;
                self.pos_base = p;
                self.pos_clock = self.clock;
                self.sync_glyph(true);
            }
            Hit::Next => {
                self.cmds.push(Cmd::Next);
                self.nudge[1].start(1.0);
            }
            Hit::Prev => {
                self.cmds.push(Cmd::Prev);
                self.nudge[0].start(-1.0);
            }
            Hit::Mute => {
                self.cmds.push(Cmd::ToggleMute);
                self.muted = !self.muted;
            }
            Hit::Lyr => self.toggle_lyrics(),
            Hit::Look(lh) => {
                self.look.click(lh);
                self.apply_look();
            }
            Hit::More(mh) => {
                self.more.click(mh);
                self.apply_more();
            }
            Hit::Timer(TimerHit::Pause) => {
                self.timer.toggle_pause();
                self.sync_timer();
            }
            Hit::Timer(TimerHit::Stop) => {
                self.timer.stop();
                self.sync_timer();
                self.collapse();
            }
            Hit::Snd(sh) => {
                self.snd.click(sh);
                self.apply_snd();
            }
            Hit::Todo(th) => {
                self.todo.click(th);
                self.apply_todo();
            }
            Hit::Clip(ch) => {
                self.clip.click(ch);
                self.apply_clip();
            }
            Hit::Sites(sh) => {
                self.sites.click(sh);
                self.apply_sites();
            }
            Hit::Shelf(sh) => {
                self.shelf.click(sh);
                self.apply_shelf();
            }
            Hit::Weather(wh) => {
                self.weather.click(&mut self.fonts, wh);
                self.apply_weather();
            }
            _ => {}
        }
    }

    /// Mouse wheel over the island = volume (one notch = 2 %).
    pub fn wheel(&mut self, notches: f32) {
        let h = self.hit();
        if h == Hit::None {
            return;
        }
        // the tab "Вид": over a slider the wheel moves it
        if self.tab == TAB_LOOK && self.phase == Phase::Open {
            if let Some((x, y)) = self.snd_local() {
                if self.look.wheel(x, y, notches) {
                    self.apply_look();
                    return;
                }
            }
        }
        // the "Звук" tab: over a slider the wheel moves it, over the list it scrolls
        if self.tab == TAB_SND && self.phase == Phase::Open {
            if let Some((x, y)) = self.snd_local() {
                if self.snd.wheel(x, y, notches, self.volume) {
                    self.apply_snd();
                    return;
                }
            }
        }
        // the "Дела" tab: over a list that is longer than its window the wheel scrolls it
        if self.tab == TAB_TODO && self.phase == Phase::Open {
            if let Some((x, y)) = self.snd_local() {
                if self.todo.wheel(x, y, notches) {
                    self.dirty = true;
                    return;
                }
            }
        }
        // the tab "Буфер": the same for the list of cards
        if self.tab == TAB_CLIP && self.phase == Phase::Open {
            if let Some((x, y)) = self.snd_local() {
                if self.clip.wheel(x, y, notches) {
                    self.dirty = true;
                    return;
                }
            }
        }
        // the tab "Полка": the tiles
        if self.tab == TAB_SHELF && self.phase == Phase::Open {
            if let Some((x, y)) = self.snd_local() {
                if self.shelf.wheel(x, y, notches) {
                    self.dirty = true;
                    return;
                }
            }
        }
        // over the text the wheel scrolls the lyrics
        if h == Hit::Panel && self.tab == TAB_MUSIC && self.lyr_on && self.phase == Phase::Open && self.lyr.has_text() {
            if let Some(p) = self.pointer {
                let (x, y) = self.local(p);
                if inside((CARD_R.0 + 1.0, CARD_R.1 + 1.0, CARD_R.2 - 2.0, CARD_R.3 - 2.0), x, y) {
                    self.lyr.wheel(notches);
                    self.dirty = true;
                    return;
                }
            }
        }
        self.volume = (self.volume + 0.02 * notches).clamp(0.0, 1.0);
        self.vol_disp.go(self.volume, 0.17, Ease::CubicOut);
        self.cmds.push(Cmd::Volume(self.volume));
        self.pill.show_volume(self.volume, self.muted, matches!(self.phase, Phase::Collapsed | Phase::Wait));
        self.dirty = true;
    }

    /// Opens the panel (the same as a click on the pill).
    pub fn open(&mut self) {
        self.request_open();
    }

    /// Closing: the contents and the glass fade first while the shape holds still, then the shape springs shut.
    pub fn collapse(&mut self) {
        match self.phase {
            Phase::Open | Phase::Opening => {
                self.todo.leave();
                self.clip.leave();
                self.sites.leave();
                self.shelf.leave();
                self.close_in = None;
                self.weather.leave();
                self.look.leave();
                self.more.leave();
                self.apply_look();
                self.phase = Phase::Closing;
                self.t_phase = 0.0;
                // the glass stays under the tint while it darkens (fading it would show the desktop twice)
                self.retint(0.12, true);
                self.content.go(0.0, 0.12, Ease::Linear);
                self.dirty = true;
            }
            Phase::Wait => {
                self.phase = Phase::Collapsed;
                self.pending = None;
                self.dirty = true;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ state

    /// A point of the screen that the island covers, open or closed (for the platform: is something over it?).
    pub fn top_point(&self) -> (i32, i32) {
        let (cx, top) = self.anchor();
        (cx.round() as i32, (top + 16.0 * self.scale).round() as i32)
    }

    /// The resolution of the screen changed: the island goes to the middle of the new one.
    pub fn set_screen(&mut self, screen: (i32, i32, i32, i32)) {
        if self.screen != screen {
            self.collapse();
            self.screen = screen;
            self.pointer = None;
        }
        self.dirty = true;
    }

    fn anchor(&self) -> (f32, f32) {
        let (sx, sy, sw, _) = self.screen;
        (sx as f32 + sw as f32 / 2.0, sy as f32 + TOP * self.scale)
    }

    fn position_ms(&self) -> f32 {
        let mut p = self.pos_base;
        if self.media.playing {
            p += (self.clock - self.pos_clock) * 1000.0;
        }
        if self.media.duration_ms > 0 {
            p = p.min(self.media.duration_ms as f32);
        }
        p.max(0.0)
    }

    fn frac(&self) -> f32 {
        if let Some(f) = self.drag_frac {
            return f;
        }
        if self.media.duration_ms == 0 {
            return 0.0;
        }
        (self.position_ms() / self.media.duration_ms as f32).clamp(0.0, 1.0)
    }

    fn request_open(&mut self) {
        if self.phase != Phase::Collapsed {
            return;
        }
        let s = self.scale;
        let (cx, top) = self.anchor();
        let pw = (PANEL_W * s).round() as i32;
        let ph = (PANEL_H * s).round() as i32;
        let iw = (self.w.x * s).round() as i32 + 8;
        let ih = (self.h.x * s).round() as i32 + 10;
        self.pending = Some(BackdropRequest {
            x: (cx - pw as f32 / 2.0).round() as i32,
            y: top.round() as i32,
            w: pw,
            h: ph,
            hole: (((pw - iw) / 2).max(0), 0, iw, ih),
        });
        self.phase = Phase::Wait;
        self.t_phase = 0.0;
        // the watch starts anew: the click that opened the panel is not one outside of it
        self.watch = None;
        self.press_outside = None;
        self.esc_for_field = false;
        self.dirty = true;
    }

    /// The main mouse button and Esc as they are now, wherever the mouse is (screen pixels). A click outside the open
    /// panel closes it, and so does Esc; nothing else does that by itself. `tapped` = the button went down and up between
    /// two looks. True = the panel was closed by this.
    pub fn watch_input(&mut self, down: bool, tapped: bool, esc: bool, sx: i32, sy: i32) -> bool {
        if !matches!(self.phase, Phase::Open | Phase::Opening) {
            return false;
        }
        if !esc {
            self.esc_for_field = false;
        }
        let Some((was_down, was_esc)) = self.watch.replace((down, esc)) else {
            // the first look: what is held now is not a click
            return false;
        };
        let outside = !self.covers(sx, sy);
        if down && !was_down {
            self.press_outside = outside.then_some((sx, sy));
        }
        let mut close = false;
        if !down && (was_down || tapped) {
            let from = if was_down { self.press_outside.take() } else { Some((sx, sy)) };
            // a drag (a file on its way to the shelf, a window that is moved) is not a click
            let still = 8.0 * self.scale;
            close = outside && from.is_some_and(|(x, y)| ((sx - x).abs() as f32) <= still && ((sy - y).abs() as f32) <= still);
        }
        // (Esc while a button is held ends a drag)
        close |= esc && !was_esc && !down && !self.esc_for_field && !self.keyboard_wanted();
        if close {
            self.collapse();
        }
        close
    }

    fn tune_all(&mut self, resp: f32, zeta: f32) {
        self.w.tune(resp, zeta);
        self.h.tune(resp, zeta);
        self.r.tune(resp, zeta);
    }

    /// Aims the spring at a size; the radius of a pill is half of its height.
    fn aim(&mut self, w: f32, h: f32, r: f32) {
        self.w.set_target(w);
        self.h.set_target(h);
        self.r.set_target(r);
    }

    fn springs_settled(&self) -> bool {
        self.w.settled() && self.h.settled() && self.r.settled()
    }

    /// Expand: the storyboards of the old island start together.
    fn begin_open(&mut self) {
        use Ease::*;
        self.phase = Phase::Opening;
        self.t_phase = 0.0;
        self.expanded = true;
        self.big = true;
        self.tune_all(0.52, 0.82);
        self.aim(PANEL_W, PANEL_H, PANEL_R);
        // the glass is there almost at once (a slow fade would show the sharp desktop and its blurred copy together), the
        // pill content goes away in 90 ms
        self.bd.set(0.0);
        if self.glass.is_some() {
            self.bd.go(1.0, 0.08, Linear);
        }
        self.compact.go(0.0, 0.09, Linear);
        // the panel: opacity 0 -> 1 in 260 ms after 130 ms, glides up 14 px in 420 ms after 110 ms
        self.content.set(0.0);
        self.content.go_after(1.0, 0.26, 0.13, Linear);
        self.content_dy.set(14.0);
        self.content_dy.go_after(0.0, 0.42, 0.11, CubicOut);
        // one soft highlight glides over the glass
        self.sweep_x.set(-260.0);
        self.sweep_x.go(820.0, 0.70, CubicOut);
        self.sweep_a.set(0.5);
        self.sweep_a.go(0.0, 0.70, Linear);
        self.follow_light();
        self.retint(0.32, false);
        self.rewash();
        self.sync_glyph(false);
        self.btn = [Btn::new(); HV];
        self.sl = [Slider::new(); 2];
        // a running timer takes the place of the tabs
        if self.timer.running() {
            self.tab_before = self.tab;
            self.tab = TAB_TIMER;
        }
        // the tab that was open last appears at once (no animation)
        self.snap_tab();
        self.sys_key = 0;
        self.tab_pix = None;
        // the Music tab: the lyrics are exactly where the song is now
        self.snap_lyr_layout();
        self.lyr.resume(self.position_ms() / 1000.0);
        self.dirty = true;
    }

    /// The place of the "Текст" button (DIP): the top right corner of the lyrics card.
    fn lyr_rect(&self) -> Rect4 {
        (CARD_R.0 + CARD_R.2 - 10.0 - self.lyr_w, CARD_R.1 + 10.0, self.lyr_w, 30.0)
    }

    /// The tab that was open is open again (no animation): the plate under it, the colour of the labels, the contents.
    fn snap_tab(&mut self) {
        if let Some(&(x, w)) = self.tabs.get(self.tab) {
            self.lens_x.snap(x + w / 2.0);
            self.lens_w.snap(w);
        }
        self.rest_lens();
        for (i, t) in self.tab_a.iter_mut().enumerate() {
            t.set(if i == self.tab { 1.0 } else { 0.0 });
        }
        self.sec_a.set(1.0);
        self.sec_dy.set(0.0);
        self.gone.clear();
        self.gone_a.set(0.0);
        if self.tab == TAB_SYS {
            self.sys.reset();
        }
        // the island opens on the tab it was closed on: the tiles pop in and the missing pictures are asked for again
        if self.tab == TAB_SITES {
            self.sites.enter();
            self.apply_sites_quiet();
        }
        if self.tab == TAB_SHELF {
            self.shelf.enter();
            self.apply_shelf_quiet();
        }
        if self.tab == TAB_WEATHER {
            self.weather.enter(&mut self.fonts);
            self.apply_weather_quiet();
        }
        if self.tab == TAB_LOOK {
            self.look.enter();
        }
    }

    /// Where the picture of the player goes (pixels from the left of the panel and from the top of the contents).
    fn player_place(&self) -> (i32, f32) {
        let s = self.scale;
        let s2 = s * self.pl_k.v;
        let dl = ((PL_MID.0 + self.pl_dx.v) * s - (PL_MID.0 - PL_BOX.0) * s2).round() as i32;
        let dt = (PL_MID.1 * s - (PL_MID.1 - PL_BOX.1) * s2).round();
        (dl, dt)
    }

    /// The room around the section in the picture of the open tab (DIP).
    fn tab_margin(&self) -> f32 {
        if self.tab == TAB_SHELF {
            shelfview::BLEED
        } else {
            0.0
        }
    }

    /// The contents on the screen stay for a moment and fade out under the new ones, so that a change of tabs never shows
    /// an empty panel.
    fn keep_leaving(&mut self) {
        let s = self.scale;
        // (a second change before the new contents have come: they leave from as far as they got)
        let from = self.sec_a.v.clamp(0.0, 1.0);
        if !self.gone.is_empty() && self.gone_a.v >= from {
            return;
        }
        let sdy = self.sec_dy.v * s;
        let mut gone = Vec::new();
        if self.tab == TAB_MUSIC {
            if let Some(c) = self.card.take() {
                if self.card_a.v > 0.003 {
                    gone.push((c, ((CARD_R.0 + self.card_dx.v) * s).round() as i32, sdy + CARD_R.1 * s, self.card_a.v));
                }
            }
            if let Some((_, p)) = self.player.take() {
                let (dl, dt) = self.player_place();
                gone.push((p, dl, sdy + dt, 1.0));
            }
            if let Some((_, p)) = self.lyrbtn.take() {
                let r = self.lyr_rect();
                gone.push((p, ((r.0 - LB_PAD) * s).round() as i32, sdy + (r.1 - LB_PAD) * s, 1.0));
            }
        } else if let Some((_, p)) = self.tab_pix.take() {
            let m = self.tab_margin();
            gone.push((p, ((SEC.0 - m) * s).round() as i32, sdy + (SEC.1 - m) * s, 1.0));
        }
        if gone.is_empty() {
            return;
        }
        self.gone = gone;
        self.gone_a.set(from);
        self.gone_a.go(0.0, 0.14, Ease::Linear);
    }

    /// A tab was chosen: the droplet glides to it, the labels change colour (240 ms), the old contents fade out and the new
    /// ones fade in over them while they glide up 10 px.
    fn set_tab(&mut self, i: usize) {
        use Ease::*;
        if i == self.tab || i >= TABS.len() || !matches!(self.phase, Phase::Open | Phase::Opening) {
            return;
        }
        self.keep_leaving();
        let prev = self.tab;
        self.tab = i;
        self.aim_lens(i);
        self.lens_hold = LENS_HOLD;
        for (k, t) in self.tab_a.iter_mut().enumerate() {
            t.go(if k == i { 1.0 } else { 0.0 }, 0.24, Linear);
        }
        self.sec_a.set(0.0);
        self.sec_a.go(1.0, 0.22, CubicOut);
        self.sec_dy.set(10.0);
        self.sec_dy.go(0.0, 0.26, CubicOut);
        // the tab "Система" starts from grey placeholders; the music tab shows the lyrics where the song is now
        if i == TAB_SYS {
            self.sys.reset();
            self.sys_key = 0;
        }
        if i == TAB_MUSIC && self.lyr_on {
            self.lyr.resume(self.position_ms() / 1000.0);
        }
        match prev {
            TAB_MUSIC => self.drag_frac = None,
            TAB_SND => self.snd.leave(),
            TAB_TODO => self.todo.leave(),
            TAB_CLIP => self.clip.leave(),
            TAB_SITES => self.sites.leave(),
            TAB_SHELF => self.shelf.leave(),
            TAB_WEATHER => self.weather.leave(),
            TAB_MORE => self.more.leave(),
            TAB_LOOK => {
                self.look.leave();
                self.apply_look();
            }
            _ => {}
        }
        // a press on something of the old tab ends with it (a press on the bar goes on: the droplet can be dragged)
        if !matches!(self.down, Some(Hit::Tab(_))) {
            self.down = None;
        }
        if i == TAB_LOOK {
            self.look.enter();
        }
        if i == TAB_TODO {
            self.todo.enter();
        }
        if i == TAB_CLIP {
            self.clip.enter();
        }
        if i == TAB_SITES {
            self.sites.enter();
            self.apply_sites_quiet();
        }
        if i == TAB_SHELF {
            self.shelf.enter();
            self.apply_shelf_quiet();
        }
        if i == TAB_WEATHER {
            self.weather.enter(&mut self.fonts);
            self.apply_weather_quiet();
        }
        self.tab_pix = None;
        self.dirty = true;
    }

    // ------------------------------------------------------------------ the droplet on the tab bar

    /// Sends the droplet to tab `i`.
    fn aim_lens(&mut self, i: usize) {
        if let Some(&(x, w)) = self.tabs.get(i) {
            self.lens_x.tune(0.34, 0.80);
            self.lens_w.tune(0.34, 0.84);
            self.lens_x.set_target(x + w / 2.0);
            self.lens_w.set_target(w);
        }
    }

    /// The droplet lies on the open tab, still.
    fn rest_lens(&mut self) {
        self.lift.snap(0.0);
        self.lens_hold = 0.0;
        self.lens_drag = false;
    }

    /// The tab whose middle is closest to `x` (DIP).
    fn nearest_tab(&self, x: f32) -> usize {
        let mid = |i: &usize| (self.tabs[*i].0 + self.tabs[*i].1 / 2.0 - x).abs();
        (0..self.tabs.len()).min_by(|a, b| mid(a).total_cmp(&mid(b))).unwrap_or(self.tab)
    }

    /// The button is held on the bar and the pointer moves: the droplet follows it, as wide as the tabs it passes.
    fn drag_lens(&mut self) {
        let Some(p) = self.pointer else { return };
        let (x, _) = self.local(p);
        if !self.lens_drag && (x - self.lens_from).abs() < 4.0 {
            return;
        }
        self.lens_drag = true;
        let mids: Vec<(f32, f32)> = self.tabs.iter().map(|&(tx, tw)| (tx + tw / 2.0, tw)).collect();
        let x = x.clamp(mids[0].0, mids[mids.len() - 1].0);
        let k = mids.iter().rposition(|m| m.0 <= x).unwrap_or(0).min(mids.len() - 2);
        let (a, b) = (mids[k], mids[k + 1]);
        let w = a.1 + (b.1 - a.1) * ((x - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
        self.lens_x.tune(0.16, 0.86);
        self.lens_w.tune(0.20, 0.90);
        self.lens_x.set_target(x);
        self.lens_w.set_target(w);
        self.dirty = true;
    }

    /// The button is let go: after a drag along the bar the tab under the droplet opens (a click has opened its tab already).
    fn release_lens(&mut self) {
        if std::mem::take(&mut self.lens_drag) {
            let i = self.pointer.map_or(self.tab, |p| self.nearest_tab(self.local(p).0));
            self.set_tab(i);
            self.lens_hold = LENS_HOLD;
        }
        // (also after a click on the open tab: the droplet is seen to come up and go down again)
        self.lens_hold = self.lens_hold.max(LENS_HOLD * 0.5);
        self.aim_lens(self.tab);
    }

    fn lens_moving(&self) -> bool {
        self.lens_hold > 0.0 || !self.lens_x.settled() || !self.lens_w.settled() || !self.lift.near(0.004, 0.04)
    }

    /// A tab is being changed: the droplet travels, the contents cross-fade.
    fn switching(&self) -> bool {
        self.phase == Phase::Open && (self.lens_moving() || self.sec_a.active() || self.gone_a.active())
    }

    /// The droplet: lifted off the bar while it is held or travels, down again when it has arrived. True while it moves.
    fn step_lens(&mut self, dt: f32) -> bool {
        if !self.expanded {
            return false;
        }
        self.lens_hold = (self.lens_hold - dt).max(0.0);
        let held = matches!(self.down, Some(Hit::Tab(_))) && matches!(self.phase, Phase::Opening | Phase::Open);
        let up = held || self.lens_hold > 0.0 || (self.lens_x.x - self.lens_x.target).abs() > 6.0;
        let to = if up { 1.0 } else { 0.0 };
        if self.lift.target != to {
            // quick off the bar, softer down, with a little jelly
            if up {
                self.lift.tune(0.24, 0.85);
            } else {
                self.lift.tune(0.32, 0.72);
            }
            self.lift.set_target(to);
        }
        let moving = self.lens_moving();
        if moving {
            for (sp, dx, dv) in [(&mut self.lens_x, 0.15, 1.2), (&mut self.lens_w, 0.15, 1.2), (&mut self.lift, 0.004, 0.04)] {
                sp.step(dt);
                if sp.near(dx, dv) {
                    sp.finish();
                }
            }
        }
        moving
    }

    /// Where everything is when the lyrics are on / off: player shift and size, card shift and opacity, button look.
    fn lyr_rest(&self) -> (f32, f32, f32, f32, f32) {
        if self.lyr_on {
            (0.0, 1.0, 0.0, 1.0, 1.0)
        } else {
            (LYR_SHIFT, LYR_GROW, 40.0, 0.0, 0.0)
        }
    }

    fn snap_lyr_layout(&mut self) {
        let (dx, k, cdx, ca, b) = self.lyr_rest();
        self.pl_dx.set(dx);
        self.pl_k.set(k);
        self.card_dx.set(cdx);
        self.card_a.set(ca);
        self.lyr_btn.set(b);
    }

    /// The "Текст" button: the card fades and slides away, the player glides to the middle and grows a little (and back).
    fn toggle_lyrics(&mut self) {
        use Ease::*;
        self.lyr_on = !self.lyr_on;
        self.lyr_save = Some(self.lyr_on);
        let (dx, k, cdx, ca, b) = self.lyr_rest();
        self.pl_dx.go(dx, 0.56, CubicOut);
        self.pl_k.go(k, 0.60, CubicOut);
        self.card_dx.go(cdx, 0.48, CubicOut);
        self.card_a.go(ca, if self.lyr_on { 0.38 } else { 0.26 }, Linear);
        self.lyr_btn.go(b, 0.26, CubicOut);
        if self.lyr_on {
            self.lyr.resume(self.position_ms() / 1000.0);
        }
        self.dirty = true;
    }

    /// Where a rectangle of the player is now (the player may be shifted and grown around its middle).
    fn pr(&self, r: Rect4) -> Rect4 {
        let (k, dx) = (self.pl_k.v, self.pl_dx.v);
        (PL_MID.0 + dx + (r.0 - PL_MID.0) * k, PL_MID.1 + (r.1 - PL_MID.1) * k, r.2 * k, r.3 * k)
    }

    /// The panel has faded: the content of the pill comes back and the shape springs shut.
    fn finish_collapse(&mut self) {
        self.expanded = false;
        self.phase = Phase::Collapsed;
        self.content.set(0.0);
        self.sweep_a.set(0.0);
        self.compact.set(1.0);
        self.pill.reveal();
        self.rim_dir = RIM_DEFAULT;
        self.light = LIGHT_DEFAULT;
        // the glass stays under the shrinking shape (dropped when the pill is still again)
        self.panel = None;
        self.strip = None;
        self.bar = None;
        self.lens_src = None;
        self.rest_lens();
        self.player = None;
        self.card = None;
        self.tab_pix = None;
        self.gone.clear();
        self.snd.leave();
        self.todo.leave();
        self.clip.leave();
        self.sites.leave();
        self.shelf.leave();
        self.weather.leave();
        self.look.leave();
        self.apply_look();
        self.more.leave();
        self.timer_view.leave();
        if self.tab == TAB_TIMER {
            self.tab = self.tab_before;
        }
        self.grab = None;
        self.glass_stale = false;
        self.dim = None;
        self.dlg_card = None;
        self.lyrbtn = None;
        self.cache = None;
        self.pill_hover = false;
        self.pill_pressed = false;
        self.retint(0.20, true);
        self.rewash();
        self.tune_all(0.40, 0.88);
        let (tw, th) = self.pill.size(false, false);
        self.aim(tw, th, th / 2.0);
        self.follow_light();
        self.dirty = true;
    }

    /// The colour that tints the glass: the theme, else the cover of the song, else nothing (then the accent decides).
    fn base_tint(&self) -> Option<[u8; 3]> {
        self.look.look.theme_color().or(if self.media.active || self.expanded { self.cover_tint } else { None })
    }

    /// The colour of the pill / glass: a dark base plus a part of the colour above, see-through a little.
    /// `solid` = the panel is going away (no glass behind the tint any more).
    fn retint(&mut self, dur: f32, solid: bool) {
        let l = self.look.look;
        let (m, mut k) = match self.base_tint() {
            // no theme and no cover: the accent, the more colourful it is the stronger
            None => {
                let c = l.accent;
                let sat = (c.iter().max().copied().unwrap_or(0) - c.iter().min().copied().unwrap_or(0)) as f32 / 255.0;
                (c, 0.03 + 0.24 * sat)
            }
            Some(t) => (t, 0.30),
        };
        if !l.glass {
            k *= 0.6;
        }
        let r = (11.0 + m[0] as f32 * k).min(255.0).round();
        let g = (11.0 + m[1] as f32 * k).min(255.0).round();
        let b = (15.0 + m[2] as f32 * k).min(255.0).round();
        // the closed pill may have a colour and a transparency of its own
        let pill = !self.expanded && matches!(self.phase, Phase::Collapsed | Phase::Wait);
        if pill {
            let (colour, cover) = (l.pill_rgb(), l.pill_cover());
            let dark = l.pill_own && {
                // what is behind the pill: known only while the glass is live
                let behind = if self.live_on() { self.live_luma } else { 0.3 };
                dark_ink(colour.unwrap_or([r as u8, g as u8, b as u8]), cover / 255.0, behind, self.pill.dark())
            };
            self.dirty |= self.pill.set_dark(dark);
            if l.pill_own {
                let [r, g, b] = colour.map_or([r, g, b], |c| c.map(|v| v as f32));
                self.tint.go([r, g, b, cover], dur, Ease::CubicOut);
                return;
            }
        }
        let closing = self.phase == Phase::Closing;
        let live = self.live_on();
        let a = match &self.glass {
            _ if !l.glass => 255.0,
            // live glass stays behind the tint all the time: denser the brighter it is under the island, clearer on the pill
            _ if live => {
                let al = (250.0 - 1.5 * l.alpha as f32).round().clamp(80.0, 246.0);
                if self.expanded {
                    (al * (0.50 + 0.42 * self.live_luma)).clamp(70.0, 236.0).round()
                } else if self.phase == Phase::Collapsed && self.pill_bare {
                    // nothing to read on it: almost clear glass, as the droplet of the phone
                    (al * (0.10 + 0.22 * self.live_luma)).clamp(14.0, 80.0).round()
                } else {
                    (al * (0.34 + 0.52 * self.live_luma)).clamp(50.0, 206.0).round()
                }
            }
            // over the glass the transparency of the user; with the lens lighter over bright backdrops, denser over dark ones
            Some(gl) if self.expanded && !closing && !solid => {
                let al = (250.0 - 1.5 * l.alpha as f32).round().clamp(80.0, 246.0);
                if gl.lens {
                    (al * (0.50 + 0.42 * gl.luma)).clamp(70.0, 236.0).round()
                } else {
                    al
                }
            }
            _ => 234.0,
        };
        self.tint.go([r, g, b, a], dur, Ease::CubicOut);
    }

    /// The colour wash (two soft glows) shows with a theme or a cover, on the open panel and on the pill that plays music.
    fn rewash(&mut self) {
        let l = self.look.look;
        // a colour chosen for the closed pill is not washed over with the colour of the song
        let painted = l.pill_own && !self.expanded && l.pill_rgb().is_some();
        let show = l.glass && (self.expanded || self.media.active) && !painted;
        // on the live pill less, so that what is under it shows
        let amount = if self.expanded { 0.72 } else if self.live_on() { 0.36 } else { 0.6 };
        match self.base_tint() {
            Some(t) if show => {
                self.wash_rgb = [t[0] as f32, t[1] as f32, t[2] as f32];
                self.wash.go(amount, 0.42, Ease::Linear);
            }
            _ => self.wash.go(0.0, 0.30, Ease::Linear),
        }
    }

    /// The pause / play marks of the big button cross-fade.
    fn sync_glyph(&mut self, anim: bool) {
        let playing = self.media.playing;
        if playing == self.glyph_playing && anim {
            return;
        }
        self.glyph_playing = playing;
        let (on_a, on_s, off_a, off_s) = (1.0, 1.0, 0.0, 0.55);
        let (pa, ps, la, ls) = if playing { (on_a, on_s, off_a, off_s) } else { (off_a, off_s, on_a, on_s) };
        if anim {
            self.pause_a.go(pa, 0.18, Ease::Linear);
            self.pause_s.go(ps, 0.18, Ease::CubicOut);
            self.play_a.go(la, 0.18, Ease::Linear);
            self.play_s.go(ls, 0.18, Ease::CubicOut);
        } else {
            self.pause_a.set(pa);
            self.pause_s.set(ps);
            self.play_a.set(la);
            self.play_s.set(ls);
        }
    }

    // ------------------------------------------------------------------ hit testing

    fn local(&self, p: (f32, f32)) -> (f32, f32) {
        let s = self.scale;
        let (cx, top) = self.anchor();
        ((p.0 - (cx - PANEL_W * s / 2.0)) / s, (p.1 - top) / s)
    }

    /// The point (screen pixels) is on the island: as it is now, or as it will be when it has opened.
    fn covers(&self, sx: i32, sy: i32) -> bool {
        let (px, py) = self.local((sx as f32, sy as f32));
        let w = self.w.x.max(self.w.target);
        let h = self.h.x.max(self.h.target);
        (px - PANEL_W / 2.0).abs() <= w / 2.0 && py >= 0.0 && py <= h
    }

    fn inside_island(&self, p: (f32, f32), grow: f32) -> bool {
        let (px, py) = self.local(p);
        let w = self.w.x.max(20.0);
        let h = self.h.x.max(10.0);
        let g = grow / self.scale;
        px >= PANEL_W / 2.0 - w / 2.0 - g && px <= PANEL_W / 2.0 + w / 2.0 + g && py >= -g && py <= h + g
    }

    fn hit(&self) -> Hit {
        let p = match self.pointer {
            Some(p) => p,
            None => return Hit::None,
        };
        if !self.inside_island(p, 0.0) {
            return Hit::None;
        }
        match self.phase {
            Phase::Collapsed => Hit::Pill,
            Phase::Open => self.panel_hit(p),
            // a click while the panel is still growing is not lost: it answers as soon as its contents are seen
            Phase::Opening if self.content.v > 0.5 => self.panel_hit(p),
            _ => Hit::Panel,
        }
    }

    /// The tab under `x` (DIP): each gap between two names belongs half to each of them, the ends reach the ends of the bar.
    fn tab_at(&self, x: f32) -> Option<usize> {
        let (first, last) = (self.tabs[0], self.tabs[self.tabs.len() - 1]);
        if x < first.0 - BAR_PAD || x >= last.0 + last.1 + BAR_PAD {
            return None;
        }
        // the names are 2 px apart
        Some(self.tabs.iter().position(|&(tx, tw)| x < tx + tw + 1.0).unwrap_or(self.tabs.len() - 1))
    }

    /// What is under the pointer `p` on the open panel.
    fn panel_hit(&self, p: (f32, f32)) -> Hit {
        let (x, y) = self.local(p);
        // while the panel is opening its contents glide up into place
        let y = y - self.content_dy.v;
        // the dialog "Новый сайт" dims the whole panel: the tabs and the close button are under it
        if self.tab == TAB_SITES && self.sites.modal() {
            return Hit::Sites(self.sites.hit_test(x - SEC.0, y - SEC.1).unwrap_or(SitesHit::Dim));
        }
        if inside(CLOSE_R, x, y) {
            return Hit::Close;
        }
        if self.tab == TAB_MUSIC && inside(self.lyr_rect(), x, y) {
            return Hit::Lyr;
        }
        // the whole strip at the top is the bar: a click a little above or below the names counts
        if y >= TAB_HIT.0 && y < TAB_HIT.1 && self.tab != TAB_TIMER {
            if let Some(i) = self.tab_at(x) {
                return Hit::Tab(i);
            }
        }
        // the rest belongs to the music tab
        if self.tab != TAB_MUSIC {
            if self.tab == TAB_MORE {
                if let Some(h) = self.more.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::More(h);
                }
            }
            if self.tab == TAB_TIMER {
                if let Some(h) = self.timer_view.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Timer(h);
                }
            }
            if self.tab == TAB_LOOK {
                if let Some(h) = self.look.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Look(h);
                }
            }
            if self.tab == TAB_SND {
                if let Some(h) = self.snd.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Snd(h);
                }
            }
            if self.tab == TAB_TODO {
                if let Some(h) = self.todo.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Todo(h);
                }
            }
            if self.tab == TAB_CLIP {
                if let Some(h) = self.clip.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Clip(h);
                }
            }
            if self.tab == TAB_SITES {
                if let Some(h) = self.sites.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Sites(h);
                }
            }
            if self.tab == TAB_SHELF {
                if let Some(h) = self.shelf.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Shelf(h);
                }
            }
            if self.tab == TAB_WEATHER {
                if let Some(h) = self.weather.hit_test(x - SEC.0, y - SEC.1) {
                    return Hit::Weather(h);
                }
            }
            return Hit::Panel;
        }
        if inside(self.pr(PLAY_R), x, y) {
            return Hit::Play;
        }
        if inside(self.pr(PREV_R), x, y) {
            return Hit::Prev;
        }
        if inside(self.pr(NEXT_R), x, y) {
            return Hit::Next;
        }
        if inside(self.pr(PROG_R), x, y) {
            return Hit::Prog;
        }
        if inside(self.pr(VOL_R), x, y) {
            return Hit::Vol;
        }
        if inside(self.pr(MUTE_R), x, y) {
            return Hit::Mute;
        }
        Hit::Panel
    }

    fn drag_progress(&mut self) {
        if let Some(p) = self.pointer {
            let (x, _) = self.local(p);
            let r = self.pr(PROG_R);
            self.drag_frac = Some(((x - r.0) / r.2).clamp(0.0, 1.0));
        }
    }

    fn drag_volume(&mut self) {
        if let Some(p) = self.pointer {
            let (x, _) = self.local(p);
            let r = self.pr(VOL_R);
            let v = ((x - r.0) / r.2).clamp(0.0, 1.0);
            // snap to whole percents so the player is not flooded
            let v = (v * 100.0).round() / 100.0;
            self.set_master(v, false);
        }
    }

    // ------------------------------------------------------------------ animation

    /// Moves the hover / press animations of the buttons and sliders. Returns true while something moves.
    fn step_widgets(&mut self, dt: f32, hit: Hit) -> bool {
        let mut busy = false;
        for i in 0..HV {
            if let Some(kind) = kind_of(i) {
                let over = hit.idx() == Some(i);
                let pressed = over && self.down == Some(hit);
                self.btn[i].update(kind, over, pressed);
                busy |= self.btn[i].step(dt);
            }
        }
        let rects = [self.pr(PROG_R), self.pr(VOL_R)];
        let base_w = [PROG_R.2, VOL_R.2];
        let kk = self.pl_k.v.max(0.1);
        let drag = [self.down == Some(Hit::Prog), self.down == Some(Hit::Vol)];
        let over = [hit == Hit::Prog, hit == Hit::Vol];
        for k in 0..2 {
            self.sl[k].update(over[k], drag[k], k == 0);
            if over[k] || drag[k] {
                if let Some(p) = self.pointer {
                    // the bubble lives in the player: its own (unscaled) units
                    let x = (self.local(p).0 - rects[k].0) / kk;
                    self.tip[k] = ((x - 25.0).clamp(0.0, base_w[k] - 50.0), (x / base_w[k]).clamp(0.0, 1.0));
                }
            }
            busy |= self.sl[k].step(dt);
        }
        for n in self.nudge.iter_mut() {
            busy |= n.step(dt);
        }
        for t in [&mut self.pause_a, &mut self.pause_s, &mut self.play_a, &mut self.play_s, &mut self.title_pop, &mut self.cover_pop, &mut self.vol_disp] {
            busy |= t.step(dt);
        }
        busy
    }

    /// Moves the layers of the island. Returns true while something moves.
    fn step_layers(&mut self, dt: f32) -> bool {
        let mut busy = false;
        for t in [&mut self.bd, &mut self.wash, &mut self.content, &mut self.content_dy, &mut self.compact, &mut self.sweep_x, &mut self.sweep_a, &mut self.pl_dx, &mut self.pl_k, &mut self.card_dx, &mut self.card_a, &mut self.lyr_btn, &mut self.sec_a, &mut self.sec_dy, &mut self.gone_a] {
            busy |= t.step(dt);
        }
        for t in self.tab_a.iter_mut() {
            busy |= t.step(dt);
        }
        busy |= self.tint.step(dt);
        busy
    }

    fn layers_busy(&self) -> bool {
        self.layers_anim() || self.lens_moving()
    }

    fn layers_anim(&self) -> bool {
        [&self.bd, &self.wash, &self.content, &self.content_dy, &self.compact, &self.sweep_x, &self.sweep_a, &self.pl_dx, &self.pl_k, &self.card_dx, &self.card_a, &self.lyr_btn, &self.sec_a, &self.sec_dy, &self.gone_a]
            .iter()
            .any(|t| t.active())
            || self.tab_a.iter().any(|t| t.active())
            || self.tint.active()
            || (self.tab == TAB_MUSIC && self.lyr.busy())
    }

    /// Advances the animation; `cursor` is the polled screen position of the mouse. Returns true when the picture changed.
    pub fn tick(&mut self, dt: f32, cursor: Option<(i32, i32)>) -> bool {
        // the timer counts real time, however rarely the island wakes
        self.step_timer(dt.max(0.0));
        let dt = dt.clamp(0.0, 0.25);
        self.clock += dt;
        self.t_phase += dt;
        let mut changed = self.dirty;
        if let Some((x, y)) = cursor {
            self.pointer = Some((x as f32, y as f32));
        }
        let mut busy = false;

        let hit = self.hit();
        busy |= self.step_widgets(dt, hit);
        busy |= self.step_layers(dt);
        busy |= self.step_lens(dt);

        // the lyrics: ask for the text of the song that plays, move the lines with the music
        let showing = self.lyr_on && self.tab == TAB_MUSIC && matches!(self.phase, Phase::Opening | Phase::Open);
        if self.lyr_req.is_none() {
            let m = &self.media;
            let track = if m.active && !m.title.is_empty() { Some((m.artist.as_str(), m.title.as_str(), m.duration_ms as f32 / 1000.0)) } else { None };
            if let Some(r) = self.lyr.sync(&mut self.fonts, showing, track) {
                self.lyr_req = Some(r);
            }
        }
        busy |= self.lyr.tick(dt, self.position_ms() / 1000.0, showing);

        if self.tab == TAB_MORE && matches!(self.phase, Phase::Opening | Phase::Open) {
            let hover = if let Hit::More(h) = hit { Some(h) } else { None };
            let down = if let Some(Hit::More(h)) = self.down { Some(h) } else { None };
            busy |= self.more.step(dt, hover, down);
        }
        if self.tab == TAB_TIMER && matches!(self.phase, Phase::Opening | Phase::Open) {
            let hover = if let Hit::Timer(h) = hit { Some(h) } else { None };
            let down = if let Some(Hit::Timer(h)) = self.down { Some(h) } else { None };
            busy |= self.timer_view.step(dt, hover, down);
        }

        // the tab "Вид": chips swell, the switch glides, the colour of the preview moves
        if self.tab == TAB_LOOK && matches!(self.phase, Phase::Opening | Phase::Open) {
            let hover = if let Hit::Look(h) = hit { Some(h) } else { None };
            let down = if let Some(Hit::Look(h)) = self.down { Some(h) } else { None };
            let pos = self.snd_local();
            busy |= self.look.step(dt, pos, hover, down);
        }
        if self.glass_stale && self.clock - self.glass_at >= 0.04 {
            self.glass_stale = false;
            self.glass_at = self.clock;
            self.build_glass();
            self.retint(0.2, false);
            changed = true;
        }
        busy |= self.glass_stale;
        // the change of tabs is over: what was put aside for it comes now
        if !self.switching() {
            if let Some(p) = self.live_next.take() {
                self.provide_live(p);
                changed = true;
            }
        }
        if !self.gone.is_empty() && !self.gone_a.active() {
            self.gone.clear();
        }
        if self.strip_stale && self.expanded && !self.switching() && self.clock - self.strip_at >= 0.1 {
            self.strip_stale = false;
            self.strip_at = self.clock;
            self.strip_epoch = self.strip_epoch.wrapping_add(1);
            changed = true;
        }

        // the tab "Звук": rows pop in, sliders thicken (the picture is drawn again when its key changes)
        if self.sound_wanted() {
            let hover = if let Hit::Snd(h) = hit { Some(h) } else { None };
            let down = if let Some(Hit::Snd(h)) = self.down { Some(h) } else { None };
            busy |= self.snd.step(dt, hover, down);
        }

        // the tab "Дела": rows pop in, the caret blinks
        if self.tab == TAB_TODO && matches!(self.phase, Phase::Opening | Phase::Open) {
            let down = if let Some(Hit::Todo(h)) = self.down { Some(h) } else { None };
            let pos = self.snd_local();
            busy |= self.todo.step(dt, pos, down);
            self.apply_todo_quiet();
        }

        // the tab "Буфер": cards pop in and flash, the caret blinks
        if self.tab == TAB_CLIP && matches!(self.phase, Phase::Opening | Phase::Open) {
            let down = if let Some(Hit::Clip(h)) = self.down { Some(h) } else { None };
            let pos = self.snd_local();
            busy |= self.clip.step(dt, pos, down);
            self.apply_clip_quiet();
        }

        // the tab "Сайты": tiles pop in and swell, the dialog fades and shakes, the caret blinks
        if self.tab == TAB_SITES && matches!(self.phase, Phase::Opening | Phase::Open) {
            let down = if let Some(Hit::Sites(h)) = self.down { Some(h) } else { None };
            let pos = self.snd_local();
            busy |= self.sites.step(dt, pos, down);
            self.apply_sites_quiet();
        }

        // the tab "Полка": tiles pop in, swell, leave and close up
        if self.tab == TAB_SHELF && matches!(self.phase, Phase::Opening | Phase::Open) {
            let down = if let Some(Hit::Shelf(h)) = self.down { Some(h) } else { None };
            let pos = self.snd_local();
            busy |= self.shelf.step(dt, pos, down);
            self.apply_shelf_quiet();
            if self.drop_at.is_some() {
                self.drop_glow();
            }
        }
        if let Some(t) = self.close_in {
            busy = true;
            if t <= dt {
                self.close_in = None;
                self.collapse();
            } else {
                self.close_in = Some(t - dt);
            }
        }

        // the tab "Погода": the cards pop in, the chips and the search card glide, the caret blinks, a failed forecast is asked again
        if self.tab == TAB_WEATHER && matches!(self.phase, Phase::Opening | Phase::Open) {
            let down = if let Some(Hit::Weather(h)) = self.down { Some(h) } else { None };
            let pos = self.snd_local();
            busy |= self.weather.step(dt, pos, down);
            self.apply_weather_quiet();
        }

        // the tab "Система": its charts glide and its placeholders shimmer (the picture is drawn again only when it changed)
        let sys_live = self.sys_wanted();
        if sys_live {
            self.sys.tick(dt);
            let k = self.sys.key();
            if k != self.sys_key {
                self.sys_key = k;
                changed = true;
            }
        }

        // the pointer is a light: the rim turns so that its bright end faces the pointer (at most every 45 ms)
        let lit = self.expanded && self.phase != Phase::Closing;
        let near = matches!(self.pointer, Some(p) if self.inside_island(p, 0.0));
        if !lit || !near {
            if self.rim_dir != RIM_DEFAULT {
                self.rim_dir = RIM_DEFAULT;
                self.light = LIGHT_DEFAULT;
                changed = true;
            }
        } else if self.light_dirty && self.clock - self.light_at >= 0.045 {
            self.light_dirty = false;
            self.light_at = self.clock;
            if let Some(p) = self.pointer {
                let s = self.scale;
                let (cx, top) = self.anchor();
                let (hw, hh) = (self.w.x * s / 2.0, self.h.x * s / 2.0);
                if self.w.x >= 40.0 && self.h.x >= 40.0 {
                    let dx = ((p.0 - cx) / hw).clamp(-1.0, 1.0);
                    let dy = ((p.1 - (top + hh)) / hh).clamp(-1.0, 1.0);
                    let (tx, ty) = (-0.22 + 0.9 * dx, -0.33 + 0.9 * dy);
                    self.light = (self.light.0 + (tx - self.light.0) * 0.55, self.light.1 + (ty - self.light.1) * 0.55);
                    self.rim_dir = self.light;
                    changed = true;
                }
            }
        }

        // the pill: what it shows and how it moves
        let pill_visible = matches!(self.phase, Phase::Collapsed | Phase::Wait);
        let pill_hover = self.phase == Phase::Collapsed && (hit == Hit::Pill || self.drop_at.is_some());
        self.pill.set_playing(self.media.playing);
        if self.pill.update(dt, pill_visible, pill_hover) {
            busy = true;
        }
        if self.pill.bare() != self.pill_bare {
            self.pill_bare = !self.pill_bare;
            if self.phase == Phase::Collapsed && self.live_on() {
                self.retint(0.22, false);
            }
        }

        match self.phase {
            Phase::Collapsed => {
                let pressed = pill_hover && self.down == Some(Hit::Pill);
                let (tw, th) = self.pill.size(pill_hover, pressed);
                if (tw - self.w.target).abs() > 0.01 || (th - self.h.target).abs() > 0.01 {
                    // the feel of the spring depends on what made the pill change its size
                    let (resp, zeta) = if pressed != self.pill_pressed {
                        (0.20, 0.85)
                    } else if pill_hover != self.pill_hover {
                        if pill_hover {
                            (0.30, 0.80)
                        } else {
                            (0.34, 0.86)
                        }
                    } else {
                        (0.42, 0.84)
                    };
                    self.tune_all(resp, zeta);
                    self.aim(tw, th, th / 2.0);
                }
                self.pill_hover = pill_hover;
                self.pill_pressed = pressed;
                if self.pill.animating() {
                    changed = true; // the equalizer moves
                }
                if self.big && self.springs_settled() && !self.layers_busy() {
                    self.big = false;
                    self.glass = None;
                    self.bd.set(0.0);
                    self.dirty = true;
                }
            }
            Phase::Wait => {
                busy = true;
                if self.t_phase > 1.5 {
                    self.backdrop_failed();
                }
            }
            Phase::Opening => {
                busy = true;
                if self.springs_settled() && self.t_phase > 0.45 {
                    self.w.finish();
                    self.h.finish();
                    self.r.finish();
                    self.phase = Phase::Open;
                }
            }
            Phase::Open => {
                if self.tab == TAB_MUSIC && (self.media.playing || self.drag_frac.is_some()) {
                    let key = ((self.position_ms() / 250.0) as u64) * 4 + (self.drag_frac.is_some() as u64);
                    if key != self.last_key {
                        self.last_key = key;
                        changed = true;
                    }
                }
            }
            Phase::Closing => {
                busy = true;
                // the shape holds still while the panel fades (125 ms), then it springs shut
                if self.t_phase >= 0.125 {
                    self.finish_collapse();
                }
            }
        }

        if !self.springs_settled() {
            busy = true;
        }
        self.w.step(dt);
        self.h.step(dt);
        self.r.step(dt);
        if self.springs_settled() && self.phase == Phase::Collapsed {
            // Stop-Anim: the last bit is snapped
            self.w.finish();
            self.h.finish();
            self.r.finish();
        }

        self.busy = busy;
        if busy {
            changed = true;
        }
        self.dirty = false;
        changed
    }

    /// When the platform has to call `tick` next (milliseconds), None = nothing to animate, sleep.
    pub fn next_tick_ms(&self) -> Option<u32> {
        if self.dirty || self.busy {
            return Some(16);
        }
        let next = match self.phase {
            Phase::Open if self.tab == TAB_SYS && self.sys.live() => Some(33),
            Phase::Open if self.tab == TAB_MUSIC && self.lyr_on && self.media.playing && self.lyr.follows() => Some(100),
            Phase::Open if self.tab == TAB_TODO && self.todo.blinking() => Some(100),
            Phase::Open if self.tab == TAB_CLIP && self.clip.blinking() => Some(100),
            Phase::Open if self.tab == TAB_SITES && self.sites.blinking() => Some(100),
            Phase::Open if self.tab == TAB_WEATHER && self.weather.blinking() => Some(100),
            Phase::Open if self.tab == TAB_MORE && self.more.field.has_focus() => Some(100),
            Phase::Open if self.tab == TAB_TIMER => Some(100),
            Phase::Open => Some(if self.tab == TAB_MUSIC && self.media.playing { 200 } else { 300 }),
            Phase::Collapsed if self.pill.animating() => Some(33),
            Phase::Collapsed if self.pill.pending() => Some(60),
            Phase::Collapsed if self.timer.counting() => Some(100),
            Phase::Collapsed => None,
            _ => Some(16),
        };
        if self.strip_stale && self.phase == Phase::Open {
            Some(next.map_or(100, |v| v.min(100)))
        } else {
            next
        }
    }

    // ------------------------------------------------------------------ drawing

    pub fn render(&mut self) -> Frame {
        use std::hash::{Hash, Hasher};
        let s = self.scale;
        let (cx, top) = self.anchor();
        let wd = self.w.x.max(24.0);
        let hd = self.h.x.max(12.0);
        let (wpx, hpx) = (wd * s, hd * s);
        let m = MARGIN * s;
        // While the panel opens, is open and closes, the window keeps ONE size (Windows reallocates the surface of a
        // layered window every time its size changes, and that is slow). Otherwise it hugs the pill.
        let fixed = self.big || matches!(self.phase, Phase::Opening | Phase::Open | Phase::Closing);
        let (fx, fy, fw, fh) = if fixed {
            let fw = ((PANEL_W * 1.08 + 2.0 * MARGIN) * s).ceil() as u32 + 2;
            let fh = ((PANEL_H * 1.08 + 2.0 * MARGIN + 14.0) * s).ceil() as u32 + 2;
            ((cx - fw as f32 / 2.0).floor(), (top - m).floor(), fw, fh)
        } else {
            ((cx - wpx * 0.5 - m).floor(), (top - m).floor(), (wpx + 2.0 * m).ceil() as u32 + 2, (hpx + 2.0 * m + 14.0 * s).ceil() as u32 + 2)
        };
        let ix = cx - wpx * 0.5 - fx;
        let iy = top - fy;
        let rr = self.r.x.min(wd / 2.0).min(hd / 2.0).max(1.0) * s;
        let shape = Shape { x: ix, y: iy, w: wpx, h: hpx, r: rr };

        if self.expanded && self.tab == TAB_MUSIC && self.card_a.v > 0.003 {
            self.ensure_card();
        }
        // an open, motionless panel: everything but the droplet and the rim light comes from the cache
        let cacheable = self.phase == Phase::Open && self.springs_settled() && !self.layers_anim();
        let key = if cacheable {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (self.content_key(), self.glass_id, self.live_on(), self.live_id, fw, fh, ix.to_bits(), iy.to_bits()).hash(&mut h);
            for v in self.tint.target() {
                v.to_bits().hash(&mut h);
            }
            (self.wash.target().to_bits(), self.wash_rgb.map(|v| v as u32)).hash(&mut h);
            h.finish()
        } else {
            0
        };
        let cached = match &self.cache {
            Some((k, p)) if cacheable && *k == key => Some(p.clone()),
            _ => None,
        };
        let t0 = std::time::Instant::now();
        let fresh = cached.is_none();
        let mut out = match cached {
            Some(p) => p,
            None => {
                let p = self.build(fw, fh, shape, (fx, fy));
                self.cache = if cacheable { Some((key, p.clone())) } else { None };
                p
            }
        };
        let content_a = self.content.v;
        if content_a > 0.003 {
            let left = (shape.x + shape.w * 0.5 - (PANEL_W * s).round() * 0.5).round();
            self.draw_droplet(&mut out, left, shape.y.round() + self.content_dy.v * s, content_a);
        }
        let t2 = std::time::Instant::now();
        self.stats.build_ms += (t2 - t0).as_secs_f32() * 1000.0;

        self.rim.draw(&mut out, shape, self.rim_dir, s, self.look.look.glass);
        self.stats.rim_ms += t2.elapsed().as_secs_f32() * 1000.0;
        self.stats.frames += 1;
        let spent = t0.elapsed().as_secs_f32() * 1000.0;
        self.stats.max_ms = self.stats.max_ms.max(spent);
        if fresh && fixed && self.live_on() {
            self.frame_ms += (spent - self.frame_ms) * 0.2;
        }
        let bgra = out.take();
        Frame { x: fx as i32, y: fy as i32, w: fw, h: fh, bgra }
    }

    /// What the strip with the tabs, the close button and the "Текст" button looks like (and nothing else).
    fn chrome_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let glass = self.look.look.glass;
        (self.scale.to_bits(), self.tab == TAB_TIMER, glass).hash(&mut h);
        (q(self.btn[1].hov.v), q(self.btn[1].sc.v)).hash(&mut h);
        let lifted = glass && self.lift.x >= 0.34;
        if !lifted {
            for i in 7..=16 {
                (q(self.btn[i].hov.v), q(self.btn[i].sc.v)).hash(&mut h);
            }
        }
        if glass {
            // the plate shows while the droplet is down, the accent of the open tab fades as it rises
            let (plate, ink) = ((1.0 - self.lift.x * 3.0).clamp(0.0, 1.0), (1.0 - self.lift.x * 2.0).clamp(0.0, 1.0));
            (q(plate), q(ink), q(self.lift.x.min(0.0)), lifted).hash(&mut h);
            if plate > 0.003 {
                (q(self.lens_x.x), q(self.lens_w.x)).hash(&mut h);
            }
            (self.strip_key(), self.look.look.refract, self.look.look.accent, self.look.look.bar, self.look.look.bar_alpha).hash(&mut h);
        } else {
            (q(self.lens_x.x), q(self.lens_w.x)).hash(&mut h);
        }
        for t in &self.tab_a {
            q(t.v).hash(&mut h);
        }
        h.finish()
    }

    /// What the "Текст" button looks like.
    fn lyrbtn_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.scale.to_bits(), self.lyr_w.to_bits(), q(self.btn[18].hov.v), q(self.btn[18].sc.v), q(self.lyr_btn.v)).hash(&mut h);
        h.finish()
    }

    /// What the contents of a tab other than the music look like.
    fn tab_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.tab, self.scale.to_bits()).hash(&mut h);
        if self.tab == TAB_SYS {
            self.sys.key().hash(&mut h);
        }
        if self.tab == TAB_LOOK {
            self.look.key().hash(&mut h);
        }
        if self.tab == TAB_MORE {
            self.more.key().hash(&mut h);
        }
        if self.tab == TAB_TIMER {
            self.timer_view.key().hash(&mut h);
        }
        if self.tab == TAB_SND {
            self.snd.key(self.master()).hash(&mut h);
        }
        if self.tab == TAB_TODO {
            self.todo.key().hash(&mut h);
        }
        if self.tab == TAB_CLIP {
            self.clip.key().hash(&mut h);
        }
        if self.tab == TAB_SITES {
            self.sites.key().hash(&mut h);
        }
        if self.tab == TAB_SHELF {
            self.shelf.key().hash(&mut h);
        }
        if self.tab == TAB_WEATHER {
            self.weather.key().hash(&mut h);
        }
        h.finish()
    }

    /// What the player looks like: cover, title, sliders, buttons.
    fn player_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.cover_id, self.scale.to_bits(), q(self.pl_k.v), self.look.look.accent).hash(&mut h);
        for i in [2usize, 3, 4, 17] {
            (q(self.btn[i].hov.v), q(self.btn[i].sc.v)).hash(&mut h);
        }
        for sl in &self.sl {
            (q(sl.th.v), q(sl.knob_a.v), q(sl.knob_s.v), q(sl.tip_a.v)).hash(&mut h);
        }
        for t in self.tip {
            (q(t.0 / 8.0), (t.1 * 100.0) as i32).hash(&mut h);
        }
        (q(self.pause_a.v), q(self.pause_s.v), q(self.play_a.v), q(self.play_s.v), q(self.title_pop.v), q(self.cover_pop.v), q(self.vol_disp.v)).hash(&mut h);
        (q(self.nudge[0].x() / 4.0), q(self.nudge[1].x() / 4.0)).hash(&mut h);
        self.down.hash(&mut h);
        let m = &self.media;
        (m.title.as_str(), m.artist.as_str(), m.album.as_str(), m.source.as_str(), m.playing, m.active, m.duration_ms).hash(&mut h);
        ((self.position_ms() / 250.0) as u64).hash(&mut h);
        self.drag_frac.map(|f| (f * 1000.0) as i32).hash(&mut h);
        self.muted.hash(&mut h);
        h.finish()
    }

    /// Everything that changes the look of the open panel (not its place, size or material).
    fn content_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.chrome_key(), self.tab).hash(&mut h);
        if self.tab == TAB_MUSIC {
            (self.player_key(), self.lyrbtn_key(), self.card_rev, q(self.pl_dx.v), q(self.card_dx.v), q(self.card_a.v)).hash(&mut h);
        } else {
            self.tab_key().hash(&mut h);
            if self.tab == TAB_SITES && self.sites.dialog_visible() {
                (self.sites.dialog_key(), (self.sites.dialog_alpha() * 512.0) as i32).hash(&mut h);
            }
        }
        h.finish()
    }

    /// The strip with the tabs and the buttons, at full size, on a see-through picture. It does not depend on the place or
    /// the size of the island: while the island grows or shrinks, this picture is only uncovered through the island shape.
    fn ensure_panel(&mut self) {
        if self.look.look.glass {
            self.ensure_strip();
        }
        let key = self.chrome_key();
        if matches!(&self.panel, Some((k, _)) if *k == key) {
            return;
        }
        let t_panel = std::time::Instant::now();
        let s = self.scale;
        let mut p = pm((PANEL_W * s).round() as u32, (CHROME_H * s).round() as u32);
        self.draw_chrome(&mut p);
        self.panel = Some((key, p));
        self.stats.panel_builds += 1;
        self.stats.panel_ms += t_panel.elapsed().as_secs_f32() * 1000.0;
    }

    /// The player on its own picture: drawn at its current size (it may be grown), so that the letters stay sharp.
    fn ensure_player(&mut self) {
        let key = self.player_key();
        if matches!(&self.player, Some((k, _)) if *k == key) {
            return;
        }
        let t_panel = std::time::Instant::now();
        let s2 = self.scale * self.pl_k.v;
        let mut p = pm((PL_BOX.2 * s2).ceil() as u32, (PL_BOX.3 * s2).ceil() as u32);
        self.draw_player(&mut p, s2);
        self.player = Some((key, p));
        self.stats.panel_builds += 1;
        self.stats.panel_ms += t_panel.elapsed().as_secs_f32() * 1000.0;
    }

    /// The contents of a tab other than the music, at the size of the section (it is drawn again when it changed).
    fn ensure_tab_panel(&mut self) {
        let key = self.tab_key();
        if matches!(&self.tab_pix, Some((k, _)) if *k == key) {
            return;
        }
        let t_panel = std::time::Instant::now();
        let s = self.scale;
        let p = match self.tab {
            TAB_SYS => self.sys.draw(&mut self.fonts, s),
            TAB_LOOK => self.look.draw(&mut self.fonts, s),
            TAB_MORE => self.more.draw(&mut self.fonts, s),
            TAB_TIMER => self.timer_view.draw(&mut self.fonts, s),
            TAB_SND => {
                let m = self.master();
                self.snd.draw(&mut self.fonts, s, m)
            }
            TAB_TODO => self.todo.draw(&mut self.fonts, s),
            TAB_CLIP => self.clip.draw(&mut self.fonts, s),
            TAB_SITES => self.sites.draw(&mut self.fonts, s),
            TAB_WEATHER => self.weather.draw(&mut self.fonts, s),
            _ => self.shelf.draw(&mut self.fonts, s),
        };
        self.tab_pix = Some((key, p));
        self.stats.panel_builds += 1;
        self.stats.panel_ms += t_panel.elapsed().as_secs_f32() * 1000.0;
    }

    /// The dim and the card of the dialog "Новый сайт" (the card is drawn again when it changes).
    fn ensure_dialog(&mut self) {
        use std::hash::{Hash, Hasher};
        let s = self.scale;
        if !matches!(&self.dim, Some((b, _)) if *b == s.to_bits()) {
            self.dim = Some((s.to_bits(), SitesView::draw_dim(s)));
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.sites.dialog_key(), s.to_bits()).hash(&mut h);
        let key = h.finish();
        if !matches!(&self.dlg_card, Some((k, _)) if *k == key) {
            let pic = self.sites.draw_card(&mut self.fonts, s);
            self.dlg_card = Some((key, pic));
        }
    }

    /// The "Текст" button on its own small picture.
    fn ensure_lyrbtn(&mut self) {
        let key = self.lyrbtn_key();
        if matches!(&self.lyrbtn, Some((k, _)) if *k == key) {
            return;
        }
        let s = self.scale;
        let r = self.lyr_rect();
        let mut p = pm(((r.2 + 2.0 * LB_PAD) * s).ceil() as u32, ((r.3 + 2.0 * LB_PAD) * s).ceil() as u32);
        self.draw_lyr_button(&mut p);
        self.lyrbtn = Some((key, p));
    }

    /// The lyrics card, drawn again when the text moved.
    fn ensure_card(&mut self) {
        let dirty = self.lyr.take_dirty();
        if dirty || self.card.is_none() || self.card_s != self.scale.to_bits() {
            self.card = Some(self.lyr.draw(&mut self.fonts, self.scale));
            self.card_s = self.scale.to_bits();
            self.card_rev = self.card_rev.wrapping_add(1);
        }
    }

    /// A new frame with the shadow of the shape in it. A shape that holds still keeps it: a live glass redraws the frame
    /// with every picture of the screen.
    fn shadowed(&mut self, fw: u32, fh: u32, shape: Shape) -> Pixmap {
        let key = [fw, fh, shape.x.to_bits(), shape.y.to_bits(), shape.w.to_bits(), shape.h.to_bits(), shape.r.to_bits()];
        if let Some((k, p)) = &self.shade {
            if *k == key {
                return p.clone();
            }
        }
        let mut out = pm(fw, fh);
        compose::shadow(&mut out, shape, self.scale);
        self.shade = self.springs_settled().then(|| (key, out.clone()));
        out
    }

    /// The shadow, then the island layer by layer. `origin` = the corner of the frame on the screen.
    fn build(&mut self, fw: u32, fh: u32, shape: Shape, origin: (f32, f32)) -> Pixmap {
        let s = self.scale;
        let t_sh = std::time::Instant::now();
        let mut out = self.shadowed(fw, fh, shape);
        self.stats.shadow_ms += t_sh.elapsed().as_secs_f32() * 1000.0;
        // the live glass of the shape of now (the strip with the tabs looks at it too)
        let live = self.live_on();
        if live {
            self.ensure_live_glass(Area { x: origin.0 + shape.x, y: origin.1 + shape.y, w: shape.w, h: shape.h, r: shape.r });
        }
        let content_a = self.content.v;
        if content_a > 0.003 {
            self.ensure_panel();
            if self.tab == TAB_MUSIC {
                self.ensure_player();
                self.ensure_lyrbtn();
            } else {
                self.ensure_tab_panel();
                if self.tab == TAB_SITES && self.sites.dialog_visible() {
                    self.ensure_dialog();
                }
            }
        }
        let compact = if self.compact.v > 0.003 { self.pill.layer(&mut self.fonts, s, shape.x, shape.y, shape.w, self.cover_small.as_ref()) } else { None };

        // the panel (and the glass) are as wide as the panel and sit in the middle of the island, at the top
        let pw = (PANEL_W * s).round();
        let left = (shape.x + shape.w * 0.5 - pw * 0.5).round() as i32;
        let top = shape.y.round() as i32;
        let glass = match (&self.live_glass, &self.glass) {
            (Some((_, _, g)), _) if live => Some(GlassRef { pix: &g.pix, left: g.left - origin.0 as i32, top: g.top - origin.1 as i32, opacity: 1.0 }),
            (_, Some(g)) if self.bd.v > 0.002 => Some(GlassRef { pix: &g.pix, left, top, opacity: self.bd.v }),
            _ => None,
        };
        let mat = Material { glass, tint: self.tint.value(), wash: if self.wash.v > 0.004 { Some((self.wash_rgb, self.wash.v)) } else { None }, shine: if self.look.look.glass { 1.0 } else { 0.5 } };
        let mut layers: Vec<LayerRef> = Vec::with_capacity(10);
        if let Some((l, ox, oy)) = &compact {
            layers.push(LayerRef { pix: l, left: *ox, top: *oy as f32, alpha: self.compact.v });
        }
        if content_a > 0.003 {
            let dy = top as f32 + self.content_dy.v * s;
            // when the tab changes, the new contents fade in and glide up a little
            let (sec_a, sdy) = (content_a * self.sec_a.v, self.sec_dy.v * s);
            // the contents of the tab that was left are still fading out, under the new ones
            if self.gone_a.v > 0.003 {
                for (p, x, y, a) in &self.gone {
                    layers.push(LayerRef { pix: p, left: left + x, top: dy + y, alpha: content_a * a * self.gone_a.v });
                }
            }
            if self.tab == TAB_MUSIC {
                // behind everything: the lyrics card (it slides away and fades when the lyrics are off)
                if self.card_a.v > 0.003 {
                    if let Some(c) = &self.card {
                        layers.push(LayerRef { pix: c, left: left + ((CARD_R.0 + self.card_dx.v) * s).round() as i32, top: dy + sdy + CARD_R.1 * s, alpha: sec_a * self.card_a.v });
                    }
                }
                // the player: it is drawn at its own size, and put so that its middle lands where it should
                if let Some((_, p)) = &self.player {
                    let (dl, dt) = self.player_place();
                    layers.push(LayerRef { pix: p, left: left + dl, top: dy + sdy + dt, alpha: sec_a });
                }
                // the "Текст" button lies over the card and does not hide with it
                if let Some((_, p)) = &self.lyrbtn {
                    let r = self.lyr_rect();
                    layers.push(LayerRef { pix: p, left: left + ((r.0 - LB_PAD) * s).round() as i32, top: dy + sdy + (r.1 - LB_PAD) * s, alpha: sec_a });
                }
            } else if let Some((_, p)) = &self.tab_pix {
                let m = self.tab_margin();
                layers.push(LayerRef { pix: p, left: left + ((SEC.0 - m) * s).round() as i32, top: dy + sdy + (SEC.1 - m) * s, alpha: sec_a });
            }
            if let Some((_, p)) = &self.panel {
                layers.push(LayerRef { pix: p, left, top: dy, alpha: content_a });
            }
            // the dialog "Новый сайт": a dim over the whole panel (tabs and close button too) and its card
            if self.tab == TAB_SITES && self.sites.dialog_visible() {
                let a = content_a * self.sites.dialog_alpha();
                if let Some((_, d)) = &self.dim {
                    layers.push(LayerRef { pix: d, left, top: dy, alpha: a });
                }
                if let Some((_, c)) = &self.dlg_card {
                    layers.push(LayerRef { pix: &c.pix, left: left + c.dx, top: dy + c.dy, alpha: a });
                }
            }
        }
        let sweep = if self.sweep_a.v > 0.004 { Some(Sweep::white(self.sweep_x.v, self.sweep_a.v)) } else { None };
        compose::compose(&mut out, shape, &mat, &layers, sweep, s);
        out
    }

    // ---- the music tab

    /// The strip at the top: the tabs and the close button. With liquid glass they lie on a light capsule of glass.
    fn draw_chrome(&mut self, pm: &mut Pixmap) {
        if self.look.look.glass {
            self.draw_glass_chrome(pm);
        } else {
            self.draw_flat_chrome(pm);
        }
    }

    fn draw_glass_chrome(&mut self, pm: &mut Pixmap) {
        let s = self.scale;
        let btn = self.btn;
        self.ensure_bar();
        if let Some((_, b)) = &self.bar {
            pm.draw_pixmap(0, 0, b.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        }
        let lift = self.lift.x;
        if self.tab != TAB_TIMER {
            // the open tab: a darker capsule in the bar; when it lifts off, the droplet takes its place
            let rest = (1.0 - lift * 3.0).clamp(0.0, 1.0);
            if rest > 0.003 {
                // a little jelly when it lands
                let jelly = lift.min(0.0);
                let (w, h) = (self.lens_w.x * (1.0 - jelly * 0.5), (BAR_H - 6.0) * (1.0 + jelly * 1.2));
                if let Some(p) = rrect((self.lens_x.x - w / 2.0) * s, (BAR_CY - h / 2.0) * s, w * s, h * s, h / 2.0 * s) {
                    // on a coloured strip the plate alone marks the open tab: it is a little stronger there
                    let k = if self.bar_coloured() { 1.6 } else { 1.0 };
                    let (plate, edge) = if self.bar_dark { ([255, 255, 255, (40.0 * k * rest) as u8], 64.0) } else { ([0, 0, 0, (24.0 * k * rest) as u8], 90.0) };
                    fill(pm, &p, plate, None);
                    stroke(pm, &p, [255, 255, 255, (edge * rest) as u8], 0.8 * s, false, None);
                }
            }
            let (ink, accent) = self.tab_inks();
            for (i, name) in TABS.iter().enumerate() {
                let (tx, tw) = self.tabs[i];
                let b = btn[7 + i];
                let (cx, cy) = (tx + tw / 2.0, BAR_CY);
                let k = if lift < 0.34 { b.sc.v } else { 1.0 };
                if b.hov.v > 0.003 && lift < 0.34 {
                    let h = BAR_H - 6.0;
                    if let Some(p) = rrect((cx - tw / 2.0) * s, (cy - h / 2.0) * s, tw * s, h * s, h / 2.0 * s) {
                        let shade = if self.bar_dark { [255, 255, 255, (b.hov.v * 180.0) as u8] } else { [0, 0, 0, (b.hov.v * 130.0) as u8] };
                        fill(pm, &p, shade, None);
                    }
                }
                // the ink; the open tab wears the accent once the droplet has landed (under the droplet it shows the accent)
                let a = self.tab_a[i].v.clamp(0.0, 1.0) * (1.0 - lift * 2.0).clamp(0.0, 1.0);
                let col = theme::mix3(ink, accent, a);
                let pale = if self.bar_dark { 188.0 } else { 236.0 };
                let baseline = (cy + (7.0 + ASC * TAB_FONT - TAB_H / 2.0) * k) * s;
                self.fonts.draw_center(pm, name, cx * s, baseline, TAB_FONT * k * s, [col[0], col[1], col[2], (pale + (255.0 - pale) * a) as u8], true);
            }
        }
        // ---- close: the cross on its glass button
        let k = btn[1].sc.v;
        if btn[1].hov.v > 0.003 {
            let d = CLOSE_D * k;
            if let Some(p) = rrect((CLOSE_C.0 - d / 2.0) * s, (CLOSE_C.1 - d / 2.0) * s, d * s, d * s, d / 2.0 * s) {
                fill(pm, &p, white(btn[1].hov.v * 1.6), None);
            }
        }
        let ink = self.tab_inks().0;
        cross(pm, CLOSE_C.0 * s, CLOSE_C.1 * s, 3.8 * k * s, [ink[0], ink[1], ink[2], 230], 1.8 * k * s);
    }

    /// Without liquid glass: white labels and a light plate under the open one, as in the old island.
    fn draw_flat_chrome(&mut self, pm: &mut Pixmap) {
        let s = self.scale;
        let btn = self.btn;
        let x = |v: f32| v * s;
        let y = |v: f32| v * s;

        // the timer screen has no tabs
        if self.tab != TAB_TIMER {
            // ---- tabs: the light plate of the open one (it glides from tab to tab) is behind the buttons
            let w = self.lens_w.x.max(1.0);
            if let Some(p) = rrect(x(self.lens_x.x - w / 2.0), y(TAB_Y), w * s, TAB_H * s, 14.0 * s) {
                fill(pm, &p, [242, 242, 242, 255], None);
            }
            for (i, name) in TABS.iter().enumerate() {
                let (tx, tw) = self.tabs[i];
                let b = btn[7 + i];
                let (cx, cy) = (tx + tw / 2.0, TAB_Y + TAB_H / 2.0);
                let k = b.sc.v;
                if b.hov.v > 0.003 {
                    if let Some(p) = rrect(x(cx - tw * k / 2.0), y(cy - TAB_H * k / 2.0), tw * k * s, TAB_H * k * s, 14.0 * k * s) {
                        fill(pm, &p, white(b.hov.v), None);
                    }
                }
                // the label fades from white (65 %) to dark while the tab becomes the open one
                let a = self.tab_a[i].v.clamp(0.0, 1.0);
                let mix = |from: f32, to: f32| (from + (to - from) * a).round().clamp(0.0, 255.0) as u8;
                let col = [mix(255.0, 14.0), mix(255.0, 14.0), mix(255.0, 18.0), mix(166.0, 255.0)];
                self.fonts.draw_center(pm, name, x(cx), y(cy + (7.0 + ASC * TAB_FONT - TAB_H / 2.0) * k), TAB_FONT * k * s, col, true);
            }
        }

        // ---- close
        icon_button(pm, s, CLOSE_R, btn[1], 0.149, 12.0);
        let k = btn[1].sc.v;
        cross(pm, x(CLOSE_R.0 + 13.0), y(CLOSE_R.1 + 13.0), 3.65 * k * s, white(1.0), 1.7 * k * s);
    }

    // ---- the glass under and over the tabs

    fn strip_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.scale.to_bits(), self.glass_id, self.strip_epoch, self.wash.target().to_bits(), self.look.look.bar_alpha).hash(&mut h);
        for v in self.tint.target().iter().chain(self.wash_rgb.iter()) {
            v.to_bits().hash(&mut h);
        }
        h.finish()
    }

    /// The panel under the bar as it looks when it is open: with its own tint (for the droplet) and with a lighter one that
    /// lets more of the desktop through, frosted (for the bar). While the panel closes the old picture stays.
    fn ensure_strip(&mut self) {
        let key = self.strip_key();
        if matches!(&self.strip, Some((k, ..)) if *k == key) || (self.phase == Phase::Closing && self.strip.is_some()) {
            return;
        }
        let s = self.scale;
        let (w, h) = ((PANEL_W * s).round() as u32, (CHROME_H * s).round() as u32);
        let tint = self.tint.target();
        let wash = if self.wash.target() > 0.004 { Some((self.wash_rgb, self.wash.target())) } else { None };
        let shape = Shape { x: 0.0, y: 0.0, w: PANEL_W * s, h: PANEL_H * s, r: PANEL_R * s };
        // what lies under it: the live glass of the whole panel, or the still picture of the moment it opened
        let panel = self.panel_area();
        let made;
        let live = if self.live_on() {
            match &self.live_glass {
                // the glass of the frame, when the island is the panel
                Some((_, a, g)) if (a.x - panel.x).abs() < 1.0 && (a.w - panel.w).abs() < 2.0 && (a.h - panel.h).abs() < 2.0 => Some(g),
                _ => {
                    made = self.live.as_ref().and_then(|p| liveglass::make_kept(p, self.live_id, &mut self.live_soft, &panel, s, self.look.look.refract));
                    made.as_ref()
                }
            }
        } else {
            None
        };
        let under = match live {
            Some(g) => Some((&g.pix, g.left - panel.x.round() as i32, g.top - panel.y.round() as i32)),
            None => self.glass.as_ref().map(|g| (&g.pix, 0, 0)),
        };
        let picture = |alpha: f32| -> Pixmap {
            let mut p = pm(w, h);
            let glass = under.map(|(pix, left, top)| GlassRef { pix, left, top, opacity: 1.0 });
            let mat = Material { glass, tint: [tint[0], tint[1], tint[2], alpha], wash, shine: 1.0 };
            compose::compose(&mut p, shape, &mat, &[], None, s);
            // the composer writes in the order of Windows
            for px in p.data_mut().chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            p
        };
        let real = picture(tint[3]);
        // the clearer the colour of the strip is set, the closer the strip keeps to the panel around it
        let mut light = picture(tint[3] * (0.45 + 0.40 * self.look.look.bar_alpha.min(100) as f32 / 100.0));
        backdrop::frost_rgba(light.data_mut(), w as usize, h as usize, (3.0 * s).round() as usize, 2, 1.7);
        self.strip = Some((key, real, light));
        self.bar = None;
        self.lens_src = None;
    }

    /// How strongly the glass bends, as the slider "Преломление" says (1 at its default).
    fn bend(&self) -> f32 {
        (self.look.look.refract as f32 / 85.0).min(1.2)
    }

    /// The colour of the strip with the tabs and how much of it lies over the glass.
    fn bar_paint(&self) -> ([u8; 3], f32) {
        let l = self.look.look;
        (l.bar_color(), ((100 - l.bar_alpha.min(100)) as f32 / 100.0).min(0.96))
    }

    /// The strip is visibly coloured (not white, black or grey): the accent would be lost on it.
    fn bar_coloured(&self) -> bool {
        let (c, k) = self.bar_paint();
        let spread = c.iter().max().copied().unwrap_or(0) - c.iter().min().copied().unwrap_or(0);
        spread > 70 && k >= 0.25
    }

    /// The ink of the labels on the strip and the one of the open tab.
    fn tab_inks(&self) -> ([u8; 3], [u8; 3]) {
        let ink = if self.bar_dark { [255, 255, 255] } else { INK };
        let open = if self.bar_coloured() {
            ink
        } else if self.bar_dark {
            tab_ink_light(self.look.look.accent)
        } else {
            tab_ink(self.look.look.accent)
        };
        (ink, open)
    }

    /// The bar around the tabs in a picture of `s` pixels per DIP, grown a little by `press`.
    fn bar_capsule(&self, s: f32) -> Capsule {
        let (first, last) = (self.tabs[0], self.tabs[self.tabs.len() - 1]);
        let (x0, x1) = (first.0 - BAR_PAD, last.0 + last.1 + BAR_PAD);
        let bend = self.bend();
        let (tint, k) = self.bar_paint();
        Capsule {
            cx: (x0 + x1) / 2.0 * s,
            cy: BAR_CY * s,
            w: (x1 - x0) * s,
            h: BAR_H * s,
            mag: 1.0,
            bevel: 14.0 * s,
            bend: 0.9 * bend,
            chroma: 0.10 * bend,
            frost: k,
            tint,
            // the less colour, the quieter the rim and the shadow
            rim: 0.5 + 0.45 * k,
            glow: 0.12 + 0.1 * k,
            shade: 0.0,
            core: 0.0,
            prism: 0.0,
            shadow: 0.16 + 0.16 * k,
            alpha: 1.0,
        }
    }

    fn ensure_bar(&mut self) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let Some((key, _, light)) = &self.strip else { return };
        let (tint, k) = self.bar_paint();
        (key, self.look.look.refract, self.tab == TAB_TIMER, tint, k.to_bits()).hash(&mut h);
        let key = h.finish();
        if matches!(&self.bar, Some((k, _)) if *k == key) {
            return;
        }
        let s = self.scale;
        let mut p = pm(light.width(), light.height());
        let src = Source { pix: light, x: 0.0, y: 0.0, k: 1.0 };
        if self.tab != TAB_TIMER {
            liquid::draw(&mut p, &src, &self.bar_capsule(s), false);
        }
        let d = CLOSE_D * s;
        let bend = self.bend();
        let close = Capsule { cx: CLOSE_C.0 * s, cy: CLOSE_C.1 * s, w: d, h: d, mag: 1.0, bevel: 10.0 * s, bend: 0.8 * bend, chroma: 0.10 * bend, frost: k, tint, rim: 0.5 + 0.45 * k, glow: 0.12 + 0.1 * k, shade: 0.0, core: 0.0, prism: 0.0, shadow: 0.15 + 0.15 * k, alpha: 1.0 };
        liquid::draw(&mut p, &src, &close, false);
        // light labels on a dark strip, dark ones on a light strip: by what is under the tabs with the colour over it
        // (a little slack, so that a live picture of the screen does not make them flicker)
        let under = luma_of(light, (self.tabs[0].0 * s) as u32, ((BAR_CY - 7.0) * s) as u32, ((self.tabs[TABS.len() - 1].0 + self.tabs[TABS.len() - 1].1) * s) as u32, ((BAR_CY + 7.0) * s) as u32);
        let colour = (0.299 * tint[0] as f32 + 0.587 * tint[1] as f32 + 0.114 * tint[2] as f32) / 255.0;
        let seen = under + (colour - under) * k;
        self.bar_dark = seen < if self.bar_dark { 0.60 } else { 0.55 };
        self.bar = Some((key, p));
    }

    /// The picture the droplet looks at: the panel, the bar and the names of the tabs in the accent, drawn finer.
    fn ensure_lens_src(&mut self) {
        use std::hash::{Hash, Hasher};
        self.ensure_strip();
        let Some((key, real, light)) = &self.strip else { return };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, self.look.look.refract, self.look.look.accent, self.look.look.bar, self.look.look.bar_alpha, self.bar_dark).hash(&mut h);
        let key = h.finish();
        if matches!(&self.lens_src, Some((k, _)) if *k == key) {
            return;
        }
        let s2 = self.scale * LENS_K;
        let mut p = pm((PANEL_W * s2).round() as u32, (CHROME_H * s2).round() as u32);
        let finer = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
        p.draw_pixmap(0, 0, real.as_ref(), &finer, Transform::from_scale(LENS_K, LENS_K), None);
        liquid::draw(&mut p, &Source { pix: light, x: 0.0, y: 0.0, k: 1.0 / LENS_K }, &self.bar_capsule(s2), false);
        let ink = self.tab_inks().1;
        for (i, name) in TABS.iter().enumerate() {
            let (tx, tw) = self.tabs[i];
            let baseline = (BAR_CY + 7.0 + ASC * TAB_FONT - TAB_H / 2.0) * s2;
            self.fonts.draw_center(&mut p, name, (tx + tw / 2.0) * s2, baseline, TAB_FONT * s2, [ink[0], ink[1], ink[2], 255], true);
        }
        self.lens_src = Some((key, p));
    }

    /// The droplet over the finished frame: lifted off the bar it magnifies what lies beneath, bends it at its rim and
    /// splits the colours there. `left`, `top` = the corner of the panel in the frame.
    fn draw_droplet(&mut self, out: &mut Pixmap, left: f32, top: f32, alpha: f32) {
        let l = self.lift.x;
        let dialog = self.tab == TAB_SITES && self.sites.dialog_visible();
        if l <= 0.004 || !self.look.look.glass || self.tab == TAB_TIMER || dialog || !matches!(self.phase, Phase::Opening | Phase::Open | Phase::Closing) {
            return;
        }
        self.ensure_lens_src();
        let s = self.scale;
        let up = l.clamp(0.0, 1.0);
        let bend = self.bend();
        // a drop stretches a little along the way it moves and gets thinner
        let stretch = (self.lens_x.v.abs() * 0.012).min(12.0) * up;
        let rest = BAR_H - 6.0;
        let w = self.lens_w.x * (1.0 + 0.12 * l) + stretch;
        let h = rest + (BAR_H * 1.28 - rest) * l - stretch * 0.22;
        // the rim bends and splits only a narrow band: a wide one would drag shreds of the neighbouring names into the drop
        let drop = Capsule {
            cx: left + self.lens_x.x * s,
            cy: top + BAR_CY * s,
            w: w * s,
            h: h * s,
            mag: 1.0 + 0.09 * up,
            bevel: h * 0.22 * s,
            bend: 0.32 * bend * up,
            chroma: 0.14 * bend * up,
            frost: 0.0,
            tint: [255; 3],
            rim: 0.9 * up,
            glow: 0.07,
            shade: 0.14 * up,
            core: BAR_H / 2.0 * s,
            prism: 0.40 * up,
            shadow: 0.24 * up,
            alpha: alpha * (l * 3.0).min(1.0),
        };
        let Some((_, p)) = &self.lens_src else { return };
        liquid::draw(out, &Source { pix: p, x: left, y: top, k: LENS_K }, &drop, true);
    }

    /// The "Текст" button on its own picture: `LB_PAD` of room all around it (it grows and overshoots a little).
    fn draw_lyr_button(&mut self, pm: &mut Pixmap) {
        let s = self.scale;
        let x = |v: f32| v * s;
        let y = |v: f32| v * s;
        let b = self.btn[18];
        let r = (LB_PAD, LB_PAD, self.lyr_w, 30.0);
        let on = self.lyr_btn.v;
        let fg = 0.627 + 0.373 * on;
        icon_button(pm, s, r, b, 0.094 + 0.141 * on, 12.0);
        let k = b.sc.v;
        let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        let ox = |v: f32| x(cx + (v - r.2 / 2.0) * k);
        let f = 14.0 / 24.0 * k * s;
        let (ix, iy) = (ox(12.0), y(cy) - 7.0 * k * s);
        let mut pb = PathBuilder::new();
        for (x0, y0, x1) in [(4.0f32, 6.5f32, 20.0f32), (4.0, 12.0, 15.0), (4.0, 17.5, 11.0)] {
            pb.move_to(ix + x0 * f, iy + y0 * f);
            pb.line_to(ix + x1 * f, iy + y0 * f);
        }
        if let Some(p) = pb.finish() {
            stroke(pm, &p, white(fg), 2.4 * f, true, None);
        }
        self.fonts.draw(pm, "Текст", ox(12.0 + 14.0 + 7.0), y(cy) + (-11.5 * LINE / 2.0 + ASC * 11.5) * k * s, 11.5 * k * s, white(fg), true);
    }

    /// The player: cover, title, artist, progress, buttons, volume. `s` = pixels per DIP of this picture (the player may be
    /// grown); the picture starts at `PL_BOX`.
    fn draw_player(&mut self, pm: &mut Pixmap, s: f32) {
        let m = self.media.clone();
        let btn = self.btn;
        let x = |v: f32| (v - PL_BOX.0) * s;
        let y = |v: f32| (v - PL_BOX.1) * s;
        let sh = |r: Rect4| (r.0 - PL_BOX.0, r.1 - PL_BOX.1, r.2, r.3);

        // ---- cover: a soft shadow, the picture (or a pale tile with a note), a thin border
        let (cx0, cy0, cs) = (x(PL_CX - 88.0), y(COVER_Y), 176.0 * s);
        if self.cover_shadow.as_ref().map(|c| c.0) != Some(s.to_bits()) {
            self.cover_shadow = make_cover_shadow(s).map(|p| (s.to_bits(), p));
        }
        if let Some((_, sp)) = &self.cover_shadow {
            let pad = (26.0 * s).ceil();
            let op = if self.cover_big.is_some() { 0.45 } else { 0.07 };
            let paint = PixmapPaint { opacity: op, ..PixmapPaint::default() };
            pm.draw_pixmap((cx0 - pad).round() as i32, (cy0 - pad + 7.0 * s).round() as i32, sp.as_ref(), &paint, Transform::identity(), None);
        }
        if let Some(path) = rrect(cx0, cy0, cs, cs, 28.0 * s) {
            fill(pm, &path, [255, 255, 255, 34], None);
            match &self.cover_big {
                Some(p) => {
                    let sh = Pattern::new(p.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, self.cover_pop.v, Transform::from_translate(cx0, cy0));
                    fill_shader(pm, &path, sh, None);
                }
                None => {
                    // the note, 54 px, centred in the tile
                    let top = COVER_Y + (176.0 - 54.0 * LINE) / 2.0;
                    self.fonts.draw_center(pm, "♪", x(PL_CX), y(top + ASC * 54.0), 54.0 * s, white(0.25), false);
                }
            }
        }
        if let Some(path) = rrect(cx0 + 0.5 * s, cy0 + 0.5 * s, cs - s, cs - s, 27.5 * s) {
            stroke(pm, &path, white(0.2), 1.0 * s, false, None);
        }

        // ---- title / artist under the cover
        let (title, artist) = if m.active {
            (if m.title.is_empty() { "Без названия".to_string() } else { m.title.clone() }, m.artist.clone())
        } else {
            ("Ничего не играет".to_string(), "Запусти музыку в любом плеере".to_string())
        };
        let pop = self.title_pop.v;
        let t = self.fonts.fit(&title, 17.0 * s, true, 286.0 * s);
        self.fonts.draw_center(pm, &t, x(PL_CX), y(TITLE_TOP + ASC * 17.0), 17.0 * s, white(pop), true);
        let a = self.fonts.fit(&artist, 12.5 * s, false, 286.0 * s);
        self.fonts.draw_center(pm, &a, x(PL_CX), y(ARTIST_TOP + ASC * 12.5), 12.5 * s, white(0.659 * pop), false);

        // ---- progress
        let frac = self.frac();
        let pos = if self.drag_frac.is_some() { frac * m.duration_ms as f32 } else { self.position_ms() };
        let accent = self.look.look.accent;
        draw_slider_in(pm, &mut self.fonts, s, sh(PROG_R), frac, self.sl[0], self.tip[0], &if m.duration_ms > 0 { fmt_time(self.tip[0].1 * m.duration_ms as f32) } else { "–:––".to_string() }, 1.0, accent);
        let left = fmt_time(pos);
        let right = if m.duration_ms > 0 { format!("-{}", fmt_time(m.duration_ms as f32 - pos)) } else { "-0:00".to_string() };
        let tb = y(TIME_TOP + ASC * 10.5);
        self.fonts.draw(pm, &left, x(PL_X), tb, 10.5 * s, white(0.627), false);
        self.fonts.draw_right(pm, &right, x(PL_X + PL_W), tb, 10.5 * s, white(0.627), false);

        // ---- transport buttons
        let ink = [255, 255, 255, 242];
        for (i, rect, dir) in [(2usize, PREV_R, -1.0f32), (4, NEXT_R, 1.0)] {
            let b = btn[i];
            let (c0, c1) = (rect.0 + rect.2 / 2.0, rect.1 + rect.3 / 2.0);
            let k = b.sc.v;
            if b.hov.v > 0.003 {
                circle(pm, x(c0), y(c1), 25.0 * k * s, white(b.hov.v));
            }
            let nx = self.nudge[if dir < 0.0 { 0 } else { 1 }].x();
            // the old path is stretched uniformly to 26 px (less the stroke): 23.8 / 17.6 per unit
            icon_skip24(pm, x(c0 + nx * k), y(c1), 1.352 * k * s, dir, 2.2 * k * s, ink);
        }
        {
            let b = btn[3];
            let (c0, c1) = (PLAY_R.0 + 31.0, PLAY_R.1 + 31.0);
            let k = b.sc.v;
            circle(pm, x(c0), y(c1), 31.0 * k * s, [247, 247, 247, 255]);
            let dark = |a: f32| [14, 14, 18, (a.clamp(0.0, 1.0) * 255.0).round() as u8];
            if self.pause_a.v > 0.01 {
                icon_pause24(pm, x(c0), y(c1), k * self.pause_s.v * s, dark(self.pause_a.v));
            }
            if self.play_a.v > 0.01 {
                icon_play24(pm, x(c0), y(c1), k * self.play_s.v * s, 2.4 * k * self.play_s.v * s, dark(self.play_a.v));
            }
        }

        // ---- volume
        {
            icon_button(pm, s, sh(MUTE_R), btn[17], 0.0, 11.0);
            let k = btn[17].sc.v;
            let (c0, c1) = (MUTE_R.0 + 13.0, MUTE_R.1 + 11.0);
            let f = 15.0 / 24.0 * k * s;
            icon_speaker24(pm, x(c0) - 12.0 * f, y(c1) - 12.0 * f, f, self.muted, white(0.9), white(0.9), [255, 69, 58, 255]);
            let shown = if self.muted { 0.0 } else { self.vol_disp.v };
            draw_slider(pm, &mut self.fonts, s, sh(VOL_R), shown, self.sl[1], self.tip[1], &format!("{}%", (self.tip[1].1 * 100.0).round() as i32), 1.0);
            let pct = format!("{}%", (self.vol_disp.v * 100.0).round() as i32);
            self.fonts.draw_right(pm, &pct, x(PL_X + PL_W), y(VOL_TOP + 14.0 + 11.0 * LINE / -2.0 + ASC * 11.0), 11.0 * s, white(0.627), false);
        }

    }
}

