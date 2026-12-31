//! AppKit owns the menu item and mouse routing. All AppKit operations run on
//! winit's main thread. Only discrete actions wake egui, never a polling loop.
use super::Contour;
use crate::{
    model::Model,
    preferences::{Position, Preferences},
};
use anyhow::{Context as _, Result, bail};
use block2::RcBlock;
use eframe::egui::{Context, Pos2, Rect, Vec2, pos2, vec2};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use objc2::{
    DefinedClass, MainThreadOnly, Message, define_class, msg_send, rc::Retained,
    runtime::AnyObject, sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventType, NSScreen,
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength, NSView, NSWindow,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSRect, ns_string};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ptr::NonNull,
    rc::Rc,
    sync::mpsc::{self, Receiver, Sender},
};

enum Action {
    Menu(&'static str),
    Key(GlobalHotKeyEvent),
    Outside,
}

#[derive(Clone)]
struct Dispatch {
    tx: Sender<Action>,
    ctx: Context,
}

impl Dispatch {
    fn send(&self, action: Action) {
        if self.tx.send(action).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

define_class!(
    // SAFETY: this NSObject subclass has no custom deallocation behavior.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Dispatch]
    struct RaccoonMenuTarget;

    impl RaccoonMenuTarget {
        #[unsafe(method(islandClicked:))]
        fn clicked(&self, _sender: &AnyObject) {
            let settings = NSApplication::sharedApplication(self.mtm())
                .currentEvent()
                .is_some_and(|e| e.r#type() == NSEventType::RightMouseUp);
            self.ivars().send(Action::Menu(if settings { "settings" } else { "main" }));
        }
    }
);

struct Menu {
    item: Retained<NSStatusItem>,
    // NSControl holds only a weak reference to its target.
    target: Retained<RaccoonMenuTarget>,
}

impl Menu {
    fn new(mtm: MainThreadMarker, dispatch: Dispatch) -> Result<Self> {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        let Some(button) = item.button(mtm) else {
            bar.removeStatusItem(&item);
            bail!("菜单栏按钮不可用");
        };
        let this = RaccoonMenuTarget::alloc(mtm).set_ivars(dispatch);
        // SAFETY: NSObject's init returns the initialized instance. The action
        // matches the selector on RaccoonMenuTarget, retained until removal.
        let target: Retained<RaccoonMenuTarget> = unsafe { msg_send![super(this), init] };
        unsafe {
            button.setTarget(Some(&target));
            button.setAction(Some(sel!(islandClicked:)));
        }
        button.setTitle(ns_string!("🦝"));
        button.setToolTip(Some(ns_string!("小浣熊灵动岛 · 右键打开设置")));
        button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        Ok(Self { item, target })
    }

    fn anchor(&self) -> Option<Pos2> {
        let button = self.item.button(self.target.mtm())?;
        let window = button.window()?;
        let rect = window.convertRectToScreen(button.convertRect_toView(button.bounds(), None));
        Some(bounds(rect).center_bottom())
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

// Use AppKit points with an inverted Y axis until crossing the egui boundary.
// This avoids mixing physical display origins across Retina and non-Retina screens.
fn bounds(rect: NSRect) -> Rect {
    Rect::from_min_size(
        pos2(
            rect.origin.x as f32,
            -(rect.origin.y + rect.size.height) as f32,
        ),
        vec2(rect.size.width as f32, rect.size.height as f32),
    )
}

fn pointer() -> Pos2 {
    let p = NSEvent::mouseLocation();
    pos2(p.x as f32, -p.y as f32)
}

fn menu_origin(anchor: Pos2, work_area: Rect, panel: Rect) -> Pos2 {
    let area = work_area.shrink(8.);
    let pos = pos2(anchor.x - panel.width() / 2., area.top())
        .clamp(area.min, (area.max - panel.size()).max(area.min));
    pos - panel.min.to_vec2()
}

pub struct PointerWatch(Pos2);
impl PointerWatch {
    pub fn moved(&self) -> bool {
        pointer().distance(self.0) > 5.
    }
}

struct Screen {
    name: String,
    area: Rect,
}

#[derive(Clone, Copy)]
struct HitArea {
    panel: Rect,
    radius: f32,
    orb: Option<Rect>,
    dismiss_on_click: bool,
}

impl HitArea {
    fn contains(self, p: Pos2) -> bool {
        self.panel.shrink(self.radius).distance_to_pos(p) <= self.radius
            || self
                .orb
                .is_some_and(|r| r.center().distance(p) <= r.width() / 2.)
    }
}

// AppKit ignores an entire window, not an arbitrary contour. Re-evaluate the
// contour on both sides of the transparent border without repainting the UI.
struct Monitor(Retained<AnyObject>);
impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: this token was produced by NSEvent and is removed exactly once.
        unsafe { NSEvent::removeMonitor(&self.0) };
    }
}

fn route_mouse(window: &NSWindow, hit: Option<HitArea>) {
    let ignore = hit.is_none_or(|area| !area.contains(pointer()));
    if window.ignoresMouseEvents() != ignore {
        window.setIgnoresMouseEvents(ignore);
    }
}

fn monitors(window: &NSWindow, hit: Rc<Cell<Option<HitArea>>>, dispatch: Dispatch) -> Vec<Monitor> {
    let mut monitors = Vec::new();
    let win = window.retain();
    let areas = hit.clone();
    let global = RcBlock::new(move |event: NonNull<NSEvent>| {
        let Some(area) = areas.get() else { return };
        // SAFETY: AppKit keeps this event alive for the callback.
        if unsafe { event.as_ref() }.r#type() == NSEventType::MouseMoved {
            route_mouse(&win, Some(area));
        } else if area.dismiss_on_click && !area.contains(pointer()) {
            dispatch.send(Action::Outside);
        }
    });
    let clicks = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
    if let Some(token) = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
        NSEventMask::MouseMoved | clicks,
        &global,
    ) {
        monitors.push(Monitor(token));
    }
    let win = window.retain();
    let local = RcBlock::new(move |event: NonNull<NSEvent>| {
        route_mouse(&win, hit.get());
        event.as_ptr()
    });
    // SAFETY: return the original event unchanged.
    if let Some(token) = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::MouseMoved, &local)
    } {
        monitors.push(Monitor(token));
    }
    monitors
}

#[derive(Default)]
struct Bindings {
    manager: Option<GlobalHotKeyManager>,
    saved: BTreeMap<String, String>,
    active: BTreeMap<String, HotKey>,
    held: BTreeSet<u32>,
}

impl Bindings {
    fn update(&mut self, model: &mut Model) {
        let wanted = &model.prefs.hotkeys;
        if self.saved == *wanted {
            return;
        }
        self.saved.clone_from(wanted);
        model.hotkey_errors.clear();
        let Some(manager) = self.manager.as_ref() else {
            for id in wanted.keys() {
                model
                    .hotkey_errors
                    .insert(id.clone(), "系统快捷键服务不可用".into());
            }
            return;
        };
        self.active.retain(|id, key| {
            if wanted.contains_key(id) {
                return true;
            }
            self.held.remove(&key.id());
            let _ = manager.unregister(*key);
            false
        });
        for (id, text) in wanted {
            let Ok(key) = text.parse::<HotKey>() else {
                model.hotkey_errors.insert(id.clone(), "无效快捷键".into());
                continue;
            };
            if self.active.get(id) == Some(&key) {
                continue;
            }
            // Keep the previous shortcut live if the replacement is occupied.
            if key.mods.is_empty()
                || self.active.values().any(|old| *old == key)
                || manager.register(key).is_err()
            {
                model
                    .hotkey_errors
                    .insert(id.clone(), "快捷键无效或已占用".into());
            } else if let Some(old) = self.active.insert(id.clone(), key) {
                self.held.remove(&old.id());
                let _ = manager.unregister(old);
            }
        }
    }

    fn action(&mut self, event: GlobalHotKeyEvent) -> Option<&str> {
        if event.state == HotKeyState::Released {
            self.held.remove(&event.id);
            return None;
        }
        if !self.held.insert(event.id) {
            return None;
        }
        self.active
            .iter()
            .find_map(|(id, key)| (key.id() == event.id).then_some(id.as_str()))
    }
}

pub struct Desktop {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    menu: Option<Menu>,
    dispatch: Dispatch,
    rx: Receiver<Action>,
    bindings: Bindings,
    screens: Vec<Screen>,
    hit: Rc<Cell<Option<HitArea>>>,
    monitors: Vec<Monitor>,
    collapsed: bool,
    dismiss_on_click: bool,
    pub frame_period: f64,
    pub check_at: f64,
    pub origin: Pos2,
    pub composited: bool,
    pub hidden: bool,
}

impl Desktop {
    pub fn attach(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let mtm = MainThreadMarker::new().context("AppKit 需要主线程")?;
        let RawWindowHandle::AppKit(h) = cc.window_handle()?.as_raw() else {
            bail!("需要 AppKit 窗口")
        };
        // SAFETY: winit supplies a valid NSView for this borrowed window handle.
        let view = unsafe { h.ns_view.cast::<NSView>().as_ref() };
        let window = view.window().context("无法获取应用窗口")?;
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        window.setHasShadow(false);
        window.setAcceptsMouseMovedEvents(true);
        let (tx, rx) = mpsc::channel();
        let dispatch = Dispatch {
            tx,
            ctx: cc.egui_ctx.clone(),
        };
        let keys = dispatch.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |e| keys.send(Action::Key(e))));
        let bindings = Bindings {
            manager: GlobalHotKeyManager::new().ok(),
            ..Default::default()
        };
        let hit = Rc::new(Cell::new(None));
        let monitors = monitors(&window, hit.clone(), dispatch.clone());
        Ok(Self {
            mtm,
            window,
            menu: None,
            dispatch,
            rx,
            bindings,
            screens: Vec::new(),
            hit,
            monitors,
            collapsed: false,
            dismiss_on_click: false,
            frame_period: 1. / 60.,
            check_at: 0.,
            origin: Pos2::ZERO,
            composited: true,
            hidden: false,
        })
    }

    pub fn events(&mut self, model: &mut Model) {
        self.bindings.update(model);
        if model.prefs.tray && self.menu.is_none() {
            match Menu::new(self.mtm, self.dispatch.clone()) {
                Ok(menu) => self.menu = Some(menu),
                Err(e) => {
                    model.prefs.tray = false;
                    eprintln!("{e}");
                }
            }
        } else if !model.prefs.tray {
            self.menu = None;
        }
        for action in self.rx.try_iter() {
            match action {
                Action::Menu(id) => model.activate(id),
                Action::Key(event) => {
                    if let Some(id) = self.bindings.action(event) {
                        model.activate(id);
                    }
                }
                Action::Outside => {
                    if model.nav.open && !model.nav.pinned && model.desk.editing.is_none() {
                        model.fold();
                    }
                }
            }
        }
        // A collapsed tray panel can still present scheduled reminders. Do
        // not report it as fullscreen suppression to Model::tick or order it
        // out of the winit redraw loop. The shared frame clears it to alpha 0.
        let collapsed = self.menu.is_some() && !model.nav.open && model.alerts.current.is_none();
        if self.collapsed != collapsed {
            self.check_at = 0.;
            self.collapsed = collapsed;
            if !collapsed {
                self.window.orderFrontRegardless();
            }
        }
        self.dismiss_on_click = model.nav.open && !model.nav.pinned && model.desk.editing.is_none();
    }

    pub fn text_focus(&mut self, editing: bool) -> Result<()> {
        if editing {
            #[allow(deprecated)]
            NSApplication::sharedApplication(self.mtm).activateIgnoringOtherApps(true);
            self.window.makeKeyAndOrderFront(None);
        }
        Ok(())
    }

    pub fn watch_pointer(&self, anchor: Pos2, ctx: &Context) -> PointerWatch {
        PointerWatch(self.origin / ctx.pixels_per_point() + anchor.to_vec2())
    }

    pub fn pressed_pointer(&self) -> Result<Option<Pos2>> {
        Ok((NSEvent::pressedMouseButtons() & 1 != 0)
            .then(|| pointer() * self.window.backingScaleFactor() as f32))
    }

    pub fn dragged_position(&self, pointer: Pos2, rect: Rect, scale: f32) -> Position {
        let screen = self.nearest(pointer / scale);
        let room = (screen.area.size() - rect.size() / scale).max(Vec2::splat(1.));
        let offset = rect.min / scale - screen.area.min;
        let snap = |v: f32, span: f32| {
            if v <= 8. {
                0.
            } else if span - v <= 8. {
                1.
            } else {
                v / span
            }
        };
        Position {
            display: screen.name.clone(),
            x: snap(offset.x, room.x),
            y: snap(offset.y, room.y),
        }
    }

    fn nearest(&self, p: Pos2) -> &Screen {
        self.screens
            .iter()
            .min_by(|a, b| {
                a.area
                    .distance_to_pos(p)
                    .total_cmp(&b.area.distance_to_pos(p))
            })
            .expect("refresh requires a screen")
    }

    fn move_to(&mut self, pos: Pos2, scale: f32) {
        let origin = pos2((pos.x * scale).round(), (pos.y * scale).round());
        if origin != self.origin {
            let point = origin / scale;
            self.window.setFrameOrigin(NSPoint::new(
                point.x as f64,
                -point.y as f64 - self.window.frame().size.height,
            ));
            self.origin = origin;
        }
    }

    pub fn place(&mut self, prefs: &Preferences, ctx: &Context) -> Result<()> {
        if self.menu.is_none() {
            let pos = prefs.position();
            let screen = self
                .screens
                .iter()
                .find(|s| s.name == pos.display)
                .unwrap_or(&self.screens[0]);
            let offset = (screen.area.size() - ctx.screen_rect().size()) * pos.fraction();
            self.move_to(screen.area.min + offset, ctx.pixels_per_point());
        }
        Ok(())
    }

    pub fn refresh(&mut self, now: f64, prefs: &Preferences, ctx: &Context) -> Result<()> {
        if now < self.check_at {
            return Ok(());
        }
        let screens = NSScreen::screens(self.mtm);
        self.screens = screens
            .iter()
            .map(|s| Screen {
                name: s.localizedName().to_string(),
                area: bounds(s.visibleFrame()),
            })
            .collect();
        if self.screens.is_empty() {
            bail!("未找到显示器");
        }
        self.check_at = now + if self.collapsed { 60. } else { 5. };
        self.origin = bounds(self.window.frame()).min * ctx.pixels_per_point();
        self.place(prefs, ctx)
    }

    pub fn sync(&mut self, c: Contour, scale: f32) -> Result<()> {
        if self.collapsed || self.hidden {
            self.hit.set(None);
            route_mouse(&self.window, None);
            return Ok(());
        }
        if let Some(menu) = &self.menu {
            let anchor = menu.anchor().unwrap_or_else(pointer);
            let origin = menu_origin(anchor, self.nearest(anchor).area, c.rect);
            self.move_to(origin, scale);
        }
        let offset = self.origin.to_vec2() / scale;
        self.hit.set(Some(HitArea {
            panel: c.rect.translate(offset),
            radius: c.corner,
            orb: c.orb.map(|r| r.translate(offset)),
            dismiss_on_click: self.dismiss_on_click,
        }));
        if self.monitors.len() == 2 && NSEvent::pressedMouseButtons() == 0 {
            route_mouse(&self.window, self.hit.get());
        } else if self.monitors.len() != 2 {
            self.window.setIgnoresMouseEvents(false);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_panel_not_transparent_host_on_secondary_display() {
        let work = Rect::from_min_max(pos2(-1920., -1050.), pos2(0., -60.));
        let panel = Rect::from_min_size(pos2(63., 24.), vec2(474., 362.));
        for (center, expected_x) in [(-1910., -1912.), (-960., -1197.), (-12., -482.)] {
            let point = menu_origin(pos2(center, -1065.), work, panel);
            let visible = panel.translate(point.to_vec2());
            assert_eq!(visible.min, pos2(expected_x, -1042.));
            assert!(work.contains_rect(visible));
        }
    }

    #[test]
    fn rounded_panel_does_not_intercept_transparent_corners() {
        let hit = HitArea {
            panel: Rect::from_min_size(Pos2::ZERO, vec2(164., 48.)),
            radius: 24.,
            orb: Some(Rect::from_center_size(pos2(190., 24.), Vec2::splat(36.))),
            dismiss_on_click: false,
        };
        assert!(!hit.contains(pos2(1., 1.)));
        assert!(hit.contains(pos2(1., 24.)));
        assert!(!hit.contains(pos2(168., 24.)));
        assert!(hit.contains(pos2(190., 24.)));
    }
}
