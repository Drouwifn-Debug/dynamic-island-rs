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

/// The address of the cover in an answer of api.deezer.com/search.
pub fn deezer_cover(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let album = &v["data"][0]["album"];
    ["cover_big", "cover_medium"].iter().find_map(|k| album[*k].as_str().filter(|u| !u.is_empty())).map(str::to_string)
}

/// The same in an answer of itunes.apple.com/search: it names a small picture, a bigger one is asked for.
pub fn itunes_cover(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v["results"][0]["artworkUrl100"].as_str().map(|u| u.replace("100x100", "512x512"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_are_found_in_the_answers_of_the_services() {
        let deezer = r#"{"data":[{"title":"x","album":{"cover_medium":"https://a/m.jpg","cover_big":"https://a/b.jpg"}}],"total":1}"#;
        assert_eq!(deezer_cover(deezer).as_deref(), Some("https://a/b.jpg"));
        assert_eq!(deezer_cover(r#"{"data":[{"album":{"cover_big":"","cover_medium":"https://a/m.jpg"}}]}"#).as_deref(), Some("https://a/m.jpg"));
        assert_eq!(deezer_cover(r#"{"data":[],"total":0}"#), None);
        assert_eq!(deezer_cover("<html>"), None);
        let itunes = r#"{"resultCount":1,"results":[{"artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/a/100x100bb.jpg"}]}"#;
        assert_eq!(itunes_cover(itunes).as_deref(), Some("https://is1-ssl.mzstatic.com/image/thumb/a/512x512bb.jpg"));
        assert_eq!(itunes_cover(r#"{"resultCount":0,"results":[]}"#), None);
    }
}
