//! A live picture of what lies under the island. The Windows Magnification API renders a part of the screen without the
//! island (it is on the filter list) into a hidden window of its own; screenshots keep showing the island, which
//! `SetWindowDisplayAffinity` would not allow (and a layered window does not support it everywhere).
//!
//! All of it runs on a thread of its own. The thread watches the part of the screen the interface asks for: often while
//! the picture there changes, now and then while it is still, and not at all when nothing is asked for.

use super::{load_file, log, save_file};
use dynamic_island::liveglass::LivePic;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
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

/// A message about a new picture is on its way to the window (no second one is posted until it has arrived).
pub static POSTED: AtomicBool = AtomicBool::new(false);

/// After this long without a change the screen is looked at only now and then (ms).
const CALM_AFTER: Duration = Duration::from_millis(600);
const CALM_MS: u32 = 100;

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
}

#[derive(Default)]
struct Slot {
    pic: Option<LivePic>,
    /// the `ask` of the job that the last attempt answered
    answered: u32,
}

struct Shared {
    job: Mutex<Job>,
    slot: Mutex<Slot>,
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
    /// `island` is left out of the pictures; `msg` is posted to it when a new one is there.
    pub fn spawn(island: isize, msg: u32) -> Option<Grabber> {
        if load_file(CRASHED).trim() == env!("CARGO_PKG_VERSION") {
            log("magnifier: it crashed before, the glass keeps a still picture");
            return None;
        }
        unsafe { SetUnhandledExceptionFilter(Some(on_crash)) };
        let wake = unsafe { CreateEventW(null(), 0, 0, null()) };
        if wake.is_null() {
            return None;
        }
        let shared = Arc::new(Shared { job: Mutex::new(Job::default()), slot: Mutex::new(Slot::default()), answered: Condvar::new(), dead: AtomicBool::new(false), wake: wake as isize });
        let (ready, started) = mpsc::channel();
        let theirs = shared.clone();
        std::thread::Builder::new().name("magnifier".into()).spawn(move || unsafe { run(theirs, island as HWND, msg, ready) }).ok()?;
        if started.recv_timeout(Duration::from_secs(3)) != Ok(true) {
            log("magnifier: not available, the glass keeps a still picture");
            return None;
        }
        Some(Grabber { shared })
    }

    fn wake(&self) {
        unsafe {
            SetEvent(self.shared.wake as HANDLE);
        }
    }

    /// What to watch (None = nothing) and how often at most. Cheap: the thread is woken only when this changes.
    pub fn watch(&self, area: Option<Area>, pace: u32) {
        {
            let mut job = lock(&self.shared.job);
            if job.area == area && job.pace == pace {
                return;
            }
            job.area = area;
            job.pace = pace;
            // one picture of it is wanted even if nothing moved there: after the glass was off, or the island hidden
            job.ask = job.ask.wrapping_add(1);
        }
        self.wake();
    }

    /// The newest picture, if it was not taken yet.
    pub fn take(&self) -> Option<LivePic> {
        lock(&self.shared.slot).pic.take()
    }

    /// A picture of `area` as the screen is now, waiting at most `wait` for it.
    pub fn grab_now(&self, area: Area, pace: u32, wait: Duration) -> Option<LivePic> {
        if self.shared.dead.load(Ordering::Acquire) {
            return None;
        }
        let ask = {
            let mut job = lock(&self.shared.job);
            job.area = Some(area);
            job.pace = pace;
            job.ask = job.ask.wrapping_add(1);
            job.ask
        };
        self.wake();
        let slot = lock(&self.shared.slot);
        let (mut slot, _) = self.shared.answered.wait_timeout_while(slot, wait, |s| s.answered != ask).unwrap_or_else(|e| e.into_inner());
        if slot.answered != ask {
            return None;
        }
        slot.pic.take().filter(|p| (p.x, p.y) == (area.0, area.1))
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

/// The API, a hidden window and the magnifier control in it.
struct Mag {
    set_source: unsafe extern "system" fn(HWND, RECT) -> BOOL,
    host: HWND,
    control: HWND,
    size: (i32, i32),
}

impl Mag {
    unsafe fn start(island: HWND) -> Option<Mag> {
        let lib = LoadLibraryW(w("Magnification.dll").as_ptr());
        if lib.is_null() {
            return None;
        }
        type Plain = unsafe extern "system" fn() -> isize;
        let proc = |name: &[u8]| -> Option<Plain> { GetProcAddress(lib, name.as_ptr()) };
        let init: unsafe extern "system" fn() -> BOOL = std::mem::transmute::<Plain, _>(proc(b"MagInitialize\0")?);
        let set_source: unsafe extern "system" fn(HWND, RECT) -> BOOL = std::mem::transmute::<Plain, _>(proc(b"MagSetWindowSource\0")?);
        let set_filter: unsafe extern "system" fn(HWND, u32, i32, *mut HWND) -> BOOL = std::mem::transmute::<Plain, _>(proc(b"MagSetWindowFilterList\0")?);
        let set_callback: unsafe extern "system" fn(HWND, Option<ScalingCallback>) -> BOOL = std::mem::transmute::<Plain, _>(proc(b"MagSetImageScalingCallback\0")?);
        if init() == 0 {
            return None;
        }
        let instance = GetModuleHandleW(null());
        let class = w("DynamicIslandRsMagnifier");
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassExW(&wc);
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
        let host = CreateWindowExW(ex, class.as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 64, 64, null_mut(), null_mut(), instance, null());
        if host.is_null() {
            return None;
        }
        let control = CreateWindowExW(0, w("Magnifier").as_ptr(), w("").as_ptr(), WS_CHILD | WS_VISIBLE, 0, 0, 64, 64, host, null_mut(), instance, null());
        if control.is_null() {
            return None;
        }
        let mut skip = [island];
        // 0 = MW_FILTERMODE_EXCLUDE
        if set_filter(control, 0, 1, skip.as_mut_ptr()) == 0 || set_callback(control, Some(on_picture)) == 0 {
            return None;
        }
        Some(Mag { set_source, host, control, size: (64, 64) })
    }

    /// The part `area` of the screen without the island: width, height and BGRA rows.
    unsafe fn grab(&mut self, (x, y, width, height): Area) -> Option<(usize, usize, Vec<u8>)> {
        if width <= 0 || height <= 0 {
            return None;
        }
        if self.size != (width, height) {
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(self.host, null_mut(), 0, 0, width, height, flags);
            SetWindowPos(self.control, null_mut(), 0, 0, width, height, flags);
            self.size = (width, height);
        }
        SINK.with(|s| {
            let mut s = s.borrow_mut();
            s.want = (width as usize, height as usize);
            s.got = None;
        });
        let rect = RECT { left: x, top: y, right: x + width, bottom: y + height };
        if (self.set_source)(self.control, rect) == 0 {
            return None;
        }
        SINK.with(|s| {
            let mut s = s.borrow_mut();
            let (w, h) = s.got.take()?;
            Some((w, h, std::mem::take(&mut s.buf)))
        })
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

unsafe fn run(shared: Arc<Shared>, island: HWND, msg: u32, ready: mpsc::Sender<bool>) {
    THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
    let Some(mut mag) = Mag::start(island) else {
        let _ = ready.send(false);
        return;
    };
    let _ = ready.send(true);
    let mut last: Vec<u8> = Vec::new();
    let mut last_area = None;
    let mut changed_at = Instant::now();
    let mut done_ask = 0;
    let (mut works, mut misses) = (false, 0u32);
    // how long the first pictures took, for the log
    let (mut timed, mut spent) = (0u32, Duration::ZERO);
    let wake = shared.wake as HANDLE;
    loop {
        let job = *lock(&shared.job);
        // the pace is counted from here, so that the time of taking the picture is part of it
        let started = Instant::now();
        let mut pause = None;
        if let Some(area) = job.area {
            let asked = job.ask != done_ask;
            match mag.grab(area) {
                Some((width, height, bgra)) => {
                    if !works {
                        works = true;
                        log(&format!("magnifier: live picture {}x{}, monitors: {}", width, height, GetSystemMetrics(SM_CMONITORS)));
                    }
                    misses = 0;
                    if timed < 200 {
                        timed += 1;
                        spent += started.elapsed();
                        if timed == 200 {
                            log(&format!("magnifier: {:.1} ms a picture", spent.as_secs_f32() * 5.0));
                        }
                    }
                    let changed = last_area != Some(area) || last != bgra;
                    if changed {
                        changed_at = Instant::now();
                        last.clone_from(&bgra);
                        last_area = Some(area);
                    }
                    if changed || asked {
                        lock(&shared.slot).pic = Some(LivePic { x: area.0, y: area.1, w: width, h: height, bgra });
                        if !POSTED.swap(true, Ordering::AcqRel) {
                            PostMessageW(island, msg, 0, 0);
                        }
                    }
                }
                None => {
                    misses = misses.saturating_add(1);
                    if misses == 30 {
                        log("magnifier: no picture");
                        if !works {
                            shared.dead.store(true, Ordering::Release);
                        }
                    }
                }
            }
            done_ask = job.ask;
            lock(&shared.slot).answered = job.ask;
            shared.answered.notify_all();
            if shared.dead.load(Ordering::Acquire) {
                return;
            }
            pause = Some(if changed_at.elapsed() < CALM_AFTER && works { job.pace } else { CALM_MS });
        }
        // wait: for the next frame of the screen, for a while, or until the job changes
        match pause {
            Some(p) if p < CALM_MS => in_step(started, p),
            p => {
                MsgWaitForMultipleObjects(1, &wake, 0, p.unwrap_or(INFINITE), QS_ALLINPUT);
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
