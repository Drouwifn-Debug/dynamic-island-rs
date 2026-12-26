//! The "Система" tab: four cards (processor, graphics card, memory, network), each with a chart of the last minute.
//!
//! Platform independent: the Windows layer sends a `SysSample` once a second, this module keeps the history, animates and
//! draws. The numbers (layout, colours, the placeholders that shimmer until the first reading, the red of a card that is
//! nearly full) come from the PowerShell island.

use crate::draw::*;
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use std::hash::{Hash, Hasher};
use tiny_skia::*;

/// Points in a chart: a minute, one reading a second.
pub const N: usize = 61;
const PLOT_W: f32 = 264.0;
const PLOT_H: f32 = 104.0;
const STEP: f32 = PLOT_W / (N as f32 - 1.0);

/// The area of the cards (DIP): the section of the old island (margin 26, 62, 26, 22 in a panel of 660 x 520).
pub const W: f32 = 608.0;
pub const H: f32 = 436.0;
const CARD_W: f32 = 298.0;
const CARD_H: f32 = 212.0;
const GAP: f32 = 12.0;

// Segoe UI as WPF lays it out
const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

const HOT: [u8; 3] = [255, 69, 58];
const ORANGE: [u8; 4] = [255, 159, 10, 255];
const TMP_OK: [u8; 4] = [255, 255, 255, 242];
const TMP_WARM: [u8; 4] = [255, 179, 64, 255];
const TMP_HOT: [u8; 4] = [255, 106, 95, 255];

/// What the Windows sampler reports once a second. A negative number means "not known".
#[derive(Clone, Debug, PartialEq)]
pub struct SysSample {
    /// processor load, %
    pub cpu: f32,
    pub cpu_name: String,
    pub threads: u32,
    /// degrees Celsius
    pub cpu_temp: f32,
    /// graphics card load, %
    pub gpu: f32,
    pub gpu_name: String,
    /// video memory in use / in all, GB
    pub vram: f32,
    pub vram_total: f32,
    pub gpu_temp: f32,
    /// memory in use, %, and in GB
    pub ram: f32,
    pub ram_used: f32,
    pub ram_total: f32,
    /// bytes per second
    pub net_down: f32,
    pub net_up: f32,
}

impl SysSample {
    /// Nothing is known yet.
    pub fn blank() -> SysSample {
        SysSample {
            cpu: -1.0,
            cpu_name: String::new(),
            threads: 0,
            cpu_temp: -1.0,
            gpu: -1.0,
            gpu_name: String::new(),
            vram: -1.0,
            vram_total: 0.0,
            gpu_temp: -1.0,
            ram: -1.0,
            ram_used: 0.0,
            ram_total: 0.0,
            net_down: -1.0,
            net_up: -1.0,
        }
    }
}

/// One decimal with a comma, like in the Russian version: 8,3
pub fn fmt1(v: f32) -> String {
    // halves go away from zero, like in .NET (8.25 -> 8,3)
    format!("{:.1}", (v * 10.0).round() / 10.0).replace('.', ",")
}

/// A speed in bytes per second: 12 Б/с, 340 КБ/с, 1,2 МБ/с
pub fn fmt_speed(b: f32) -> String {
    if b >= 1_048_576.0 {
        format!("{} МБ/с", fmt1(b / 1_048_576.0))
    } else if b >= 1024.0 {
        format!("{} КБ/с", (b / 1024.0).round() as i64)
    } else {
        format!("{} Б/с", b.round() as i64)
    }
}

struct Card {
    label: &'static str,
    rgb: [u8; 3],
    val: String,
    sub: String,
    tmp: String,
    tmp_col: [u8; 4],
    /// percent (0..100) of the processor, graphics card, memory; the download speed (bytes/s) of the network
    hist: Vec<f32>,
    /// the upload speed of the network
    hist2: Vec<f32>,
    hot: bool,
    /// the chart glides one step to the left while a new point arrives (DIP, from `STEP` down to 0)
    scroll: Tween,
    /// opacity of the grey placeholders / of the real numbers and the chart
    sk: Tween,
    real: Tween,
}

impl Card {
    fn new(label: &'static str, rgb: [u8; 3], net: bool) -> Card {
        Card {
            label,
            rgb,
            val: "—".into(),
            sub: String::new(),
            tmp: String::new(),
            tmp_col: if net { ORANGE } else { TMP_OK },
            hist: vec![0.0; N],
            hist2: vec![0.0; N],
            hot: false,
            scroll: Tween::new(0.0),
            sk: Tween::new(0.0),
            real: Tween::new(1.0),
        }
    }

    fn reset(&mut self, net: bool) {
        self.val = "—".into();
        self.sub.clear();
        self.tmp.clear();
        self.tmp_col = if net { ORANGE } else { TMP_OK };
        self.hist = vec![0.0; N];
        self.hist2 = vec![0.0; N];
        self.hot = false;
        self.scroll.set(0.0);
    }

    fn glide(&mut self) {
        self.scroll.set(STEP);
        self.scroll.go(0.0, 1.0, Ease::Linear);
    }
}

pub struct SysView {
    cards: [Card; 4],
    clock: f32,
    skel_on: bool,
    skel_at: f32,
    /// grows with every reading: the picture has to be drawn again
    rev: u32,
}

impl Default for SysView {
    fn default() -> Self {
        SysView::new()
    }
}

impl SysView {
    pub fn new() -> SysView {
        SysView {
            cards: [Card::new("Процессор", [10, 132, 255], false), Card::new("Видеокарта", [48, 209, 88], false), Card::new("Память", [191, 90, 242], false), Card::new("Сеть", [100, 210, 255], true)],
            clock: 0.0,
            skel_on: false,
            skel_at: 0.0,
            rev: 0,
        }
    }

    /// The tab opens: empty charts, grey placeholders that shimmer until the first reading comes (no "—", no empty chart).
    pub fn reset(&mut self) {
        for (i, c) in self.cards.iter_mut().enumerate() {
            c.reset(i == 3);
            c.sk.set(1.0);
            c.real.set(0.0);
        }
        self.skel_on = true;
        self.skel_at = self.clock;
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn skeleton(&self) -> bool {
        self.skel_on
    }

    /// The reading of the last second.
    pub fn receive(&mut self, s: &SysSample) {
        // processor
        let sub = if s.cpu_name.is_empty() { format!("{} потоков", s.threads) } else { format!("{} · {} потоков", s.cpu_name, s.threads) };
        if s.cpu >= 0.0 {
            self.push(0, s.cpu, format!("{}%", s.cpu.round() as i32), sub);
        }
        self.set_temp(0, s.cpu_temp);
        // graphics card
        if s.gpu >= 0.0 {
            let mut gsub = s.gpu_name.clone();
            if s.vram >= 0.0 {
                let mut v = format!("VRAM {}", fmt1(s.vram));
                if s.vram_total > 0.1 {
                    v += &format!(" / {}", fmt1(s.vram_total));
                }
                v += " ГБ";
                gsub = if gsub.is_empty() { v } else { format!("{} · {}", gsub, v) };
            }
            self.push(1, s.gpu, format!("{}%", s.gpu.round() as i32), gsub);
        } else {
            let sub = if s.gpu_name.is_empty() { "Нет данных о нагрузке видеокарты".to_string() } else { format!("{} · нет данных о нагрузке", s.gpu_name) };
            self.push(1, 0.0, "—".into(), sub);
        }
        self.set_temp(1, s.gpu_temp);
        // memory
        if s.ram >= 0.0 {
            self.push(2, s.ram, format!("{}%", s.ram.round() as i32), format!("Занято {} из {} ГБ", fmt1(s.ram_used), fmt1(s.ram_total)));
        }
        // network
        if s.net_down >= 0.0 {
            let c = &mut self.cards[3];
            c.hist.remove(0);
            c.hist.push(s.net_down);
            c.hist2.remove(0);
            c.hist2.push(s.net_up.max(0.0));
            c.glide();
            c.val = format!("↓ {}", fmt_speed(s.net_down));
            c.tmp = format!("↑ {}", fmt_speed(s.net_up.max(0.0)));
            c.sub = "Загрузка · отдача".into();
        }
        if self.skel_on {
            self.hide_skeleton();
        }
        self.rev = self.rev.wrapping_add(1);
    }

    fn push(&mut self, i: usize, v: f32, val: String, sub: String) {
        let c = &mut self.cards[i];
        c.hist.remove(0);
        c.hist.push(v.clamp(0.0, 100.0));
        c.glide();
        c.val = val;
        c.sub = sub;
        c.hot = v >= 90.0;
    }

    fn set_temp(&mut self, i: usize, t: f32) {
        let c = &mut self.cards[i];
        if t < 0.0 {
            c.tmp.clear();
            return;
        }
        c.tmp = format!("{} °C", t.round() as i32);
        c.tmp_col = if t >= 85.0 {
            TMP_HOT
        } else if t >= 70.0 {
            TMP_WARM
        } else {
            TMP_OK
        };
    }

    /// The placeholders melt away and the real numbers appear card by card (70 ms apart).
    fn hide_skeleton(&mut self) {
        if !self.skel_on {
            return;
        }
        self.skel_on = false;
        for (i, c) in self.cards.iter_mut().enumerate() {
            let delay = 0.07 * i as f32;
            c.sk.go_after(0.0, 0.24, delay, Ease::Linear);
            c.real.set(0.0);
            c.real.go_after(1.0, 0.32, delay, Ease::Linear);
        }
    }

    /// Moves the animations. Returns true while the picture is alive (something glides, fades or shimmers).
    pub fn tick(&mut self, dt: f32) -> bool {
        self.clock += dt;
        // after 8 s the placeholders give up, so they never hang forever
        if self.skel_on && self.clock - self.skel_at > 8.0 {
            self.hide_skeleton();
        }
        let mut live = self.skel_on;
        for c in self.cards.iter_mut() {
            live |= c.scroll.step(dt);
            live |= c.sk.step(dt);
            live |= c.real.step(dt);
            live |= c.sk.v > 0.003;
        }
        live
    }

    pub fn live(&self) -> bool {
        self.skel_on || self.cards.iter().any(|c| c.scroll.active() || c.sk.active() || c.real.active() || c.sk.v > 0.003)
    }

    /// Changes whenever the picture would look different (the glide is counted in quarters of a pixel, the shimmer in 90 steps
    /// per turn), so the panel is drawn again at most about 60 times a second while it lives.
    pub fn key(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.rev.hash(&mut h);
        if self.cards.iter().any(|c| c.sk.v > 0.003) {
            // a step per frame of a 60 Hz screen (a turn takes 1.5 s)
            let phase = ((self.clock / 1.5).fract() * 90.0) as u32;
            phase.hash(&mut h);
        }
        for c in &self.cards {
            ((c.scroll.v * 4.0).round() as i32, (c.sk.v * 64.0) as i32, (c.real.v * 64.0) as i32).hash(&mut h);
        }
        h.finish()
    }

    // ------------------------------------------------------------------ drawing

    /// All four cards on a see-through picture of `W` x `H` DIP.
    pub fn draw(&self, fonts: &mut Fonts, s: f32) -> Pixmap {
        let mut pm = Pixmap::new(((W * s).round() as u32).max(1), ((H * s).round() as u32).max(1)).expect("pixmap");
        for i in 0..4 {
            self.draw_card(&mut pm, fonts, s, i);
        }
        pm
    }

    fn draw_card(&self, pm: &mut Pixmap, fonts: &mut Fonts, s: f32, i: usize) {
        let c = &self.cards[i];
        let net = i == 3;
        let (cx, cy) = ((i % 2) as f32 * (CARD_W + GAP), (i / 2) as f32 * (CARD_H + GAP));
        // the card: a pale plate with a thin border (the border is drawn over the plate)
        if let Some(p) = rrect(cx * s, cy * s, CARD_W * s, CARD_H * s, 22.0 * s) {
            fill(pm, &p, [255, 255, 255, 20], None);
        }
        if let Some(p) = rrect((cx + 0.5) * s, (cy + 0.5) * s, (CARD_W - 1.0) * s, (CARD_H - 1.0) * s, 21.5 * s) {
            stroke(pm, &p, [255, 255, 255, 28], s, false, None);
        }
        // inside: border 1 + padding 16, 12, 16, 11; rows: header (auto), chart (the rest), captions (auto)
        let (ix, iy) = (cx + 17.0, cy + 13.0);
        let vsz = if net { 20.0 } else { 24.0 };
        let h0 = vsz * LINE;
        let fh = 11.0 * LINE;
        let row1 = (CARD_H - 2.0 - 12.0 - 11.0) - h0 - fh;
        let py = iy + h0 + (row1 - (PLOT_H + 8.0)) / 2.0 + 4.0;
        let fy = iy + h0 + row1;
        let right = (ix + PLOT_W) * s;
        let ra = c.real.v.clamp(0.0, 1.0);
        let sa = c.sk.v.clamp(0.0, 1.0);
        let dot = if c.hot { HOT } else { c.rgb };
        let fade = |col: [u8; 4], k: f32| [col[0], col[1], col[2], (col[3] as f32 * k).round() as u8];

        // header: the coloured dot and the name on the left, the big number on the right
        let lh = 13.0 * LINE;
        let ltop = iy + (h0 - lh) / 2.0;
        circle(pm, (ix + 4.0) * s, (ltop + lh / 2.0 + 0.5) * s, 4.0 * s, [dot[0], dot[1], dot[2], 255]);
        fonts.draw(pm, c.label, (ix + 16.0) * s, (ltop + ASC * 13.0) * s, 13.0 * s, [255, 255, 255, 255], true);
        if ra > 0.003 {
            fonts.draw_right(pm, &c.val, right, (iy + ASC * vsz) * s, vsz * s, fade([255, 255, 255, 255], ra), true);
        }

        // the chart
        if ra > 0.003 {
            if let Some(p) = self.plot(c, s, net) {
                let paint = PixmapPaint { opacity: ra, ..PixmapPaint::default() };
                pm.draw_pixmap((ix * s).round() as i32, (py * s).round() as i32, p.as_ref(), &paint, Transform::identity(), None);
            }
        }

        // captions: what it is on the left, the temperature (the upload speed) on the right
        if ra > 0.003 {
            let sub = fonts.fit(&c.sub, 10.5 * s, false, 170.0 * s);
            fonts.draw(pm, &sub, ix * s, (fy + ASC * 10.5) * s, 10.5 * s, fade([255, 255, 255, 160], ra), false);
            fonts.draw_right(pm, &c.tmp, right, (fy + ASC * 11.0) * s, 11.0 * s, fade(c.tmp_col, ra), true);
        }

        // the grey placeholders sit in the very same cells as the real things
        if sa > 0.003 {
            let shift = (self.clock / 1.5).fract() * 2.0 - 1.0;
            let (w1, w3, w4) = if net { (96.0, 96.0, 62.0) } else { (58.0, 150.0, 40.0) };
            let cap = fy + (fh - 9.0) / 2.0;
            shimmer(pm, (ix + PLOT_W - w1) * s, (iy + (h0 - 22.0) / 2.0) * s, w1 * s, 22.0 * s, 8.0 * s, shift, sa);
            shimmer(pm, ix * s, py * s, PLOT_W * s, PLOT_H * s, 14.0 * s, shift, sa);
            shimmer(pm, ix * s, cap * s, w3 * s, 9.0 * s, 4.5 * s, shift, sa);
            shimmer(pm, (ix + PLOT_W - w4) * s, cap * s, w4 * s, 9.0 * s, 4.5 * s, shift, sa);
        }
    }

    /// The chart on its own picture (it is clipped by the picture): the area under the line, the line; the network has a second line.
    fn plot(&self, c: &Card, s: f32, net: bool) -> Option<Pixmap> {
        let mut pm = Pixmap::new(((PLOT_W * s).round() as u32).max(1), ((PLOT_H * s).round() as u32).max(1))?;
        let ox = c.scroll.v;
        // the network: both lines are scaled to the busiest second of the minute (at least 256 KB/s)
        let mx = if net { c.hist.iter().chain(c.hist2.iter()).fold(262_144.0f32, |a, &b| a.max(b)) } else { 100.0 };
        let at = |i: usize, v: f32| ((i as f32 * STEP + ox) * s, ((PLOT_H - 3.0) - v / mx * (PLOT_H - 8.0)) * s);
        let (line, area) = if c.hot { ([HOT[0], HOT[1], HOT[2], 255], [HOT[0], HOT[1], HOT[2], 51]) } else { ([c.rgb[0], c.rgb[1], c.rgb[2], 255], [c.rgb[0], c.rgb[1], c.rgb[2], 46]) };

        let mut line_path = PathBuilder::new();
        for (i, v) in c.hist.iter().enumerate() {
            let p = at(i, *v);
            if i == 0 {
                line_path.move_to(p.0, p.1);
            } else {
                line_path.line_to(p.0, p.1);
            }
        }
        let line_path = line_path.finish()?;

        let mut area_path = PathBuilder::new();
        for (i, v) in c.hist.iter().enumerate() {
            let p = at(i, *v);
            if i == 0 {
                area_path.move_to(p.0, p.1);
            } else {
                area_path.line_to(p.0, p.1);
            }
        }
        area_path.line_to((PLOT_W + ox) * s, PLOT_H * s);
        area_path.line_to(ox * s, PLOT_H * s);
        area_path.close();
        if let Some(a) = area_path.finish() {
            fill(&mut pm, &a, area, None);
        }
        stroke(&mut pm, &line_path, line, 1.8 * s, true, None);

        if net {
            let mut up = PathBuilder::new();
            for (i, v) in c.hist2.iter().enumerate() {
                let p = at(i, *v);
                if i == 0 {
                    up.move_to(p.0, p.1);
                } else {
                    up.line_to(p.0, p.1);
                }
            }
            if let Some(u) = up.finish() {
                stroke(&mut pm, &u, ORANGE, 1.6 * s, true, None);
            }
        }
        Some(pm)
    }

    #[cfg(test)]
    fn texts(&self, i: usize) -> (String, String, String) {
        (self.cards[i].val.clone(), self.cards[i].sub.clone(), self.cards[i].tmp.clone())
    }
}

/// A grey placeholder with a light that glides over it: a gradient of the width of the bar, moved by `shift` bar widths.
#[allow(clippy::too_many_arguments)]
fn shimmer(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, shift: f32, alpha: f32) {
    let Some(path) = rrect(x, y, w, h, r) else { return };
    let col = |a: f32| Color::from_rgba8(255, 255, 255, (a * alpha * 255.0).round().clamp(0.0, 255.0) as u8);
    let stops = vec![GradientStop::new(0.0, col(0.13)), GradientStop::new(0.36, col(0.13)), GradientStop::new(0.5, col(0.27)), GradientStop::new(0.64, col(0.13)), GradientStop::new(1.0, col(0.13))];
    if let Some(sh) = LinearGradient::new(Point::from_xy(x + shift * w, y), Point::from_xy(x + w + shift * w, y), stops, SpreadMode::Pad, Transform::identity()) {
        fill_shader(pm, &path, sh, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_fonts() -> Option<Fonts> {
        let data = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").ok()?;
        Fonts::from_data(vec![data.clone()], vec![data])
    }

    fn sample() -> SysSample {
        SysSample {
            cpu: 37.4,
            cpu_name: "Test CPU 3000".into(),
            threads: 12,
            cpu_temp: 72.0,
            gpu: 95.0,
            gpu_name: "Test GPU".into(),
            vram: 3.25,
            vram_total: 8.0,
            gpu_temp: 60.0,
            ram: 58.0,
            ram_used: 9.3,
            ram_total: 16.0,
            net_down: 1_500_000.0,
            net_up: 20_000.0,
        }
    }

    #[test]
    fn formats_like_the_old_island() {
        assert_eq!(fmt1(8.25), "8,3");
        assert_eq!(fmt_speed(12.0), "12 Б/с");
        assert_eq!(fmt_speed(340.0 * 1024.0), "340 КБ/с");
        assert_eq!(fmt_speed(1_500_000.0), "1,4 МБ/с");
    }

    #[test]
    fn placeholders_give_way_to_the_numbers() {
        let mut v = SysView::new();
        v.reset();
        assert!(v.skeleton());
        // nothing comes for a while: they stay
        for _ in 0..60 {
            v.tick(1.0 / 60.0);
        }
        assert!(v.skeleton());
        v.receive(&sample());
        assert!(!v.skeleton());
        for _ in 0..90 {
            v.tick(1.0 / 60.0);
        }
        assert!(!v.live());
        let (val, sub, tmp) = v.texts(0);
        assert_eq!((val.as_str(), tmp.as_str()), ("37%", "72 °C"));
        assert_eq!(sub, "Test CPU 3000 · 12 потоков");
        let (val, sub, _) = v.texts(1);
        assert_eq!(val, "95%");
        assert_eq!(sub, "Test GPU · VRAM 3,3 / 8,0 ГБ");
        let (val, sub, _) = v.texts(2);
        assert_eq!((val.as_str(), sub.as_str()), ("58%", "Занято 9,3 из 16,0 ГБ"));
        let (val, sub, tmp) = v.texts(3);
        assert_eq!((val.as_str(), sub.as_str(), tmp.as_str()), ("↓ 1,4 МБ/с", "Загрузка · отдача", "↑ 20 КБ/с"));
    }

    #[test]
    fn the_placeholders_give_up_after_eight_seconds() {
        let mut v = SysView::new();
        v.reset();
        for _ in 0..(8 * 60 + 30) {
            v.tick(1.0 / 60.0);
        }
        assert!(!v.skeleton());
    }

    #[test]
    fn a_card_that_is_nearly_full_turns_red_and_unknown_gpu_is_said_so() {
        let mut v = SysView::new();
        v.reset();
        let mut s = sample();
        s.gpu = -1.0;
        s.gpu_temp = -1.0;
        s.cpu = 93.0;
        v.receive(&s);
        assert!(v.cards[0].hot);
        assert!(!v.cards[1].hot);
        assert_eq!(v.texts(1).1, "Test GPU · нет данных о нагрузке");
        assert_eq!(v.texts(1).0, "—");
        assert_eq!(v.texts(1).2, "");
    }

    #[test]
    fn the_chart_glides_and_the_picture_changes_only_a_little_at_a_time() {
        let mut v = SysView::new();
        v.reset();
        v.receive(&sample());
        for _ in 0..90 {
            v.tick(1.0 / 60.0);
        }
        let k0 = v.key();
        v.receive(&sample());
        let k1 = v.key();
        assert_ne!(k0, k1);
        // 1 s of gliding: about 18 different pictures, not 60
        let mut keys = std::collections::HashSet::new();
        for _ in 0..60 {
            v.tick(1.0 / 60.0);
            keys.insert(v.key());
        }
        assert!(keys.len() >= 10 && keys.len() <= 24, "{} pictures", keys.len());
    }

    #[test]
    fn draws_the_cards() {
        let Some(mut fonts) = test_fonts() else { return };
        let mut v = SysView::new();
        v.reset();
        for _ in 0..10 {
            v.tick(1.0 / 60.0);
        }
        let ph = v.draw(&mut fonts, 1.0);
        assert_eq!((ph.width(), ph.height()), (608, 436));
        assert!(ph.data().chunks_exact(4).any(|p| p[3] > 0));
        v.receive(&sample());
        for _ in 0..90 {
            v.tick(1.0 / 60.0);
        }
        let p2 = v.draw(&mut fonts, 2.0);
        assert_eq!((p2.width(), p2.height()), (1216, 872));
        // the chart has the colour of the red card (the processor is at 37 %, the graphics card at 95 %)
        let red = p2.data().chunks_exact(4).filter(|p| p[0] > 200 && p[1] < 120 && p[2] < 110 && p[3] > 200).count();
        assert!(red > 100, "red pixels: {}", red);
    }
}
