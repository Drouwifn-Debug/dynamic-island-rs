//! The internet for the lyrics: WinHTTP (it is part of Windows, so no extra libraries), and the thread that does the lookups.

use super::MediaMsg;
use dynamic_island::lyrics::{resolve, LyrRequest, LyrResult, LyrState};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, Sender};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// One HTTPS connection to one server.
struct Http {
    session: *mut c_void,
    connect: *mut c_void,
}

impl Http {
    fn new(host: &str) -> Result<Http, String> {
        unsafe {
            let agent = wz(concat!("DynamicIslandRs/", env!("CARGO_PKG_VERSION"), " (https://github.com/Drouwifn-Debug/dynamic-island-rs)"));
            let mut session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0);
            if session.is_null() {
                // older Windows: the proxy of the system
                session = WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0);
            }
            if session.is_null() {
                return Err("WinHttpOpen failed".into());
            }
            WinHttpSetTimeouts(session, 5000, 6000, 8000, 10000);
            let h = wz(host);
            let connect = WinHttpConnect(session, h.as_ptr(), 443, 0);
            if connect.is_null() {
                WinHttpCloseHandle(session);
                return Err("WinHttpConnect failed".into());
            }
            Ok(Http { session, connect })
        }
    }

    /// GET `path` (with the query); the body of the answer as text.
    fn get(&self, path: &str) -> Result<String, String> {
        unsafe {
            let verb = wz("GET");
            let p = wz(path);
            let req = WinHttpOpenRequest(self.connect, verb.as_ptr(), p.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE);
            if req.is_null() {
                return Err("WinHttpOpenRequest failed".into());
            }
            let r = self.exchange(req);
            WinHttpCloseHandle(req);
            r
        }
    }

    unsafe fn exchange(&self, req: *mut c_void) -> Result<String, String> {
        let hdr = wz("Accept: application/json\r\n");
        if WinHttpSendRequest(req, hdr.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 {
            return Err("send failed".into());
        }
        if WinHttpReceiveResponse(req, null_mut()) == 0 {
            return Err("no answer".into());
        }
        let mut code: u32 = 0;
        let mut size: u32 = 4;
        if WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut code as *mut u32 as *mut c_void, &mut size, null_mut()) == 0 {
            return Err("no status".into());
        }
        if code != 200 {
            return Err(format!("HTTP {}", code));
        }
        let mut body: Vec<u8> = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 {
                return Err("read failed".into());
            }
            if avail == 0 {
                break;
            }
            let at = body.len();
            body.resize(at + avail as usize, 0);
            let mut got: u32 = 0;
            if WinHttpReadData(req, body.as_mut_ptr().add(at) as *mut c_void, avail, &mut got) == 0 {
                return Err("read failed".into());
            }
            body.truncate(at + got as usize);
            if body.len() > 6_000_000 {
                return Err("answer too big".into());
            }
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.connect);
            WinHttpCloseHandle(self.session);
        }
    }
}

/// The thread of the lyrics: gets requests, asks lrclib.net, sends the answer to the window.
pub fn spawn(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<LyrRequest>) {
    let _ = std::thread::Builder::new().name("lyrics".into()).spawn(move || {
        let mut http: Option<Http> = None;
        while let Ok(mut req) = rx.recv() {
            // only the newest question matters
            while let Ok(n) = rx.try_recv() {
                req = n;
            }
            if http.is_none() {
                match Http::new("lrclib.net") {
                    Ok(h) => http = Some(h),
                    Err(e) => super::log(&format!("lyrics: {}", e)),
                }
            }
            let t0 = std::time::Instant::now();
            let res = match &http {
                Some(h) => {
                    let mut last_err = String::new();
                    let r = resolve(&req, &mut |q| {
                        let r = h.get(q);
                        if let Err(e) = &r {
                            last_err = e.clone();
                        }
                        r
                    });
                    if r.state == LyrState::Err {
                        super::log(&format!("lyrics: the internet did not answer ({})", last_err));
                    }
                    r
                }
                None => LyrResult::bare(&req.key, LyrState::Err),
            };
            if res.state == LyrState::Err {
                // a broken connection is made again next time
                http = None;
            }
            super::log(&format!("lyrics: '{} - {}' -> {:?}{} in {:.0} ms", req.artist, req.title, res.state, if res.state == LyrState::Ok { format!(", {} lines{}", res.texts.len(), if res.synced { ", synced" } else { "" }) } else { String::new() }, t0.elapsed().as_secs_f32() * 1000.0));
            if tx.send(MediaMsg::Lyrics(res)).is_ok() {
                unsafe {
                    PostMessageW(hwnd as _, msg, 0, 0);
                }
            }
        }
    });
}
