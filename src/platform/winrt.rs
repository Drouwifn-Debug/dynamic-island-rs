//! Media session (what plays now) and system volume. Runs in its own thread.
//! WinRT / Core Audio come from the `windows` crate, which exists on Windows only; elsewhere this module is an empty stub.

use super::MediaMsg;
use dynamic_island::media::Cmd;
use std::sync::mpsc::{Receiver, Sender};

#[cfg(not(windows))]
pub fn spawn(_hwnd: isize, _msg: u32, _tx: Sender<MediaMsg>, _rx: Receiver<Cmd>, _art: Sender<(String, String)>) {}

#[cfg(windows)]
pub fn spawn(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<Cmd>, art: Sender<(String, String)>) {
    let _ = std::thread::Builder::new().name("media".into()).spawn(move || {
        if let Err(e) = imp::run(hwnd, msg, tx, rx, art) {
            super::log(&format!("media thread stopped: {}", e));
        }
    });
}

#[cfg(windows)]
mod imp {
    use super::{Cmd, MediaMsg, Receiver, Sender};
    use dynamic_island::media::{decode_cover, MediaState};
    use std::hash::{Hash, Hasher};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows::core::{Interface, Result};
    use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
    use windows::Storage::Streams::{DataReader, IRandomAccessStream};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    struct Link {
        hwnd: isize,
        msg: u32,
        tx: Sender<MediaMsg>,
    }

    impl Link {
        fn send(&self, m: MediaMsg) {
            if self.tx.send(m).is_ok() {
                unsafe {
                    PostMessageW(self.hwnd, self.msg, 0, 0);
                }
            }
        }
    }

    unsafe fn open_volume() -> Result<IAudioEndpointVolume> {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
    }

    /// The cover of the track that plays: some players hand it out a moment after the title, some hand out the previous one
    /// first, and some never give one (then it is looked for on the internet).
    #[derive(Default)]
    struct Art {
        track: String,
        since: Option<Instant>,
        /// what the picture that was sent looked like (None: the player has given none)
        sig: Option<u64>,
        asked: bool,
    }

    /// How long after a new track the player is asked again for its cover.
    const ART_SETTLES: Duration = Duration::from_millis(2600);

    pub fn run(hwnd: isize, msg: u32, tx: Sender<MediaMsg>, rx: Receiver<Cmd>, net_art: Sender<(String, String)>) -> Result<()> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let link = Link { hwnd, msg, tx };
        let manager = Manager::RequestAsync()?.get()?;
        let mut endpoint = unsafe { open_volume() }.ok();
        let mut last_vol = -1.0f32;
        let mut last_mute = false;
        let mut art = Art::default();
        let mut last_state = MediaState::default();
        let mut round = 0u32;
        loop {
            // the volume is looked at every 150 ms (the pill shows a change at once), the player less often
            let mut force = false;
            match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(cmd) => {
                    let mut cmds = vec![cmd];
                    while let Ok(c) = rx.try_recv() {
                        cmds.push(c);
                    }
                    for c in cmds {
                        apply(&manager, endpoint.as_ref(), c);
                    }
                    // let the player react before looking at it again
                    std::thread::sleep(Duration::from_millis(140));
                    force = true;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
            round = round.wrapping_add(1);
            if round % 48 == 0 {
                // the default sound device may have changed
                endpoint = unsafe { open_volume() }.ok();
            }
            if let Some(v) = &endpoint {
                if let Ok(x) = unsafe { v.GetMasterVolumeLevelScalar() } {
                    let muted = unsafe { v.GetMute() }.map(|b| b.as_bool()).unwrap_or(false);
                    if (x - last_vol).abs() > 0.004 || muted != last_mute {
                        last_vol = x;
                        last_mute = muted;
                        link.send(MediaMsg::Volume(x, muted));
                    }
                }
            }
            let every = if last_state.active && last_state.playing { 3 } else { 6 };
            if force || round % every == 0 {
                let state = read_state(&manager, &mut art, &link, &net_art).unwrap_or_default();
                if state != last_state {
                    last_state = state.clone();
                    link.send(MediaMsg::State(state));
                }
            }
        }
    }

    fn apply(manager: &Manager, endpoint: Option<&IAudioEndpointVolume>, cmd: Cmd) {
        if let Cmd::Volume(v) = cmd {
            if let Some(e) = endpoint {
                unsafe {
                    let _ = e.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
                }
            }
            return;
        }
        if let Cmd::ToggleMute = cmd {
            if let Some(e) = endpoint {
                unsafe {
                    let now = e.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = e.SetMute(!now, std::ptr::null());
                }
            }
            return;
        }
        let session: Session = match manager.GetCurrentSession() {
            Ok(s) => s,
            Err(_) => return,
        };
        match cmd {
            Cmd::TogglePlay => {
                let _ = session.TryTogglePlayPauseAsync().and_then(|o| o.get());
            }
            Cmd::Next => {
                let _ = session.TrySkipNextAsync().and_then(|o| o.get());
            }
            Cmd::Prev => {
                let _ = session.TrySkipPreviousAsync().and_then(|o| o.get());
            }
            Cmd::SeekMs(ms) => {
                let start = session.GetTimelineProperties().and_then(|t| t.StartTime()).map(|t| t.Duration).unwrap_or(0);
                let _ = session.TryChangePlaybackPositionAsync(start + ms as i64 * 10_000).and_then(|o| o.get());
            }
            Cmd::Volume(_) | Cmd::ToggleMute => {}
        }
    }

    fn nice_source(id: &str) -> String {
        let mut s = id.split('!').next().unwrap_or(id).to_string();
        if let Some(p) = s.strip_suffix(".exe") {
            s = p.to_string();
        }
        if let Some(i) = s.find('_') {
            s.truncate(i);
        }
        if let Some(i) = s.rfind('.') {
            s = s[i + 1..].to_string();
        }
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    }

    fn read_state(manager: &Manager, art: &mut Art, link: &Link, net_art: &Sender<(String, String)>) -> Result<MediaState> {
        let session = match manager.GetCurrentSession() {
            Ok(s) => s,
            Err(_) => {
                if !art.track.is_empty() {
                    *art = Art::default();
                    link.send(MediaMsg::Cover(None));
                }
                return Ok(MediaState::default());
            }
        };
        let props = session.TryGetMediaPropertiesAsync()?.get()?;
        let title = props.Title()?.to_string();
        let artist = props.Artist()?.to_string();
        let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();

        // the cover is read when the track changes and for a moment after it, not all the time
        let track = format!("{}\u{1}{}\u{1}{}", title, artist, album);
        let new = track != art.track;
        if new {
            *art = Art { track, since: Some(Instant::now()), sig: None, asked: false };
        }
        if new || art.since.is_some_and(|t| t.elapsed() < ART_SETTLES) {
            let bytes = props.Thumbnail().ok().and_then(read_thumbnail);
            let sig = bytes.as_deref().map(signature);
            if new || (sig.is_some() && sig != art.sig) {
                art.sig = sig;
                link.send(MediaMsg::Cover(bytes.as_deref().and_then(decode_cover)));
            }
        } else if art.sig.is_none() && !art.asked && !title.is_empty() {
            art.asked = true;
            let _ = net_art.send((title.clone(), artist.clone()));
        }

        let playing = session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|s| s == Status::Playing).unwrap_or(false);
        let tl = session.GetTimelineProperties()?;
        let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
        let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
        let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
        let upd = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
        let dur_ms = ((end - start).max(0) / 10_000) as u64;
        let mut pos100 = (pos - start).max(0);
        if playing && upd > 0 {
            // the position was true at `upd`; add the time that has passed since then (FILETIME: 100 ns since 1601)
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| (d.as_nanos() / 100) as i64).unwrap_or(0) + 116_444_736_000_000_000i64;
            pos100 += (now - upd).clamp(0, 10 * 60 * 60 * 10_000_000i64);
        }
        let mut position_ms = (pos100 / 10_000) as u64;
        if dur_ms > 0 {
            position_ms = position_ms.min(dur_ms);
        }
        let source = session.SourceAppUserModelId().map(|h| nice_source(&h.to_string())).unwrap_or_default();
        Ok(MediaState { active: !(title.is_empty() && artist.is_empty()), title, artist, album, source, playing, position_ms, duration_ms: dur_ms })
    }

    fn signature(bytes: &[u8]) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        h.finish()
    }

    fn read_thumbnail(r: windows::Storage::Streams::IRandomAccessStreamReference) -> Option<Vec<u8>> {
        let stream = r.OpenReadAsync().ok()?.get().ok()?;
        let ras = stream.cast::<IRandomAccessStream>().ok()?;
        let size = ras.Size().ok()?;
        if size == 0 || size > 16 * 1024 * 1024 {
            return None;
        }
        let input = ras.GetInputStreamAt(0).ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        reader.LoadAsync(size as u32).ok()?.get().ok()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf).ok()?;
        Some(buf)
    }
}
