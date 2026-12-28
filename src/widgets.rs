//! Small controls shared by the tabs: the hover / press animation of a button, the look of a slider, the plate of an icon button.
//! The numbers come from the styles of the PowerShell (WPF) island.

use crate::draw::*;
use crate::text::Fonts;
use crate::tween::{Ease, Tween};
use tiny_skia::*;

const ASC: f32 = 1.079;
const LINE: f32 = 1.33;

pub(crate) fn white(a: f32) -> [u8; 4] {
    [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8]
}

pub(crate) type Rect4 = (f32, f32, f32, f32);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// close, mute, "Текст"
    Ico,
    /// previous, play, next
    Transport,
    Tab,
    /// a wide card that can be clicked (a row of the clipboard history: the `ClipCard` style)
    Row,
    /// a tile of a site (the `SiteTile` style): it swells with a little overshoot and sinks when pressed
    Tile,
    /// a colour dot (the `DotBtn` style): a ring fades in (`hov`) while it swells
    Dot,
    /// a big button of the shelf (the `RowBtn` style): a faint glow, it swells a little and sinks when pressed
    Plate,
}

/// The hover glow and the scale of a button: the four storyboards of its style (enter, leave, press, release).
#[derive(Clone, Copy)]
pub(crate) struct Btn {
    pub(crate) hov: Tween,
    pub(crate) sc: Tween,
    pub(crate) over: bool,
    pub(crate) pressed: bool,
}

impl Btn {
    pub(crate) fn new() -> Btn {
        Btn { hov: Tween::new(0.0), sc: Tween::new(1.0), over: false, pressed: false }
    }

    pub(crate) fn update(&mut self, kind: Kind, over: bool, pressed: bool) {
        use Ease::*;
        if pressed != self.pressed {
            self.pressed = pressed;
            if pressed {
                match kind {
                    Kind::Ico => {
                        self.hov.go(0.26, 0.07, Linear);
                        self.sc.go(0.95, 0.08, CubicOut);
                    }
                    Kind::Transport => {
                        self.hov.go(0.24, 0.06, Linear);
                        self.sc.go(0.86, 0.07, Linear);
                    }
                    Kind::Tab => self.sc.go(0.95, 0.08, CubicOut),
                    Kind::Row => {
                        self.hov.go(0.22, 0.07, Linear);
                        self.sc.go(0.985, 0.08, CubicOut);
                    }
                    Kind::Tile => {
                        self.hov.go(0.22, 0.07, Linear);
                        self.sc.go(0.94, 0.08, CubicOut);
                    }
                    Kind::Dot => self.sc.go(0.88, 0.08, CubicOut),
                    Kind::Plate => {
                        self.hov.go(0.2, 0.07, Linear);
                        self.sc.go(0.972, 0.08, CubicOut);
                    }
                }
            } else {
                match kind {
                    Kind::Ico => {
                        self.hov.go(0.14, 0.20, Linear);
                        self.sc.go(1.045, 0.34, BackOut(0.6));
                    }
                    Kind::Transport => {
                        self.hov.go(0.12, 0.20, Linear);
                        self.sc.go(1.06, 0.34, BackOut(0.7));
                    }
                    Kind::Tab => self.sc.go(1.04, 0.30, BackOut(0.6)),
                    Kind::Row => {
                        self.hov.go(0.11, 0.20, Linear);
                        self.sc.go(1.012, 0.30, BackOut(0.6));
                    }
                    Kind::Tile => {
                        self.hov.go(0.11, 0.20, Linear);
                        self.sc.go(1.05, 0.30, BackOut(0.6));
                    }
                    Kind::Dot => self.sc.go(1.2, 0.30, BackOut(0.6)),
                    Kind::Plate => {
                        self.hov.go(0.10, 0.20, Linear);
                        self.sc.go(1.012, 0.30, BackOut(0.6));
                    }
                }
            }
        }
        if over != self.over {
            self.over = over;
            if over {
                match kind {
                    Kind::Ico => {
                        self.hov.go(0.14, 0.16, Linear);
                        self.sc.go(1.045, 0.20, CubicOut);
                    }
                    Kind::Transport => {
                        self.hov.go(0.12, 0.15, Linear);
                        self.sc.go(1.06, 0.15, Linear);
                    }
                    Kind::Tab => {
                        self.hov.go(0.10, 0.16, Linear);
                        self.sc.go(1.04, 0.20, CubicOut);
                    }
                    Kind::Row => {
                        self.hov.go(0.11, 0.16, Linear);
                        self.sc.go(1.012, 0.20, CubicOut);
                    }
                    Kind::Tile => {
                        self.hov.go(0.11, 0.18, Linear);
                        self.sc.go(1.05, 0.34, BackOut(0.6));
                    }
                    Kind::Dot => {
                        self.hov.go(1.0, 0.18, Linear);
                        self.sc.go(1.2, 0.34, BackOut(0.6));
                    }
                    Kind::Plate => {
                        self.hov.go(0.10, 0.16, Linear);
                        self.sc.go(1.012, 0.20, CubicOut);
                    }
                }
            } else {
                match kind {
                    Kind::Ico => {
                        self.hov.go(0.0, 0.30, Linear);
                        self.sc.go(1.0, 0.30, CubicOut);
                    }
                    Kind::Transport => {
                        self.hov.go(0.0, 0.25, Linear);
                        self.sc.go(1.0, 0.25, Linear);
                    }
                    Kind::Tab | Kind::Row | Kind::Tile | Kind::Dot | Kind::Plate => {
                        self.hov.go(0.0, 0.30, Linear);
                        self.sc.go(1.0, 0.30, CubicOut);
                    }
                }
            }
        }
    }

    pub(crate) fn step(&mut self, dt: f32) -> bool {
        let a = self.hov.step(dt);
        let b = self.sc.step(dt);
        a || b
    }
}

/// A slider (progress / volume): the bar thickens, the knob pops in, the bubble shows.
#[derive(Clone, Copy)]
pub(crate) struct Slider {
    pub(crate) th: Tween,
    pub(crate) knob_a: Tween,
    pub(crate) knob_s: Tween,
    pub(crate) tip_a: Tween,
    pub(crate) hover: bool,
    pub(crate) drag: bool,
}

impl Slider {
    pub(crate) fn new() -> Slider {
        Slider { th: Tween::new(6.0), knob_a: Tween::new(0.0), knob_s: Tween::new(0.5), tip_a: Tween::new(0.0), hover: false, drag: false }
    }

    pub(crate) fn update(&mut self, hover: bool, drag: bool, preview: bool) {
        use Ease::*;
        if hover == self.hover && drag == self.drag {
            return;
        }
        self.hover = hover;
        self.drag = drag;
        let on = hover || drag;
        self.th.go(if on { 10.0 } else { 6.0 }, 0.17, CubicOut);
        self.knob_a.go(if on { 1.0 } else { 0.0 }, 0.15, CubicOut);
        let ks = if drag {
            1.18
        } else if on {
            1.0
        } else {
            0.5
        };
        self.knob_s.go(ks, 0.20, if on { BackOut(0.6) } else { CubicOut });
        let show = drag || (hover && preview);
        self.tip_a.go(if show { 1.0 } else { 0.0 }, 0.13, CubicOut);
    }

    pub(crate) fn step(&mut self, dt: f32) -> bool {
        let r = [self.th.step(dt), self.knob_a.step(dt), self.knob_s.step(dt), self.tip_a.step(dt)];
        r.iter().any(|b| *b)
    }
}

/// The plate of an icon button (close, mute, "Текст"): the rounded background, the white hover glow over it, both scaled
/// around the middle of the button. `bg` = opacity of the background.
pub(crate) fn icon_button(pm: &mut Pixmap, s: f32, r: Rect4, b: Btn, bg: f32, radius: f32) {
    let k = b.sc.v;
    let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    let (w, h) = (r.2 * k, r.3 * k);
    let path = match rrect((cx - w / 2.0) * s, (cy - h / 2.0) * s, w * s, h * s, radius * k * s) {
        Some(p) => p,
        None => return,
    };
    if bg > 0.0 {
        fill(pm, &path, white(bg), None);
    }
    if b.hov.v > 0.003 {
        fill(pm, &path, white(b.hov.v), None);
    }
}

/// A slider of the old island: a rounded track and fill that thicken (6 -> 10 px), a white knob and a bubble with the value.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_slider(pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, frac: f32, sl: Slider, tip: (f32, f32), tip_text: &str, alpha: f32) {
    draw_slider_in(pm, fonts, s, r, frac, sl, tip, tip_text, alpha, [242, 242, 242]);
}

/// The same with the fill in a colour of its own (the progress of the song wears the accent).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_slider_in(pm: &mut Pixmap, fonts: &mut Fonts, s: f32, r: Rect4, frac: f32, sl: Slider, tip: (f32, f32), tip_text: &str, alpha: f32, ink: [u8; 3]) {
    let (x, w) = (r.0, r.2);
    let cy = r.1 + r.3 / 2.0;
    let th = sl.th.v;
    if let Some(p) = rrect(x * s, (cy - th / 2.0) * s, w * s, th * s, 5.0 * s) {
        fill(pm, &p, white(0.2 * alpha), None);
    }
    let fw = w * frac.clamp(0.0, 1.0);
    if fw > 0.3 {
        if let Some(p) = rrect(x * s, (cy - th / 2.0) * s, fw * s, th * s, 5.0 * s) {
            fill(pm, &p, [ink[0], ink[1], ink[2], (255.0 * alpha).round() as u8], None);
        }
    }
    if sl.knob_a.v > 0.01 {
        let kx = x + (fw - 7.0).clamp(0.0, w - 14.0) + 7.0;
        let kr = 7.0 * sl.knob_s.v * s;
        let a = sl.knob_a.v * alpha;
        // the soft shadow of the knob: 5 px blur, 1 px down
        for (grow, al) in [(2.6f32, 0.05f32), (1.7, 0.07), (0.8, 0.09)] {
            circle(pm, kx * s + 0.7 * s, cy * s + 0.9 * s, kr + grow * s, [0, 0, 0, (al * a * 255.0) as u8]);
        }
        circle(pm, kx * s, cy * s, kr, white(a));
    }
    if sl.tip_a.v > 0.01 {
        let a = sl.tip_a.v * alpha;
        let (bx, by) = ((x + tip.0) * s, (r.1 - 27.0) * s);
        if let Some(p) = rrect(bx, by, 50.0 * s, 22.0 * s, 9.0 * s) {
            fill(pm, &p, [28, 28, 34, (0.933 * a * 255.0) as u8], None);
        }
        if let Some(p) = rrect(bx + 0.5 * s, by + 0.5 * s, 49.0 * s, 21.0 * s, 8.5 * s) {
            stroke(pm, &p, white(0.18 * a), 1.0 * s, false, None);
        }
        fonts.draw_center(pm, tip_text, bx + 25.0 * s, by + (11.0 - 11.0 * LINE / 2.0 + ASC * 11.0) * s, 11.0 * s, white(a), true);
    }
}
