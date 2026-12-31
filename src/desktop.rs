use crate::preferences::Preferences;
use eframe::egui::Rect;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub use x11::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[derive(Clone, Copy, PartialEq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn attached(prefs: &Preferences) -> Option<Self> {
        if !prefs.notch {
            return None;
        }
        let p = prefs.position().fraction();
        match (prefs.vertical, p.x, p.y) {
            (true, 0., _) => Some(Self::Left),
            (true, 1., _) => Some(Self::Right),
            (false, _, 0.) => Some(Self::Top),
            (false, _, 1.) => Some(Self::Bottom),
            _ => None,
        }
    }
}
pub struct Contour {
    pub rect: Rect,
    pub corner: f32,
    pub edge: Option<Edge>,
    pub orb: Option<Rect>,
    pub pet: Option<Rect>,
}
