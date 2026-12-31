//! Text: glyphs are rasterised by `fontdue` (cached) and blended into a premultiplied RGBA pixmap.
//! Several fonts can be given: for every character the first font that has it is used (Latin / Cyrillic from Segoe UI,
//! CJK and symbols from the next ones).

use fontdue::{Font, FontSettings, Metrics};
use std::collections::HashMap;
use tiny_skia::Pixmap;

type Key = (bool, u8, u16, u32);

pub struct Fonts {
    regular: Vec<Font>,
    bold: Vec<Font>,
    /// the thin face for very big digits
    light: Option<Box<Fonts>>,
    cache: HashMap<Key, (Metrics, Vec<u8>)>,
    /// big fonts (CJK) that are read only when a character is not found in the others
    lazy: Vec<String>,
    lazy_done: bool,
}

impl Fonts {
    pub fn from_data(regular: Vec<Vec<u8>>, bold: Vec<Vec<u8>>) -> Option<Fonts> {
        let load = |list: Vec<Vec<u8>>| -> Vec<Font> {
            list.into_iter().filter_map(|d| Font::from_bytes(d, FontSettings::default()).ok()).collect()
        };
        let regular = load(regular);
        let bold = load(bold);
        if regular.is_empty() {
            return None;
        }
        Some(Fonts { regular, bold, light: None, cache: HashMap::new(), lazy: Vec::new(), lazy_done: false })
    }

    /// Fonts that every Windows has. The big Japanese / Chinese / Korean ones are loaded only if a title needs them.
    pub fn system() -> Option<Fonts> {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        let read = |names: &[&str]| -> Vec<Vec<u8>> {
            names.iter().filter_map(|n| std::fs::read(format!("{}\\Fonts\\{}", dir, n)).ok()).collect()
        };
        let mut f = Fonts::from_data(read(&["segoeui.ttf", "seguisym.ttf", "arial.ttf"]), read(&["segoeuib.ttf"]))?;
        f.lazy = ["YuGothM.ttc", "msyh.ttc", "malgun.ttf"].iter().map(|n| format!("{}\\Fonts\\{}", dir, n)).collect();
        f.light = Fonts::from_data(read(&["segoeuil.ttf"]), Vec::new()).map(Box::new);
        Some(f)
    }

    /// Only the two faces the drawer needs (the big ones stay with the pill).
    pub fn plain() -> Option<Fonts> {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        let read = |n: &str| std::fs::read(format!("{}\\Fonts\\{}", dir, n)).ok();
        let mut f = Fonts::from_data(read("segoeui.ttf").into_iter().collect(), read("segoeuib.ttf").into_iter().collect())?;
        f.lazy = ["seguisym.ttf", "YuGothM.ttc", "msyh.ttc", "malgun.ttf"].iter().map(|n| format!("{}\\Fonts\\{}", dir, n)).collect();
        Some(f)
    }

    /// The thin face, or the usual one where there is none.
    pub fn light(&mut self) -> &mut Fonts {
        if self.light.is_some() {
            self.light.as_mut().unwrap()
        } else {
            self
        }
    }

    fn pick(&mut self, bold: bool, ch: char) -> (bool, usize, u16) {
        for round in 0..2 {
            if bold {
                for (i, f) in self.bold.iter().enumerate() {
                    let g = f.lookup_glyph_index(ch);
                    if g != 0 {
                        return (true, i, g);
                    }
                }
            }
            for (i, f) in self.regular.iter().enumerate() {
                let g = f.lookup_glyph_index(ch);
                if g != 0 {
                    return (false, i, g);
                }
            }
            if round == 0 && !self.lazy_done {
                self.lazy_done = true;
                for path in self.lazy.clone() {
                    if let Ok(d) = std::fs::read(&path) {
                        if let Ok(f) = Font::from_bytes(d, FontSettings::default()) {
                            self.regular.push(f);
                        }
                    }
                }
            } else {
                break;
            }
        }
        (false, 0, 0)
    }

    fn glyph(&mut self, bold: bool, ch: char, px: f32) -> (Metrics, &[u8]) {
        let (b, i, g) = self.pick(bold, ch);
        let key: Key = (b, i as u8, g, (px * 8.0) as u32);
        if !self.cache.contains_key(&key) {
            let font = if b { &self.bold[i] } else { &self.regular[i] };
            let r = font.rasterize_indexed(g, px);
            if self.cache.len() > 4000 {
                self.cache.clear();
            }
            self.cache.insert(key, r);
        }
        let e = &self.cache[&key];
        (e.0, &e.1)
    }

    pub fn measure(&mut self, text: &str, px: f32, bold: bool) -> f32 {
        let mut w = 0.0;
        for ch in text.chars() {
            w += self.glyph(bold, ch, px).0.advance_width;
        }
        w
    }

    /// Cuts the text with an ellipsis so that it fits into `max_w` pixels.
    pub fn fit(&mut self, text: &str, px: f32, bold: bool, max_w: f32) -> String {
        if self.measure(text, px, bold) <= max_w {
            return text.to_string();
        }
        let dots = self.measure("…", px, bold);
        let mut out = String::new();
        let mut w = 0.0;
        for ch in text.chars() {
            let a = self.glyph(bold, ch, px).0.advance_width;
            if w + a + dots > max_w {
                break;
            }
            w += a;
            out.push(ch);
        }
        out.trim_end().to_string() + "…"
    }

    /// Word wrap into at most `max_lines` lines (the last one gets an ellipsis if the text does not fit).
    pub fn wrap(&mut self, text: &str, px: f32, bold: bool, max_w: f32, max_lines: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut cur_w = 0.0;
        let space = self.measure(" ", px, bold);
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut i = 0;
        while i < words.len() {
            let w = words[i];
            let ww = self.measure(w, px, bold);
            if cur.is_empty() {
                if ww > max_w {
                    // a very long word: break it by characters
                    let part = self.fit(w, px, bold, max_w);
                    lines.push(part);
                    i += 1;
                    continue;
                }
                cur = w.to_string();
                cur_w = ww;
                i += 1;
            } else if cur_w + space + ww <= max_w {
                cur.push(' ');
                cur.push_str(w);
                cur_w += space + ww;
                i += 1;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0.0;
            }
            if lines.len() == max_lines {
                break;
            }
        }
        if !cur.is_empty() && lines.len() < max_lines {
            lines.push(cur);
        } else if !cur.is_empty() || i < words.len() {
            // did not fit: mark the last line
            if let Some(last) = lines.last_mut() {
                let l = last.clone() + "…";
                *last = self.fit(&l, px, bold, max_w);
                if !last.ends_with('…') {
                    *last = self.fit(&(last.clone() + " …"), px, bold, max_w);
                }
            }
        }
        lines
    }

    /// Draws one line; `x` is the pen position, `baseline` the baseline; returns the width.
    pub fn draw(&mut self, pm: &mut Pixmap, text: &str, x: f32, baseline: f32, px: f32, color: [u8; 4], bold: bool) -> f32 {
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let mut pen = x;
        for ch in text.chars() {
            let (m, bmp) = self.glyph(bold, ch, px);
            if m.width > 0 && m.height > 0 {
                let gx = (pen + m.xmin as f32).round() as i32;
                let gy = (baseline - m.ymin as f32 - m.height as f32).round() as i32;
                blit(pm.data_mut(), pw, ph, bmp, m.width as i32, m.height as i32, gx, gy, color);
            }
            pen += m.advance_width;
        }
        pen - x
    }

    /// Draws the text with its right end at `right`.
    pub fn draw_right(&mut self, pm: &mut Pixmap, text: &str, right: f32, baseline: f32, px: f32, color: [u8; 4], bold: bool) {
        let w = self.measure(text, px, bold);
        self.draw(pm, text, right - w, baseline, px, color, bold);
    }

    /// Draws the text centred around `cx`.
    pub fn draw_center(&mut self, pm: &mut Pixmap, text: &str, cx: f32, baseline: f32, px: f32, color: [u8; 4], bold: bool) {
        let w = self.measure(text, px, bold);
        self.draw(pm, text, cx - w / 2.0, baseline, px, color, bold);
    }
}

#[allow(clippy::too_many_arguments)]
fn blit(dst: &mut [u8], dw: i32, dh: i32, cov: &[u8], gw: i32, gh: i32, gx: i32, gy: i32, color: [u8; 4]) {
    let ca = color[3] as u32;
    for row in 0..gh {
        let y = gy + row;
        if y < 0 || y >= dh {
            continue;
        }
        for col in 0..gw {
            let x = gx + col;
            if x < 0 || x >= dw {
                continue;
            }
            let c = cov[(row * gw + col) as usize] as u32;
            if c == 0 {
                continue;
            }
            // source alpha 0..255
            let sa = (c * ca + 127) / 255;
            let o = ((y * dw + x) * 4) as usize;
            let inv = 255 - sa;
            for k in 0..3 {
                let s = (color[k] as u32 * sa + 127) / 255;
                dst[o + k] = (s + (dst[o + k] as u32 * inv + 127) / 255).min(255) as u8;
            }
            dst[o + 3] = (sa + (dst[o + 3] as u32 * inv + 127) / 255).min(255) as u8;
        }
    }
}
