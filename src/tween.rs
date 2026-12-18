//! Timed animations, like the storyboards of the PowerShell (WPF) version: a value goes from where it is now to a target
//! in a given time with an easing, optionally after a delay. A new `go` starts from the current value.

use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ease {
    Linear,
    /// CubicEase, EaseOut
    CubicOut,
    /// BackEase, EaseOut, with this amplitude (a small overshoot)
    BackOut(f32),
}

impl Ease {
    pub fn at(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Ease::Linear => t,
            Ease::CubicOut => 1.0 - (1.0 - t).powi(3),
            Ease::BackOut(a) => {
                let u = 1.0 - t;
                1.0 - (u * u * u - u * a * (PI * u).sin())
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tween {
    pub v: f32,
    from: f32,
    to: f32,
    t: f32,
    delay: f32,
    dur: f32,
    ease: Ease,
}

impl Tween {
    pub fn new(v: f32) -> Tween {
        Tween { v, from: v, to: v, t: 0.0, delay: 0.0, dur: 0.0, ease: Ease::Linear }
    }

    /// Jumps to `v` (stops a running animation).
    pub fn set(&mut self, v: f32) {
        *self = Tween::new(v);
    }

    pub fn go(&mut self, to: f32, dur: f32, ease: Ease) {
        self.go_after(to, dur, 0.0, ease);
    }

    /// Starts from the current value; the value stays where it is for `delay` seconds first.
    pub fn go_after(&mut self, to: f32, dur: f32, delay: f32, ease: Ease) {
        if dur <= 0.0 && delay <= 0.0 {
            self.set(to);
            return;
        }
        *self = Tween { v: self.v, from: self.v, to, t: 0.0, delay, dur: dur.max(0.001), ease };
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn active(&self) -> bool {
        self.t < self.delay + self.dur
    }

    /// Returns true while it is still running.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.active() {
            return false;
        }
        self.t += dt;
        if self.t >= self.delay + self.dur {
            self.v = self.to;
            return false;
        }
        if self.t > self.delay {
            let p = (self.t - self.delay) / self.dur;
            self.v = self.from + (self.to - self.from) * self.ease.at(p);
        }
        true
    }
}

/// Four values that move together (a colour with its alpha).
#[derive(Clone, Copy, Debug)]
pub struct Tween4 {
    c: [Tween; 4],
}

impl Tween4 {
    pub fn new(v: [f32; 4]) -> Tween4 {
        Tween4 { c: [Tween::new(v[0]), Tween::new(v[1]), Tween::new(v[2]), Tween::new(v[3])] }
    }

    pub fn set(&mut self, v: [f32; 4]) {
        *self = Tween4::new(v);
    }

    pub fn go(&mut self, to: [f32; 4], dur: f32, ease: Ease) {
        for i in 0..4 {
            self.c[i].go(to[i], dur, ease);
        }
    }

    pub fn value(&self) -> [f32; 4] {
        [self.c[0].v, self.c[1].v, self.c[2].v, self.c[3].v]
    }

    pub fn target(&self) -> [f32; 4] {
        [self.c[0].target(), self.c[1].target(), self.c[2].target(), self.c[3].target()]
    }

    pub fn active(&self) -> bool {
        self.c.iter().any(|t| t.active())
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut a = false;
        for t in self.c.iter_mut() {
            a |= t.step(dt);
        }
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_end_at_one() {
        for e in [Ease::Linear, Ease::CubicOut, Ease::BackOut(0.6)] {
            assert!((e.at(1.0) - 1.0).abs() < 1e-5);
            assert!(e.at(0.0).abs() < 1e-5);
        }
        // the back ease overshoots
        assert!(Ease::BackOut(0.6).at(0.6) > 1.0);
    }

    #[test]
    fn tween_waits_then_moves() {
        let mut t = Tween::new(0.0);
        t.go_after(1.0, 0.2, 0.1, Ease::Linear);
        t.step(0.05);
        assert_eq!(t.v, 0.0);
        t.step(0.15); // 0.2 s in: 0.1 s into the move
        assert!((t.v - 0.5).abs() < 1e-4);
        t.step(0.2);
        assert_eq!(t.v, 1.0);
        assert!(!t.active());
    }
}
