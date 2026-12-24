//! A critically-tuned spring (the same feel as the PowerShell version: response in seconds + damping ratio).

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    k: f32,
    c: f32,
}

impl Spring {
    pub fn new(x: f32) -> Self {
        let mut s = Spring { x, v: 0.0, target: x, k: 0.0, c: 0.0 };
        s.tune(0.5, 0.8);
        s
    }

    /// `response` - the time of one oscillation in seconds, `damping` - the damping ratio (1 = no overshoot).
    pub fn tune(&mut self, response: f32, damping: f32) {
        let w = std::f32::consts::TAU / response.max(0.05);
        self.k = w * w;
        self.c = 2.0 * damping * w;
    }

    pub fn set_target(&mut self, t: f32) {
        self.target = t;
    }

    pub fn snap(&mut self, x: f32) {
        self.x = x;
        self.target = x;
        self.v = 0.0;
    }

    pub fn step(&mut self, dt: f32) {
        let mut left = dt.clamp(0.0, 0.05);
        while left > 0.0 {
            let h = left.min(1.0 / 240.0);
            let a = self.k * (self.target - self.x) - self.c * self.v;
            self.v += a * h;
            self.x += self.v * h;
            left -= h;
        }
    }

    pub fn settled(&self) -> bool {
        self.near(0.15, 1.2)
    }

    /// Within `dx` of the target and slower than `dv` (for springs that move in small numbers).
    pub fn near(&self, dx: f32, dv: f32) -> bool {
        (self.x - self.target).abs() < dx && self.v.abs() < dv
    }

    pub fn finish(&mut self) {
        self.x = self.target;
        self.v = 0.0;
    }
}

pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
