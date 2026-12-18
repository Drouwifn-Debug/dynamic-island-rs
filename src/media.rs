//! Plain data that travels between the media thread (Windows) and the interface.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaState {
    /// there is a media session at all
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// name of the player, e.g. "Spotify"
    pub source: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
}

/// A decoded cover: straight RGBA, not larger than 256 pixels.
pub struct Cover {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Commands from the interface to the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    TogglePlay,
    Next,
    Prev,
    SeekMs(u64),
    /// 0..1
    Volume(f32),
    /// mute / unmute the sound
    ToggleMute,
}

/// Decodes png / jpeg / bmp bytes into a square cover of at most 256 px.
pub fn decode_cover(bytes: &[u8]) -> Option<Cover> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.to_rgba8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    // central square
    let side = w.min(h);
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    let sq = image::imageops::crop_imm(&img, x0, y0, side, side).to_image();
    let target = side.min(256);
    let out = if target < side { image::imageops::resize(&sq, target, target, image::imageops::FilterType::Triangle) } else { sq };
    Some(Cover { w: out.width() as usize, h: out.height() as usize, rgba: out.into_raw() })
}
