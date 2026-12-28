//! What the tab "Полка" asks of Windows: files dragged onto the island and away from it, their pictures, opening them.
//! `windows-sys` has no COM interfaces, so the few that are needed are written out as tables of functions.

use super::{log, MediaMsg};
use dynamic_island::shelfview::{is_picture, FilePic};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::Ole::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};

const IID_UNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_DROP_TARGET: GUID = GUID::from_u128(0x00000122_0000_0000_c000_000000000046);
const IID_DATA_OBJECT: GUID = GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
const IID_SHELL_ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
const IID_IMAGE_FACTORY: GUID = GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
/// files are put on the shelf in one go at most
const MAX_DROP: u32 = 200;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Calls `Release` of a COM object (the third function of every table).
unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        let table = *(obj as *const *const [usize; 3]);
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute((*table)[2]);
        f(obj);
    }
}

// ---------------------------------------------------------------------------------------------- files over the island

/// Something another window drags over the island (screen pixels).
pub enum Drag {
    Over(i32, i32),
    Leave,
}

thread_local! {
    /// the files that were dropped and wait for the window to take them
    static DROPPED: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
    /// the drag that is going on started at the island: it must not be dropped back on it
    static OUTGOING: Cell<bool> = const { Cell::new(false) };
}

/// The files that were dropped since the last call.
pub fn take_dropped() -> Vec<Vec<String>> {
    DROPPED.with(|d| std::mem::take(&mut *d.borrow_mut()))
}

#[repr(C)]
struct TargetTable {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    drag_enter: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    drop: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

static TARGET_TABLE: TargetTable = TargetTable { query_interface, add_ref, release: release_target, drag_enter, drag_over, drag_leave, drop: dropped };

/// The island as a place to drop files on (an `IDropTarget`). It lives as long as the program.
#[repr(C)]
struct Target {
    table: *const TargetTable,
    hwnd: HWND,
    /// posted to the window when files were dropped
    msg: u32,
    notify: fn(Drag),
    /// the drag that is over the island now carries files
    files: Cell<bool>,
}

unsafe extern "system" fn query_interface(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let same = |a: &GUID| {
        let b = &*iid;
        a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
    };
    if same(&IID_UNKNOWN) || same(&IID_DROP_TARGET) {
        *out = this;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(_this: *mut c_void) -> u32 {
    2
}

unsafe extern "system" fn release_target(_this: *mut c_void) -> u32 {
    1
}

/// Never "move": the source would delete its files, and the shelf only remembers where they are.
fn choose(allowed: u32) -> u32 {
    if allowed & DROPEFFECT_COPY != 0 {
        DROPEFFECT_COPY
    } else if allowed & DROPEFFECT_LINK != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

unsafe extern "system" fn drag_enter(this: *mut c_void, data: *mut c_void, _keys: u32, pt: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*(this as *const Target);
    t.files.set(!OUTGOING.with(Cell::get) && has_files(data));
    over(t, pt, effect);
    S_OK
}

unsafe extern "system" fn drag_over(this: *mut c_void, _keys: u32, pt: POINTL, effect: *mut u32) -> HRESULT {
    over(&*(this as *const Target), pt, effect);
    S_OK
}

unsafe fn over(t: &Target, pt: POINTL, effect: *mut u32) {
    *effect = if t.files.get() { choose(*effect) } else { DROPEFFECT_NONE };
    if *effect != DROPEFFECT_NONE {
        (t.notify)(Drag::Over(pt.x, pt.y));
    }
}

unsafe extern "system" fn drag_leave(this: *mut c_void) -> HRESULT {
    let t = &*(this as *const Target);
    if t.files.replace(false) {
        (t.notify)(Drag::Leave);
    }
    S_OK
}

unsafe extern "system" fn dropped(this: *mut c_void, data: *mut c_void, _keys: u32, _pt: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*(this as *const Target);
    let files = if t.files.replace(false) { files_of(data) } else { Vec::new() };
    *effect = if files.is_empty() { DROPEFFECT_NONE } else { choose(*effect) };
    if *effect == DROPEFFECT_NONE {
        (t.notify)(Drag::Leave);
    } else {
        // handled by the window later: the program that dragged waits for this call to come back
        DROPPED.with(|d| d.borrow_mut().push(files));
        PostMessageW(t.hwnd, t.msg, 0, 0);
    }
    S_OK
}

/// The first functions of an `IDataObject`.
#[repr(C)]
struct DataTable {
    unknown: [usize; 3],
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here: usize,
    query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
}

fn file_list() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP, ptd: null_mut(), dwAspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL as u32 }
}

unsafe fn has_files(data: *mut c_void) -> bool {
    if data.is_null() {
        return false;
    }
    let table = &**(data as *const *const DataTable);
    (table.query_get_data)(data, &file_list()) == S_OK
}

/// The paths of the files that are being dragged.
unsafe fn files_of(data: *mut c_void) -> Vec<String> {
    let mut out = Vec::new();
    if data.is_null() {
        return out;
    }
    let table = &**(data as *const *const DataTable);
    let mut medium: STGMEDIUM = std::mem::zeroed();
    if (table.get_data)(data, &file_list(), &mut medium) < 0 {
        return out;
    }
    let list = medium.u.hGlobal as HDROP;
    if !list.is_null() {
        for i in 0..DragQueryFileW(list, u32::MAX, null_mut(), 0).min(MAX_DROP) {
            let len = DragQueryFileW(list, i, null_mut(), 0) as usize;
            if len == 0 || len > 32_767 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            let got = DragQueryFileW(list, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
            out.push(String::from_utf16_lossy(&buf[..got.min(len)]));
        }
    }
    ReleaseStgMedium(&mut medium);
    out
}

/// Makes the window a place to drop files on. `OleInitialize` has to have been called on this thread.
pub unsafe fn register(hwnd: HWND, msg: u32, notify: fn(Drag)) {
    let target = Box::leak(Box::new(Target { table: &TARGET_TABLE, hwnd, msg, notify, files: Cell::new(false) }));
    let hr = RegisterDragDrop(hwnd, target as *mut Target as *mut c_void);
    if hr < 0 {
        log(&format!("shelf: files cannot be dropped on the island ({:#x})", hr as u32));
    }
}

pub unsafe fn unregister(hwnd: HWND) {
    RevokeDragDrop(hwnd);
}

// ---------------------------------------------------------------------------------------------- files from the island

/// The first functions of an `IShellItem`.
#[repr(C)]
struct ItemTable {
    unknown: [usize; 3],
    bind_to_handler: unsafe extern "system" fn(*mut c_void, *mut c_void, *const GUID, *const GUID, *mut *mut c_void) -> HRESULT,
}

/// Drags a file of the shelf away (to a folder, a chat, a letter). Runs a message loop of its own until the button is let
/// go; says whether somebody took the file. The file can only be copied or linked, never moved.
pub unsafe fn drag_out(hwnd: HWND, path: &str) -> bool {
    let mut item: *mut c_void = null_mut();
    if SHCreateItemFromParsingName(wide(path).as_ptr(), null_mut(), &IID_SHELL_ITEM, &mut item) < 0 || item.is_null() {
        return false;
    }
    let mut data: *mut c_void = null_mut();
    let table = &**(item as *const *const ItemTable);
    let hr = (table.bind_to_handler)(item, null_mut(), &BHID_DataObject, &IID_DATA_OBJECT, &mut data);
    release(item);
    if hr < 0 || data.is_null() {
        return false;
    }
    let mut effect = DROPEFFECT_NONE;
    OUTGOING.with(|o| o.set(true));
    let hr = SHDoDragDrop(hwnd, data, null_mut(), DROPEFFECT_COPY | DROPEFFECT_LINK, &mut effect);
    OUTGOING.with(|o| o.set(false));
    release(data);
    hr == DRAGDROP_S_DROP && effect != DROPEFFECT_NONE
}

/// Opens a file or a folder as a double click in the Explorer does (on a thread of its own: some programs take a while).
pub fn open(path: String) {
    let _ = std::thread::Builder::new().name("open".into()).spawn(move || unsafe {
        CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let file = wide(&path);
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        // the launch is complete when the call comes back: the thread may end then
        info.fMask = SEE_MASK_NOASYNC;
        info.lpFile = file.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) == 0 {
            log(&format!("shelf: cannot open {} (error {})", path, GetLastError()));
        }
        CoUninitialize();
    });
}

// ---------------------------------------------------------------------------------------------- pictures of the files

/// The first functions of an `IShellItemImageFactory`.
#[repr(C)]
struct FactoryTable {
    unknown: [usize; 3],
    get_image: unsafe extern "system" fn(*mut c_void, SIZE, SIIGBF, *mut HBITMAP) -> HRESULT,
}

/// The thread that fetches the pictures of the tiles: a thumbnail of a picture, the Windows icon of anything else.
pub fn spawn_pictures(hwnd: isize, msg: u32, scale: f32, tx: Sender<MediaMsg>, rx: Receiver<String>) {
    let _ = std::thread::Builder::new().name("pictures".into()).spawn(move || {
        unsafe {
            CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        }
        while let Ok(path) = rx.recv() {
            let pic = unsafe { picture(&path, scale) };
            if tx.send(MediaMsg::ShelfPic(path, pic)).is_err() {
                break;
            }
            unsafe {
                PostMessageW(hwnd as HWND, msg, 0, 0);
            }
        }
    });
}

unsafe fn picture(path: &str, scale: f32) -> Option<FilePic> {
    let mut factory: *mut c_void = null_mut();
    if SHCreateItemFromParsingName(wide(path).as_ptr(), null_mut(), &IID_IMAGE_FACTORY, &mut factory) < 0 || factory.is_null() {
        return None;
    }
    let thumb = if is_picture(path) { image_of(factory, 192, SIIGBF_THUMBNAILONLY).map(|p| FilePic { thumb: true, ..p }) } else { None };
    let out = thumb.or_else(|| image_of(factory, (32.0 * scale).round() as i32, SIIGBF_ICONONLY));
    release(factory);
    out
}

unsafe fn image_of(factory: *mut c_void, size: i32, flags: SIIGBF) -> Option<FilePic> {
    let table = &**(factory as *const *const FactoryTable);
    let mut bitmap: HBITMAP = null_mut();
    if (table.get_image)(factory, SIZE { cx: size, cy: size }, flags, &mut bitmap) < 0 || bitmap.is_null() {
        return None;
    }
    let pic = pixels(bitmap);
    DeleteObject(bitmap as _);
    pic
}

/// The pixels of a bitmap of the shell as premultiplied RGBA.
unsafe fn pixels(bitmap: HBITMAP) -> Option<FilePic> {
    let mut bm: BITMAP = std::mem::zeroed();
    if GetObjectW(bitmap as _, size_of::<BITMAP>() as i32, &mut bm as *mut BITMAP as *mut c_void) == 0 {
        return None;
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
    if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    let mut buf = vec![0u8; w as usize * h as usize * 4];
    let dc = GetDC(null_mut());
    let lines = GetDIBits(dc, bitmap, 0, h as u32, buf.as_mut_ptr() as *mut c_void, &mut info, DIB_RGB_COLORS);
    ReleaseDC(null_mut(), dc);
    if lines != h {
        return None;
    }
    // a bitmap without an alpha channel is all zeros there: it is solid
    let opaque = buf.chunks_exact(4).all(|p| p[3] == 0);
    for p in buf.chunks_exact_mut(4) {
        p.swap(0, 2);
        if opaque {
            p[3] = 255;
        }
    }
    // straight alpha is premultiplied (a premultiplied colour never exceeds its alpha)
    if buf.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]) {
        for p in buf.chunks_exact_mut(4) {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Some(FilePic { w: w as u32, h: h as u32, rgba: buf, thumb: false })
}
