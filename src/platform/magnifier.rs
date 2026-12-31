//! A live picture of what lies under the island (and under the side drawer). The Windows Magnification API renders a part
//! of the screen without the window (it is on the filter list) into a hidden window of its own; screenshots keep showing
//! it. Each of the two windows has a magnifier of its own, both on one thread.
//!
//! The filter counts only for a window that has been on the screen when the magnifier is made: one made while the island
//! had never been shown keeps the island in its pictures for good, and setting the filter again does not help. So the
//! magnifier is made once the island is visible, and made anew if the island still finds itself in the pictures.
//!
//! All of it runs on a thread of its own. The thread watches the part of the screen the interface asks for: often while
//! the picture there changes, now and then while it is still, and not at all when nothing is asked for.

use super::{load_file, log, save_file};
use dynamic_island::liveglass::LivePic;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::HRGN;
use windows_sys::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, SetEvent, INFINITE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// A part of the screen: x, y, width, height (physical pixels).
pub type Area = (i32, i32, i32, i32);

/// Who looks: the island and the side drawer.
pub const ISLAND: usize = 0;
pub const SIDE: usize = 1;
const EYES: usize = 2;

/// A message about a new picture is on its way (no second one is posted until it has arrived).
pub static POSTED: [AtomicBool; EYES] = [AtomicBool::new(false), AtomicBool::new(false)];

/// After this long without a change the screen is looked at only now and then (ms).
const CALM_AFTER: Duration = Duration::from_millis(600);
const CALM_MS: u32 = 100;
/// A black picture is asked for again for this long before it is believed (see `LivePic::blank`).
const BLANK_TRUST: Duration = Duration::from_millis(80);

/// The thread of the magnifier.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Remembers a crash of that thread: the version that crashed.
const CRASHED: &str = "magnifier-crashed.txt";

/// The API is old and known to crash on some computers. Such a crash is written down, and from the next start on this
/// version does without the API: a still picture is better than an island that keeps dying.
unsafe extern "system" fn on_crash(_: *const EXCEPTION_POINTERS) -> i32 {
    if GetCurrentThreadId() == THREAD.load(Ordering::Relaxed) {
        log("magnifier: crashed");
        save_file(CRASHED, env!("CARGO_PKG_VERSION"));
    }
    0 // EXCEPTION_CONTINUE_SEARCH: the crash takes its usual course
}

#[derive(Clone, Copy, Default)]
struct Job {
    area: Option<Area>,
    /// the shortest time between two pictures while the screen changes (ms)
    pace: u32,
    /// goes up when a picture is wanted at once, changed or not
    ask: u32,
    /// goes up when the magnifier has to be made anew
    anew: u32,
}

#[derive(Default)]
struct Slot {
    pic: Option<LivePic>,
    /// the `ask` of the job that the last attempt answered
    answered: u32,
}

struct Shared {
    job: Mutex<[Job; EYES]>,
    slot: Mutex<[Slot; EYES]>,
    answered: Condvar,
    /// the API gives no pictures: the screen is grabbed the old way
    dead: AtomicBool,
    /// wakes the thread when the job changes
    wake: isize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct Grabber {
    shared: Arc<Shared>,
}

impl Grabber {
    /// Each of `eyes` is a window that is left out of its own pictures and the message that says a new one is there; the
    /// messages are posted to `island`.
    pub fn spawn(island: isize, eyes: [(isize, u32); EYES]) -> Option<Grabber> {
        if load_file(CRASHED).trim() == env!("CARGO_PKG_VERSION") {
            log("magnifier: it crashed before, the glass keeps a still picture");
            return None;
        }
        unsafe { SetUnhandledExceptionFilter(Some(on_crash)) };
        let wake = unsafe { CreateEventW(null(), 0, 0, null()) };
        if wake.is_null() {
            return None;
        }
        let shared = Arc::new(Shared { job: Mutex::new(Default::default()), slot: Mutex::new(Default::default()), answered: Condvar::new(), dead: AtomicBool::new(false), wake: wake as isize });
        let theirs = shared.clone();
        std::thread::Builder::new().name("magnifier".into()).spawn(move || unsafe { run(theirs, island as HWND, eyes) }).ok()?;
        Some(Grabber { shared })
    }

    fn wake(&self) {
        unsafe {
            SetEvent(self.shared.wake as HANDLE);
        }
    }

    /// What to watch (None = nothing) and how often at most. Cheap: the thread is woken only when this changes.
    pub fn watch(&self, eye: usize, area: Option<Area>, pace: u32) {
        {
            let mut jobs = lock(&self.shared.job);
            let job = &mut jobs[eye];
            // the thread reads the pace at its next round: it needs no waking for that
            job.pace = pace;
            if job.area == area {
                return;
            }
            job.area = area;
            // one picture of it is wanted even if nothing moved there: after the glass was off, or the island hidden
            job.ask = job.ask.wrapping_add(1);
        }
        self.wake();
    }

    /// The magnifier made anew: the old one had the window in its pictures.
    pub fn renew(&self, eye: usize) {
        {
            let mut jobs = lock(&self.shared.job);
            let job = &mut jobs[eye];
            job.anew = job.anew.wrapping_add(1);
            job.ask = job.ask.wrapping_add(1);
        }
        self.wake();
    }

    /// The newest picture, if it was not taken yet.
    pub fn take(&self, eye: usize) -> Option<LivePic> {
        lock(&self.shared.slot)[eye].pic.take()
    }

    /// A picture of `area` as the screen is now, waiting at most `wait` for it.
    pub fn grab_now(&self, eye: usize, area: Area, pace: u32, wait: Duration) -> Option<LivePic> {
        if self.shared.dead.load(Ordering::Acquire) {
            return None;
        }
        let ask = {
            let mut jobs = lock(&self.shared.job);
            let job = &mut jobs[eye];
            job.area = Some(area);
            job.pace = pace;
            job.ask = job.ask.wrapping_add(1);
            job.ask
        };
        self.wake();
        let slot = lock(&self.shared.slot);
        let (mut slot, _) = self.shared.answered.wait_timeout_while(slot, wait, |s| s[eye].answered != ask).unwrap_or_else(|e| e.into_inner());
        if slot[eye].answered != ask {
            return None;
        }
        slot[eye].pic.take().filter(|p| (p.x, p.y) == (area.0, area.1))
    }
}

// ---------------------------------------------------------------------------------------------- the thread

/// The header of a picture as the API passes it (`MAGIMAGEHEADER`).
#[repr(C)]
struct MagImageHeader {
    width: u32,
    height: u32,
    format: GUID,
    stride: u32,
    offset: u32,
    size: usize,
}

type ScalingCallback = unsafe extern "system" fn(HWND, *mut c_void, MagImageHeader, *mut c_void, MagImageHeader, RECT, RECT, HRGN) -> BOOL;

/// Where the callback puts the picture (it is called on the same thread, while the source is being set).
struct Sink {
    want: (usize, usize),
    got: Option<(usize, usize)>,
    buf: Vec<u8>,
}

thread_local! {
    static SINK: RefCell<Sink> = const { RefCell::new(Sink { want: (0, 0), got: None, buf: Vec::new() }) };
}

unsafe extern "system" fn on_picture(_hwnd: HWND, src: *mut c_void, head: MagImageHeader, _dst: *mut c_void, _dst_head: MagImageHeader, _unclipped: RECT, _clipped: RECT, _dirty: HRGN) -> BOOL {
    SINK.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return 0 };
        // 32 bits a pixel, blue first (the format names RGBA, the bytes are BGRA)
        let (width, height) = ((head.width as usize).min(s.want.0), (head.height as usize).min(s.want.1));
        let (stride, offset) = (head.stride as usize, head.offset as usize);
        if src.is_null() || width == 0 || height == 0 || stride < width * 4 || (head.size != 0 && offset + (height - 1) * stride + width * 4 > head.size) {
            return 0;
        }
        s.buf.clear();
        s.buf.reserve(width * height * 4);
        for y in 0..height {
            let row = std::slice::from_raw_parts((src as *const u8).add(offset + y * stride), width * 4);
            s.buf.extend_from_slice(row);
        }
        s.got = Some((width, height));
        1
    })
}

/// The functions of the API.
struct Api {
    set_source: unsafe extern "system" fn(HWND, RECT) -> BOOL,
    set_filter: unsafe extern "system" fn(HWND, u32, i32, *mut HWND) -> BOOL,
    set_callback: unsafe extern "system" fn(HWND, Option<ScalingCallback>) -> BOOL,
}

const HOST_CLASS: &str = "DynamicIslandRsMagnifier";

impl Api {
    unsafe fn load() -> Option<Api> {
        let lib = LoadLibraryW(w("Magnification.dll").as_ptr());
        if lib.is_null() {
            return None;
        }
        type Plain = unsafe extern "system" fn() -> isize;
        let proc = |name: &[u8]| -> Option<Plain> { GetProcAddress(lib, name.as_ptr()) };
        let init: unsafe extern "system" fn() -> BOOL = std::mem::transmute::<Plain, _>(proc(b"MagInitialize\0")?);
        let set_source = std::mem::transmute::<Plain, unsafe extern "system" fn(HWND, RECT) -> BOOL>(proc(b"MagSetWindowSource\0")?);
        let set_filter = std::mem::transmute::<Plain, unsafe extern "system" fn(HWND, u32, i32, *mut HWND) -> BOOL>(proc(b"MagSetWindowFilterList\0")?);
        let set_callback = std::mem::transmute::<Plain, unsafe extern "system" fn(HWND, Option<ScalingCallback>) -> BOOL>(proc(b"MagSetImageScalingCallback\0")?);
        if init() == 0 {
            return None;
        }
        let class = w(HOST_CLASS);
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = class.as_ptr();
        RegisterClassExW(&wc);
        Some(Api { set_source, set_filter, set_callback })
    }
}

/// A hidden window with the magnifier control in it.
struct Mag {
    host: HWND,
    control: HWND,
    size: (i32, i32),
}

impl Mag {
    /// `island` has to be on the screen already.
    unsafe fn new(api: &Api, island: HWND) -> Option<Mag> {
        let instance = GetModuleHandleW(null());
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let host = CreateWindowExW(ex, w(HOST_CLASS).as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 64, 64, null_mut(), null_mut(), instance, null());
        if host.is_null() {
            return None;
        }
        let control = CreateWindowExW(0, w("Magnifier").as_ptr(), w("").as_ptr(), WS_CHILD | WS_VISIBLE, 0, 0, 64, 64, host, null_mut(), instance, null());
        let mag = Mag { host, control, size: (64, 64) };
        let mut skip = [island];
        // 0 = MW_FILTERMODE_EXCLUDE
        if control.is_null() || (api.set_filter)(control, 0, 1, skip.as_mut_ptr()) == 0 || (api.set_callback)(control, Some(on_picture)) == 0 {
            return None;
        }
        Some(mag)
    }

    /// The part `area` of the screen without the island: width, height and BGRA rows.
    unsafe fn grab(&mut self, api: &Api, (x, y, width, height): Area) -> Option<(usize, usize, Vec<u8>)> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let rect = RECT { left: x, top: y, right: x + width, bottom: y + height };
        SINK.with(|s| s.borrow_mut().want = (width as usize, height as usize));
        if self.size != (width, height) {
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(self.host, null_mut(), 0, 0, width, height, flags);
            SetWindowPos(self.control, null_mut(), 0, 0, width, height, flags);
            self.size = (width, height);
            // the first picture after a change of size may be black or of the old one: it is thrown away
            (api.set_source)(self.control, rect);
            DwmFlush();
        }
        SINK.with(|s| s.borrow_mut().got = None);
        if (api.set_source)(self.control, rect) == 0 {
            return None;
        }
        SINK.with(|s| {
            let mut s = s.borrow_mut();
            let (w, h) = s.got.take()?;
            Some((w, h, std::mem::take(&mut s.buf)))
        })
    }
}

impl Drop for Mag {
    fn drop(&mut self) {
        // (the control goes with its host)
        unsafe {
            DestroyWindow(self.host);
        }
    }
}

/// Waits until about `pace` ms have passed since `since`, in step with the screen: one of its frames at least.
unsafe fn in_step(since: Instant, pace: u32) {
    let want = Duration::from_millis(pace.max(8) as u64 - 4);
    loop {
        let before = Instant::now();
        if DwmFlush() < 0 || before.elapsed() < Duration::from_millis(1) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if since.elapsed() >= want {
            break;
        }
    }
}

/// One window that looks at the screen through a magnifier of its own.
struct Eye {
    /// the window that is left out of its pictures
    win: HWND,
    /// says that a new picture is there
    msg: u32,
    mag: Option<Mag>,
    /// its magnifier could not be made
    blind: bool,
    anew: u32,
    /// the `ask` of the last look (a new one does not wait for its turn) and of the last answer
    seen: u32,
    done: u32,
    /// when it looks next
    due: Instant,
    last: Vec<u8>,
    last_area: Option<Area>,
    changed_at: Instant,
    misses: u32,
    /// the pictures have been black since (and of which area)
    black_since: Option<Instant>,
    black_area: Option<Area>,
}

/// What the thread counts, for the log.
#[derive(Default)]
struct Stats {
    works: bool,
    blacks: u32,
    /// how long the first pictures took
    timed: u32,
    spent: Duration,
}

/// One look for one window. Gives how long until its next one (ms).
unsafe fn look(api: &Api, shared: &Shared, island: HWND, i: usize, eye: &mut Eye, job: Job, stats: &mut Stats) -> u32 {
    let Some(area) = job.area else { return CALM_MS };
    // the magnifier is made only once the window is on the screen (see the top of this file)
    if eye.mag.is_none() {
        if IsWindowVisible(eye.win) == 0 {
            return CALM_MS;
        }
        DwmFlush();
        eye.mag = Mag::new(api, eye.win);
    }
    let Some(mag) = eye.mag.as_mut() else {
        eye.blind = true;
        if i == ISLAND {
            shared.dead.store(true, Ordering::Release);
        }
        log("magnifier: not available, the glass keeps a still picture");
        lock(&shared.slot)[i].answered = job.ask;
        shared.answered.notify_all();
        return CALM_MS;
    };
    let asked = job.ask != eye.done;
    let started = Instant::now();
    let got = mag.grab(api, area).map(|(width, height, bgra)| LivePic { x: area.0, y: area.1, w: width, h: height, bgra });
    if eye.black_area != Some(area) {
        (eye.black_area, eye.black_since) = (Some(area), None);
    }
    let black = got.as_ref().is_some_and(LivePic::blank);
    if !black {
        eye.black_since = None;
    }
    if black && eye.black_since.get_or_insert_with(Instant::now).elapsed() < BLANK_TRUST {
        // not believed yet: asked again at the next frame of the screen
        stats.blacks = stats.blacks.saturating_add(1);
        if stats.blacks <= 3 {
            log(&format!("magnifier: a black picture of {}x{}, asked again", area.2, area.3));
        }
        return 8;
    }
    match got {
        Some(pic) => {
            if !stats.works {
                stats.works = true;
                log(&format!("magnifier: live picture {}x{}, monitors: {}", pic.w, pic.h, GetSystemMetrics(SM_CMONITORS)));
            }
            eye.misses = 0;
            if stats.timed < 200 {
                stats.timed += 1;
                stats.spent += started.elapsed();
                if stats.timed == 200 {
                    log(&format!("magnifier: {:.1} ms a picture", stats.spent.as_secs_f32() * 5.0));
                }
            }
            let changed = eye.last_area != Some(area) || eye.last != pic.bgra;
            if changed {
                eye.changed_at = Instant::now();
                eye.last.clone_from(&pic.bgra);
                eye.last_area = Some(area);
            }
            if changed || asked {
                lock(&shared.slot)[i].pic = Some(pic);
                if !POSTED[i].swap(true, Ordering::AcqRel) {
                    PostMessageW(island, eye.msg, 0, 0);
                }
            }
        }
        None => {
            eye.misses = eye.misses.saturating_add(1);
            if eye.misses == 30 {
                log("magnifier: no picture");
                if !stats.works {
                    shared.dead.store(true, Ordering::Release);
                }
            }
        }
    }
    eye.done = job.ask;
    lock(&shared.slot)[i].answered = job.ask;
    shared.answered.notify_all();
    if eye.changed_at.elapsed() < CALM_AFTER && stats.works {
        job.pace
    } else {
        CALM_MS
    }
}

unsafe fn run(shared: Arc<Shared>, island: HWND, eyes: [(isize, u32); EYES]) {
    THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
    let Some(api) = Api::load() else {
        log("magnifier: not available, the glass keeps a still picture");
        shared.dead.store(true, Ordering::Release);
        shared.answered.notify_all();
        return;
    };
    let now = Instant::now();
    let mut eyes = eyes.map(|(win, msg)| Eye { win: win as HWND, msg, mag: None, blind: false, anew: 0, seen: 0, done: 0, due: now, last: Vec::new(), last_area: None, changed_at: now, misses: 0, black_since: None, black_area: None });
    let mut stats = Stats::default();
    let wake = shared.wake as HANDLE;
    loop {
        let jobs = *lock(&shared.job);
        // the earliest next look
        let mut next: Option<(Instant, u32)> = None;
        for (i, eye) in eyes.iter_mut().enumerate() {
            let job = jobs[i];
            if job.anew != eye.anew {
                eye.anew = job.anew;
                (eye.mag, eye.last_area, eye.misses, eye.due) = (None, None, 0, Instant::now());
            }
            if job.area.is_none() || eye.blind {
                continue;
            }
            let mut pause = job.pace;
            if job.ask != eye.seen || Instant::now() >= eye.due {
                eye.seen = job.ask;
                // the pace is counted from here, so that the time of taking the picture is part of it
                let started = Instant::now();
                pause = look(&api, &shared, island, i, eye, job, &mut stats);
                if shared.dead.load(Ordering::Acquire) {
                    shared.answered.notify_all();
                    return;
                }
                eye.due = started + Duration::from_millis(pause.max(8) as u64 - 4);
            } else if eye.changed_at.elapsed() >= CALM_AFTER {
                pause = CALM_MS;
            }
            if next.map_or(true, |n| eye.due < n.0) {
                next = Some((eye.due, pause));
            }
        }
        // wait: for the next frame of the screen, for a while, or until the job changes
        match next {
            Some((due, pause)) if pause < CALM_MS => in_step(Instant::now(), due.saturating_duration_since(Instant::now()).as_millis() as u32 + 4),
            other => {
                let ms = other.map_or(INFINITE, |(due, _)| due.saturating_duration_since(Instant::now()).as_millis() as u32);
                MsgWaitForMultipleObjects(1, &wake, 0, ms, QS_ALLINPUT);
            }
        }
        // the windows of this thread have to answer messages
        let mut m: MSG = std::mem::zeroed();
        while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}
