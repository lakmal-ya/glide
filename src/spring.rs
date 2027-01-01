//! Springs solved exactly, so they behave the same at 60 and 144 Hz and can be redirected
//! at any moment without a jump in position or speed.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub pos: f32,
    vel: f32,
    target: f32,
    omega: f32,
    damping: f32,
}

impl Spring {
    pub fn new(at: f32, omega: f32, damping: f32) -> Self {
        Spring { pos: at, vel: 0.0, target: at, omega, damping }
    }
    pub fn to(&mut self, target: f32) {
        self.target = target;
    }
    pub fn jump(&mut self, at: f32) {
        self.pos = at;
        self.target = at;
        self.vel = 0.0;
    }
    /// How quick it is, and how much it swings: 1 not at all.
    pub fn tune(&mut self, omega: f32, damping: f32) {
        (self.omega, self.damping) = (omega, damping);
    }
    pub fn kick(&mut self, vel: f32) {
        self.vel += vel;
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn resting(&self) -> bool {
        self.pos == self.target && self.vel == 0.0
    }
    /// Move on by `dt` seconds. `eps` is the distance nobody can see.
    pub fn step(&mut self, dt: f32, eps: f32) {
        if self.resting() {
            return;
        }
        let (w, z) = (self.omega, self.damping);
        let x = self.pos - self.target;
        let (nx, nv) = if z < 1.0 {
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let (s, c) = (wd * dt).sin_cos();
            let b = (self.vel + z * w * x) / wd;
            (e * (x * c + b * s), e * (self.vel * c - (w * w * x + z * w * self.vel) / wd * s))
        } else {
            let e = (-w * dt).exp();
            let b = self.vel + w * x;
            (e * (x + b * dt), e * (self.vel - w * b * dt))
        };
        if nx.abs() < eps && nv.abs() < eps * w {
            self.jump(self.target);
        } else {
            self.pos = self.target + nx;
            self.vel = nv;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrives_and_rests() {
        for z in [0.6, 1.0] {
            let mut s = Spring::new(0.0, 20.0, z);
            s.to(100.0);
            for _ in 0..300 {
                s.step(1.0 / 144.0, 0.05);
            }
            assert!(s.resting());
            assert_eq!(s.pos, 100.0);
        }
    }
    #[test]
    fn same_path_at_any_refresh_rate() {
        for z in [0.7, 1.0] {
            let run = |hz: usize| {
                let mut s = Spring::new(0.0, 18.0, z);
                s.to(500.0);
                for _ in 0..hz / 6 {
                    s.step(1.0 / hz as f32, 0.001);
                }
                s.pos
            };
            assert!((run(60) - run(144)).abs() < 0.5, "{} {}", run(60), run(144));
        }
    }
    #[test]
    fn redirecting_keeps_position_and_speed() {
        let mut s = Spring::new(0.0, 18.0, 0.8);
        s.to(100.0);
        s.step(0.05, 0.01);
        let (p, v) = (s.pos, s.vel);
        s.to(-50.0);
        assert_eq!((s.pos, s.vel), (p, v));
        s.step(0.0001, 0.01);
        assert!((s.pos - p).abs() < 0.5);
    }
}
