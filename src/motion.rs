use eframe::egui::{Vec2, vec2};

#[derive(Default)]
pub struct Spring {
    pub x: f32,
    speed: f32,
}

impl Spring {
    pub fn at(x: f32) -> Self {
        Self { x, speed: 0.0 }
    }

    // Exact damped oscillator. A change of target preserves both position and velocity.
    pub fn step(&mut self, target: f32, dt: f32, (omega, zeta): (f32, f32)) -> bool {
        if self.x == target && self.speed == 0. {
            return false;
        }
        let d = self.x - target;
        let k = omega * zeta;
        let w = omega * (1.0 - zeta * zeta).sqrt();
        let (sin, cos) = (w * dt).sin_cos();
        let decay = (-k * dt).exp();
        self.x = target + decay * (d * cos + (self.speed + k * d) * sin / w);
        self.speed = decay * (self.speed * cos - (k * self.speed + omega * omega * d) * sin / w);
        if (self.x - target).abs() < 0.001 && self.speed.abs() < 0.012 {
            *self = Self::at(target);
            return false;
        }
        true
    }
}

pub struct Motion {
    pub width: Spring,
    pub height: Spring,
    pub reveal: Spring,
    pub tab: Spring,
    pub orb: Spring,
    pub greeting: Option<f64>,
    pub shake: f64,
    pub sweep: f64,
    pub changed: f64,
    last: Option<f64>,
}

pub struct Target {
    pub size: Vec2,
    pub open: bool,
    pub tab: usize,
    pub unread: bool,
}

impl Motion {
    pub fn new(size: Vec2) -> Self {
        Self {
            width: Spring::at(size.x),
            height: Spring::at(size.y),
            reveal: Spring::default(),
            tab: Spring::default(),
            orb: Spring::default(),
            greeting: None,
            shake: -10.,
            sweep: -10.,
            changed: -10.,
            last: None,
        }
    }
    pub fn size(&self) -> Vec2 {
        vec2(self.width.x, self.height.x)
    }
    pub fn advance(&mut self, target: Target, now: f64, animated: bool) -> bool {
        let dt = if animated {
            // Time spent waiting for input predates the new spring target.
            self.last.map_or(0., |t| (now - t).clamp(0., 0.065) as f32)
        } else {
            3.
        };
        let mut changing = self.width.step(target.size.x, dt, (21., 0.78));
        changing |= self.height.step(target.size.y, dt, (18., 0.80));
        changing |= self.reveal.step(target.open as u8 as f32, dt, (19., 0.9));
        changing |= self.tab.step(target.tab as f32, dt, (24., 0.85));
        changing |= self.orb.step(target.unread as u8 as f32, dt, (17., 0.78));
        self.last = changing.then_some(now);
        changing
            || (animated
                && (now - self.shake < 0.40
                    || now - self.sweep < 0.85
                    || now - self.changed < 0.29))
    }
    pub fn offset(&self, now: f64) -> f32 {
        let t = ((now - self.shake) / 0.38).clamp(0., 1.) as f32;
        -6. * (t * 16.).sin() * (1. - t).powi(2)
    }
}

pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub struct Greeting {
    pub scale: f32,
    pub angle: f32,
    pub alpha: f32,
}

impl Greeting {
    pub fn at(t: f32) -> Self {
        let enter = smooth((t - 0.11) / 0.35);
        let leave = smooth((t - 1.25) / 0.60);
        Self {
            scale: 0.22 + 0.78 * (enter - leave) + 0.07 * (-((t - 0.45) / 0.12).powi(2)).exp(),
            angle: (-14. + 19. * enter - 8. * smooth((t - 0.45) / 0.42)
                + 12. * smooth((t - 0.87) / 0.46)
                - 17. * leave)
                .to_radians(),
            alpha: smooth((t - 0.11) / 0.30) * (1. - smooth((t - 1.32) / 0.53)),
        }
    }
}
