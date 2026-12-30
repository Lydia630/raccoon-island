mod shell;

use super::{Contour, Edge};
use crate::{
    model::Model,
    preferences::{Position, Preferences},
};
use anyhow::{Result, bail, ensure};
use eframe::egui::{Context, Pos2, Rect, Vec2, pos2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::*,
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        WindowsAndMessaging::*,
    },
};

fn pointer() -> Option<Pos2> {
    let mut p = POINT::default();
    (unsafe { GetCursorPos(&mut p) } != 0).then(|| pos2(p.x as f32, p.y as f32))
}

pub struct PointerWatch {
    anchor: Pos2,
    ctx: Context,
}

impl PointerWatch {
    pub fn moved(&self) -> bool {
        if pointer().is_none_or(|p| p.distance(self.anchor) > 5. * self.ctx.pixels_per_point()) {
            return true;
        }
        self.ctx.request_repaint_after(Duration::from_millis(80));
        false
    }
}

struct Monitor {
    name: String,
    area: Rect,
    full: Rect,
}

fn rect(r: RECT) -> Rect {
    Rect::from_min_max(
        pos2(r.left as f32, r.top as f32),
        pos2(r.right as f32, r.bottom as f32),
    )
}

unsafe extern "system" fn collect(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) } != 0 {
        // EnumDisplayMonitors synchronously calls us with the supplied Vec.
        let monitors = unsafe { &mut *(data as *mut Vec<Monitor>) };
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let monitor = Monitor {
            name: String::from_utf16_lossy(&info.szDevice[..len]),
            area: rect(info.monitorInfo.rcWork),
            full: rect(info.monitorInfo.rcMonitor),
        };
        if info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 {
            monitors.insert(0, monitor);
        } else {
            monitors.push(monitor);
        }
    }
    1
}

fn monitors() -> Result<Vec<Monitor>> {
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect),
            (&mut list as *mut Vec<Monitor>) as LPARAM,
        );
    }
    ensure!(!list.is_empty(), "无法获取屏幕信息");
    Ok(list)
}

fn nearest(monitors: &[Monitor], p: Pos2) -> &Monitor {
    monitors
        .iter()
        .min_by(|a, b| {
            a.full
                .distance_to_pos(p)
                .total_cmp(&b.full.distance_to_pos(p))
        })
        .unwrap()
}

fn popup(area: Rect, anchor: Pos2, size: Vec2, gap: f32) -> Pos2 {
    let mut at = anchor - size * 0.5;
    let left = (anchor.x - area.left()).abs();
    let right = (anchor.x - area.right()).abs();
    let top = (anchor.y - area.top()).abs();
    let bottom = (anchor.y - area.bottom()).abs();
    if top.min(bottom) <= left.min(right) {
        at.y = if top <= bottom {
            area.top() + gap
        } else {
            area.bottom() - size.y - gap
        };
    } else {
        at.x = if left <= right {
            area.left() + gap
        } else {
            area.right() - size.x - gap
        };
    }
    at.clamp(area.min, (area.max - size).max(area.min))
}

#[derive(Clone, Copy, PartialEq)]
struct Shape {
    rect: [i32; 4],
    diameter: i32,
}

impl Shape {
    fn new(r: Rect, radius: f32, scale: f32) -> Self {
        Self {
            rect: [r.left(), r.top(), r.right(), r.bottom()].map(|n| (n * scale).round() as i32),
            diameter: (radius * scale * 2.).round() as i32,
        }
    }

    fn region(self) -> HRGN {
        let [l, t, r, b] = self.rect;
        unsafe { CreateRoundRectRgn(l, t, r + 1, b + 1, self.diameter, self.diameter) }
    }
}

pub struct Desktop {
    hwnd: HWND,
    shell: shell::Shell,
    monitors: Vec<Monitor>,
    previous: Option<([Option<Shape>; 3], Option<Edge>)>,
    visible: bool,
    pub origin: Pos2,
    pub frame_period: f64,
    pub check_at: f64,
    pub composited: bool,
    pub hidden: bool,
}

impl Desktop {
    pub fn attach(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            bail!("需要 Windows 桌面")
        };
        let hwnd = handle.hwnd.get() as HWND;
        Ok(Self {
            hwnd,
            shell: shell::Shell::attach(hwnd, &cc.egui_ctx)?,
            monitors: monitors()?,
            previous: None,
            visible: false,
            origin: Pos2::new(f32::INFINITY, f32::INFINITY),
            frame_period: 1. / 60.,
            check_at: 0.,
            composited: true,
            hidden: false,
        })
    }

    pub fn events(&mut self, model: &mut Model) {
        if self.shell.drain(model) {
            self.check_at = 0.;
        }
        self.visible = model.nav.open || model.alerts.current.is_some();
    }

    pub fn text_focus(&mut self, editing: bool) -> Result<()> {
        if editing {
            unsafe {
                SetForegroundWindow(self.hwnd);
            }
        }
        Ok(())
    }

    pub fn watch_pointer(&self, anchor: Pos2, ctx: &Context) -> PointerWatch {
        PointerWatch {
            anchor: self.origin + anchor.to_vec2() * ctx.pixels_per_point(),
            ctx: ctx.clone(),
        }
    }

    pub fn pressed_pointer(&self) -> Result<Option<Pos2>> {
        Ok(if unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0 {
            pointer()
        } else {
            None
        })
    }

    pub fn dragged_position(&self, pointer: Pos2, rect: Rect, scale: f32) -> Position {
        let monitor = nearest(&self.monitors, pointer);
        let room = (monitor.area.size() - rect.size()).max(Vec2::splat(1.));
        let offset = rect.min - monitor.area.min;
        let snap = |value: f32, span: f32| {
            if value <= 8. * scale {
                0.
            } else if span - value <= 8. * scale {
                1.
            } else {
                value / span
            }
        };
        Position {
            display: monitor.name.clone(),
            x: snap(offset.x, room.x),
            y: snap(offset.y, room.y),
        }
    }

    fn monitor(&self, prefs: &Preferences) -> &Monitor {
        self.monitors
            .iter()
            .find(|m| m.name == prefs.position().display)
            .unwrap_or(&self.monitors[0])
    }

    fn move_to(&mut self, origin: Pos2) -> Result<()> {
        let origin = pos2(origin.x.round(), origin.y.round());
        if self.origin != origin {
            let ok = unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    origin.x as i32,
                    origin.y as i32,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
            ensure!(ok != 0, "无法移动窗口");
            self.origin = origin;
        }
        Ok(())
    }

    pub fn place(&mut self, prefs: &Preferences, ctx: &Context) -> Result<()> {
        if !self.shell.tray {
            let area = self.monitor(prefs).area;
            let size = ctx.screen_rect().size() * ctx.pixels_per_point();
            self.move_to(area.min + (area.size() - size) * prefs.position().fraction())?;
        }
        Ok(())
    }

    pub fn refresh(&mut self, now: f64, prefs: &Preferences, ctx: &Context) -> Result<()> {
        if now < self.check_at {
            return Ok(());
        }
        if self.check_at == 0. {
            self.monitors = monitors()?;
            let mut r = RECT::default();
            if unsafe { GetWindowRect(self.hwnd, &mut r) } != 0 {
                self.origin = rect(r).min;
            }
        }
        self.place(prefs, ctx)?;
        self.hidden = false;
        if self.shell.tray {
            // The shell already wakes us on activation and display changes.
            // Only model deadlines (e.g. a running timer) need to wake a parked panel.
            self.check_at = now + 3600.;
        } else {
            self.check_at = now + 1.;
            let mut bounds = RECT::default();
            unsafe {
                let active = GetForegroundWindow();
                self.hidden = !active.is_null()
                    && active != self.hwnd
                    && active != GetShellWindow()
                    && active != GetDesktopWindow()
                    && GetWindowRect(active, &mut bounds) != 0
                    && rect(bounds).contains_rect(self.monitor(prefs).full);
            }
        }
        Ok(())
    }

    pub fn sync(&mut self, c: Contour, scale: f32) -> Result<()> {
        let shown = !self.hidden && (!self.shell.tray || self.visible);
        if shown && self.shell.tray {
            let anchor = self
                .shell
                .anchor
                .unwrap_or(self.monitors[0].area.right_bottom());
            let area = nearest(&self.monitors, anchor).area;
            let at = popup(area, anchor, c.rect.size() * scale, 8. * scale);
            self.move_to(at - c.rect.min.to_vec2() * scale)?;
        }
        let round = |r: Rect| Shape::new(r, r.height() / 2., scale);
        let shapes = if shown {
            [
                Some(Shape::new(c.rect, c.corner, scale)),
                c.orb.map(round),
                c.pet.map(round),
            ]
        } else {
            [None; 3]
        };
        if self.previous == Some((shapes, c.edge)) {
            return Ok(());
        }
        // An empty region keeps the native message loop alive in tray mode.
        // Win32 takes ownership only when SetWindowRgn succeeds.
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            ensure!(!region.is_null(), "无法创建窗口区域");
            for shape in shapes.into_iter().flatten() {
                let part = shape.region();
                if !part.is_null() {
                    CombineRgn(region, region, part, RGN_OR);
                    DeleteObject(part);
                }
            }
            if let Some(edge) = c.edge
                && let Some(shape) = shapes[0]
            {
                let [l, t, r, b] = shape.rect;
                let d = shape.diameter / 2;
                let wing = (16. * scale).round() as i32;
                let strip = match edge {
                    Edge::Top => CreateRectRgn(l - wing, t, r + wing, t + d),
                    Edge::Bottom => CreateRectRgn(l - wing, b - d, r + wing, b),
                    Edge::Left => CreateRectRgn(l, t - wing, l + d, b + wing),
                    Edge::Right => CreateRectRgn(r - d, t - wing, r, b + wing),
                };
                if !strip.is_null() {
                    CombineRgn(region, region, strip, RGN_OR);
                    DeleteObject(strip);
                }
            }
            if SetWindowRgn(self.hwnd, region, 1) == 0 {
                DeleteObject(region);
                bail!("无法设置窗口区域")
            }
        }
        self.previous = Some((shapes, c.edge));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;
    #[test]
    fn popup_uses_nearest_edge_and_stays_in_work_area() {
        let area = Rect::from_min_max(pos2(-1920., 0.), pos2(0., 1040.));
        let size = vec2(474., 362.);
        assert_eq!(popup(area, pos2(-90., 1060.), size, 8.), pos2(-474., 670.));
        assert_eq!(
            popup(area, pos2(-1940., 800.), size, 8.),
            pos2(-1912., 619.)
        );
        assert_eq!(popup(area, pos2(-900., -20.), size, 8.), pos2(-1137., 8.));
    }
}
