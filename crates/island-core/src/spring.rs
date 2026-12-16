/// Critically-tuned damped spring matching Dynamic Island's ~4.5% gentle overshoot.
#[derive(Debug, Clone, Copy)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringConfig {
    pub const ISLAND: Self = Self { stiffness: 170.0, damping: 18.3 };
    pub const PRESENCE: Self = Self { stiffness: 220.0, damping: 24.5 };
    pub const APPEAR: Self = Self { stiffness: 140.0, damping: 22.0 };
    pub const BOUNCE: Self = Self { stiffness: 260.0, damping: 19.0 };
}

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub config: SpringConfig,
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
}

impl Spring {
    pub const fn new(config: SpringConfig, initial: f32) -> Self {
        Self {
            config,
            value: initial,
            target: initial,
            velocity: 0.0,
        }
    }

    pub fn jump(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn step(&mut self, dt: f32) {
        let mut remaining = dt.clamp(0.0, 0.08);
        // Sub-step at <= 1/120s for unconditional numerical stability even on 30fps Eco mode.
        while remaining > 0.0 {
            let h = remaining.min(1.0 / 120.0);
            let force = (self.target - self.value) * self.config.stiffness;
            let damp = -self.velocity * self.config.damping;
            self.velocity += (force + damp) * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.is_settled(0.002, 0.01) {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    pub fn is_settled(&self, pos_eps: f32, vel_eps: f32) -> bool {
        (self.target - self.value).abs() <= pos_eps && self.velocity.abs() <= vel_eps
    }
}

/// Elastic liquid Q-bounce deformation during drag / throw release.
#[derive(Debug, Clone, Copy)]
pub struct LiquidBounce {
    sx: Spring,
    sy: Spring,
}

impl LiquidBounce {
    pub fn new() -> Self {
        Self {
            sx: Spring::new(SpringConfig::BOUNCE, 1.0),
            sy: Spring::new(SpringConfig::BOUNCE, 1.0),
        }
    }

    pub fn scale_x(&self) -> f32 {
        self.sx.value
    }

    pub fn scale_y(&self) -> f32 {
        self.sy.value
    }

    pub fn is_settled(&self) -> bool {
        self.sx.is_settled(0.002, 0.01) && self.sy.is_settled(0.002, 0.01)
    }

    pub fn step(&mut self, dt: f32, moving: bool, vx_dip: f32, vy_dip: f32) {
        if moving {
            let speed = (vx_dip * vx_dip + vy_dip * vy_dip).sqrt();
            let stretch = (speed / 2400.0).clamp(0.0, 0.09);
            if speed > 30.0 {
                let nx = vx_dip.abs() / speed;
                let ny = vy_dip.abs() / speed;
                self.sx.target = 1.0 + stretch * (nx - ny * 0.65);
                self.sy.target = 1.0 + stretch * (ny - nx * 0.65);
            } else {
                self.sx.target = 1.0;
                self.sy.target = 1.0;
            }
        } else {
            self.sx.target = 1.0;
            self.sy.target = 1.0;
        }
        self.sx.step(dt);
        self.sy.step(dt);
    }
}

impl Default for LiquidBounce {
    fn default() -> Self {
        Self::new()
    }
}

pub fn expand_fade(expand: f32) -> f32 {
    ((expand - 0.18) / 0.82).clamp(0.0, 1.0)
}

pub fn collapse_fade(expand: f32) -> f32 {
    (1.0 - expand / 0.55).clamp(0.0, 1.0)
}

pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
