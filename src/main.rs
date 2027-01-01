#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod alerts;
mod art;
mod desktop;
mod glass;
mod media_files;
mod model;
mod motion;
mod new_year;
mod pages;
mod preferences;
mod services;
mod settings;
#[cfg(not(target_os = "linux"))]
mod shortcuts;
mod tools;
use anyhow::{Context as _, Result};
use art::{Assets, CORAL, Canvas, GOLD, Head, ICE};
use desktop::{Contour, Desktop, Edge};
use eframe::egui::{emath::TSTransform, *};
use glass::{Glass, Material};
use model::{Model, PAGES, Page};
use motion::{Greeting, smooth};
use std::time::{Duration, Instant};
#[cfg(target_os = "linux")]
use winit::platform::x11::EventLoopBuilderExtX11;

const WINDOW_SIZE: Vec2 = vec2(600., 410.);

struct WindowDrag {
    start: Pos2,
    grab: Vec2,
    moving: bool,
}

fn primary_positions(events: &[Event]) -> (Option<Pos2>, Option<Pos2>) {
    let mut press = None;
    let mut release = None;
    let mut motion = None;
    for event in events {
        match event {
            Event::PointerMoved(pos) => motion = Some(*pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                ..
            } => {
                if *pressed {
                    press = Some(*pos);
                    release = None;
                    motion = None;
                } else {
                    // winit may reuse a local position from before the window moved.
                    release = motion;
                }
            }
            _ => {}
        }
    }
    (press, release)
}

struct Island {
    model: Model,
    desktop: Desktop,
    assets: Assets,
    glass: Glass,
    start: Instant,
    resting: Option<Pos2>,
    pointer_watch: Option<desktop::PointerWatch>,
    primary_down: bool,
    drag: Option<WindowDrag>,
    surface_height: f32,
    drift: i32,
    shift_at: f64,
}

impl Island {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let desktop = Desktop::attach(cc)?;
        let gl = cc.gl.as_ref().context("未找到 OpenGL 上下文")?;
        let glass = Glass::new(gl)?;
        let assets = Assets::load(&cc.egui_ctx)?;
        let model = Model::new(cc.egui_ctx.clone())?;
        Ok(Self {
            model,
            assets,
            glass,
            desktop,
            start: Instant::now(),
            resting: None,
            pointer_watch: None,
            primary_down: false,
            drag: None,
            surface_height: WINDOW_SIZE.y,
            drift: 0,
            shift_at: 0.,
        })
    }

    fn wheel(&mut self, delta: f32) {
        let m = &mut self.model;
        if delta.abs() < 0.1 || !m.nav.open || m.now - m.nav.last_wheel < 0.26 {
            return;
        }
        let step = if delta < 0. { 1 } else { -1 };
        if m.nav.page == Page::Tools {
            m.nav.last_wheel = m.now;
            if m.desk.selected.is_none() {
                m.desk.turn(step);
            } else {
                m.nav.scroll = m.nav.scroll.saturating_add_signed(step);
            }
            return;
        }
        let n = &mut m.nav;
        let count = match n.page {
            Page::Inbox => m.alerts.history.len(),
            Page::Shelf => m.files.len(),
            #[cfg(not(target_os = "linux"))]
            Page::Settings if n.panel == model::Panel::Shortcuts => {
                7 + 18 + m.plugins.entries.len()
            }
            Page::Settings => m.plugins.entries.len(),
            _ => 0,
        };
        n.last_wheel = m.now;
        if count > 3 {
            n.scroll = n.scroll.saturating_add_signed(step).min(count - 3);
        } else if n.page != Page::Settings {
            let i = (n.page as isize + step).rem_euclid(PAGES.len() as isize);
            m.show(PAGES[i as usize]);
        }
    }
    fn can_grab(&self, p: Pos2, rect: Rect) -> bool {
        let m = &self.model;
        if (cfg!(not(target_os = "linux")) && m.prefs.tray)
            || m.prefs.locked
            || m.desk.editing.is_some()
            || m.alerts.current.is_some()
        {
            return false;
        }
        if m.nav.open {
            return m.motion.reveal.x > 0.75 && pages::drag_area(rect).contains(p);
        }
        // The panel is still under the pointer while the greeting folds it.
        if m.motion.greeting.is_some() || m.motion.reveal.x > 0.01 {
            return false;
        }
        // Reserve the leading square for the raccoon in either orientation.
        let offset = p - rect.min;
        let along = if m.prefs.vertical { offset.y } else { offset.x };
        rect.contains(p) && along >= rect.width().min(rect.height())
    }

    fn move_island(&mut self, ctx: &Context) -> Result<bool> {
        let ((pressed, released), held, cancel) = ctx.input(|i| {
            (
                primary_positions(&i.events),
                i.pointer.primary_down(),
                i.pointer.secondary_pressed(),
            )
        });
        // A shrinking X11 input shape can cause CursorLeft before ButtonRelease.
        // egui then keeps primary_down set. Only a new press may rearm it.
        let tracking = held && (self.primary_down || pressed.is_some());
        let pointer = if tracking {
            self.desktop.pressed_pointer()?
        } else {
            None
        };
        self.primary_down = pointer.is_some();
        if self.model.prefs.locked || cancel {
            self.drag = None;
            return Ok(false);
        }
        let scale = ctx.pixels_per_point();
        let rect = self.contour(ctx).rect;
        if ctx
            .pointer_hover_pos()
            .is_some_and(|p| self.can_grab(p, rect))
        {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
        if let Some(p) = pressed {
            self.drag = self.can_grab(p, rect).then(|| WindowDrag {
                start: self.desktop.origin + p.to_vec2() * scale,
                grab: (p - rect.min) * scale,
                moving: false,
            });
        }
        let Some(mut drag) = self.drag.take() else {
            return Ok(false);
        };
        // Use the last motion before release, never the cursor's later position.
        let pointer = match (pointer, released) {
            (Some(p), _) => p,
            (None, Some(p)) => self.desktop.origin + p.to_vec2() * scale,
            // X11 can observe button-up one frame before the release event.
            (None, None) => {
                let moving = drag.moving;
                self.drag = tracking.then_some(drag);
                return Ok(moving);
            }
        };
        drag.moving |= pointer.distance(drag.start) >= 5. * scale;
        if drag.moving {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            self.pointer_watch = None;
            self.resting = None;
            self.model.nav.tap = None;
            let desired = Rect::from_min_size(pointer - drag.grab, rect.size() * scale);
            self.model
                .prefs
                .set_position(self.desktop.dragged_position(pointer, desired, scale));
        }
        let moving = drag.moving;
        if self.primary_down {
            self.drag = Some(drag);
        }
        Ok(moving)
    }

    fn input(&mut self, ctx: &Context) {
        let (over, menu, scroll, drop, files) = ctx.input(|i| {
            (
                i.pointer.hover_pos().is_some(),
                i.pointer.secondary_clicked(),
                i.raw_scroll_delta.y,
                !i.raw.hovered_files.is_empty(),
                i.raw.dropped_files.clone(),
            )
        });
        if self.model.desk.editing.is_some() {
            return;
        }
        #[cfg(not(target_os = "linux"))]
        if self.model.recording.is_none()
            && self.model.nav.open
            && ctx.input(|i| i.key_pressed(Key::Escape))
        {
            self.model.fold();
            return;
        }
        if menu {
            self.model.show(Page::Settings);
        }
        if drop || !files.is_empty() {
            self.model.show(Page::Shelf);
            let shelf = &mut self.model.files;
            for path in files
                .into_iter()
                .filter_map(|f| f.path)
                .filter(|p| p.is_absolute())
            {
                shelf.retain(|p| p != &path);
                shelf.insert(0, path);
                shelf.truncate(30);
            }
        }
        let stationary = self.stationary(ctx);
        self.model
            .fold_on_leave(over || drop || stationary, self.primary_down);
        self.wheel(scroll);
    }

    fn stationary(&mut self, ctx: &Context) -> bool {
        let Some(old) = self.resting else {
            return false;
        };
        let nav = &self.model.nav;
        if !nav.open || nav.pinned || nav.page == Page::Settings {
            self.resting = None;
        } else if let Some(p) = ctx.pointer_hover_pos() {
            self.pointer_watch = None;
            if old.distance(p) > 5. {
                self.resting = None;
            }
        } else if self
            .pointer_watch
            .get_or_insert_with(|| self.desktop.watch_pointer(old, ctx))
            .moved()
        {
            self.resting = None;
        }
        if self.resting.is_none() {
            self.pointer_watch = None;
        }
        self.resting.is_some()
    }

    fn contour(&self, ctx: &Context) -> Contour {
        let m = &self.model;
        let a = &m.motion;
        let offset = if m.prefs.motion { a.offset(m.now) } else { 0. };
        let size = a.size();
        let surface = ctx.screen_rect();
        let fraction = m.prefs.position().fraction();
        let mut origin = surface.min + m.prefs.offset(surface.size(), size);
        let drift = offset + self.drift as f32 / ctx.pixels_per_point();
        if m.prefs.vertical {
            origin.y += drift;
        } else {
            origin.x += drift;
        }
        let origin = origin.clamp(surface.min, (surface.max - size).max(surface.min));
        let rect = Rect::from_min_size(origin, size);
        let corner = (24. + a.reveal.x * 10.).min(size.min_elem() * 0.5);
        let side = if fraction.x > 0.5 { -1. } else { 1. };
        let orb = (a.orb.x > 0.04).then(|| {
            Rect::from_center_size(
                rect.center() + vec2(side * (size.x / 2. + 28. * a.orb.x), 0.),
                Vec2::splat(36. * a.orb.x),
            )
        });
        let pet = a.greeting.map(|_| {
            let pet_size = if m.prefs.palette().new_year {
                new_year::GREETING_SIZE
            } else {
                vec2(162., 120.)
            };
            let delta = if m.prefs.vertical {
                vec2(side * ((size.x + pet_size.x) / 2. + 11.), 0.)
            } else {
                let sign = if fraction.y > 0.5 { -1. } else { 1. };
                vec2(0., sign * ((size.y + pet_size.y) / 2. + 10.))
            };
            let center = surface.shrink2(pet_size / 2.).clamp(rect.center() + delta);
            Rect::from_center_size(center, pet_size)
        });
        Contour {
            rect,
            corner,
            edge: Edge::attached(&m.prefs),
            orb,
            pet,
        }
    }
    fn material(&self, ctx: &Context, c: &Contour) -> Material {
        let m = &self.model;
        let theme = m.prefs.palette();
        let light = if m.prefs.motion {
            ctx.pointer_hover_pos()
                .map(|p| 2. * (p - c.rect.center()) / c.rect.size())
        } else {
            None
        };
        let p = light.unwrap_or(vec2(-0.73, -0.6));
        let beam = if m.prefs.motion {
            (((m.now - m.motion.sweep) / 0.82) as f32).min(1.) * 4. - 2.
        } else {
            2.
        };
        let mut tint = theme.tint;
        if !self.desktop.composited {
            tint[3] = 1.;
        }
        let [r, g, b, _] = theme.accent.to_normalized_gamma_f32();
        Material {
            rect: c.rect,
            corner: c.corner,
            edge: c.edge,
            tint,
            accent: [r, g, b],
            new_year: theme.new_year,
            optics: [
                p.x,
                p.y,
                beam,
                if m.prefs.position().x > 0.5 {
                    -m.motion.orb.x
                } else {
                    m.motion.orb.x
                },
            ],
        }
    }

    fn render(&mut self, ctx: &Context, c: &Contour, moving: bool) {
        let rect = c.rect;
        let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::new("surface")));
        self.glass.paint(&painter, self.material(ctx, c));
        let mut canvas = Canvas {
            paint: painter,
            art: &self.assets,
            theme: self.model.prefs.palette(),
            composited: self.desktop.composited,
            origin: rect.min,
            cursor: ctx.pointer_hover_pos().filter(|_| !moving),
            click: !moving && ctx.input(|i| i.pointer.primary_clicked()),
            down: !moving && self.primary_down,
        };
        if let Some(orb) = c.orb {
            canvas
                .paint
                .set_opacity(self.model.motion.orb.x.clamp(0., 1.));
            canvas.icon(
                "chat",
                [orb.center().x - rect.left(), rect.height() / 2., 19.],
                canvas.theme.text,
            );
            canvas
                .paint
                .circle_filled(orb.center() + vec2(10., -10.), 3.5, CORAL);
            if canvas.click && canvas.cursor.is_some_and(|p| orb.contains(p)) {
                self.model.show(Page::Inbox);
                canvas.click = false;
            }
        }
        if let Some(pet) = c.pet {
            greeting(&mut canvas, &self.model, pet);
        }
        let t = self.model.motion.reveal.x.clamp(0., 1.);
        if t < 0.34 {
            small(&mut canvas, &mut self.model, rect);
        }
        if t > 0.24 {
            panel(&mut canvas, &mut self.model, rect);
        }
    }
    fn fit_surface(&mut self, ctx: &Context, target_height: f32, moving: bool) {
        // Resizing a floating or vertical surface would move its origin.
        // Only the top preset can shrink the swap area without moving.
        let m = &self.model;
        let panel = m.motion.height.x.max(target_height);
        let height = if m.prefs.vertical
            || !m.prefs.position().display.is_empty()
            || !m.prefs.motion
            || panel > 252.
        {
            WINDOW_SIZE.y
        } else if m.motion.greeting.is_some() {
            if panel > 86. { WINDOW_SIZE.y } else { 244. }
        } else if !m.nav.open
            && m.playing()
            && ctx.pointer_hover_pos().is_none()
            && (self.surface_height == 136. || !moving)
        {
            136.
        } else {
            304.
        };
        if self.surface_height != height {
            self.surface_height = height;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(WINDOW_SIZE.x, height)));
        }
    }

    fn schedule(&self, ctx: &Context, paint_at: f64) {
        let mut deadline = paint_at
            .min(self.model.now + 3600.)
            .min(self.desktop.check_at)
            .min(self.model.next_event());
        if self.model.prefs.oled && !self.model.nav.open && self.shift_at > self.model.now {
            deadline = deadline.min(self.shift_at);
        }
        // egui 0.31 subtracts predicted_dt from every delayed wakeup.
        let lead = ctx.input(|i| i.predicted_dt);
        let delay = (deadline - self.start.elapsed().as_secs_f64()).max(0.);
        ctx.request_repaint_after(Duration::from_secs_f64(delay) + Duration::from_secs_f32(lead));
    }

    fn frame(&mut self, ctx: &Context) -> Result<()> {
        let now = self.start.elapsed().as_secs_f64();
        #[cfg(not(target_os = "linux"))]
        {
            self.model.now = now;
            let pending = self.model.pending_binding.is_some();
            self.model.with_active_bindings(|m| self.desktop.events(m));
            if pending {
                ctx.request_repaint();
            }
        }
        self.desktop.refresh(now, &self.model.prefs, ctx)?;
        let was_open = self.model.nav.open;
        let old_height = self.model.motion.height.x;
        let alert_before = self.model.alerts.current.is_some();
        self.model.tick(now, self.desktop.hidden);
        if alert_before != self.model.alerts.current.is_some() || was_open != self.model.nav.open {
            ctx.request_repaint();
        }
        #[cfg(not(target_os = "linux"))]
        if self.model.recording.is_some() {
            self.model.capture(ctx);
            if self.model.recording.is_none() {
                self.desktop.text_focus(false)?;
            }
        }
        let desk = &mut self.model.desk;
        if let Err(e) = desk.clips.sync(desk.recording(), ctx) {
            desk.disable_clips(e);
        }
        #[cfg(not(target_os = "linux"))]
        if self.model.prefs.tray && !self.model.nav.open && self.model.alerts.current.is_none() {
            self.model.persist();
            self.desktop
                .sync(self.contour(ctx), ctx.pixels_per_point())?;
            self.schedule(ctx, self.desktop.check_at);
            return Ok(());
        }
        if self.desktop.hidden {
            self.drag = None;
            self.primary_down = false;
            self.resting = None;
            self.pointer_watch = None;
            if self.model.desk.editing.is_none() {
                self.model.fold();
            }
            self.model.persist();
            self.desktop.text_focus(false)?;
            self.desktop
                .sync(self.contour(ctx), ctx.pixels_per_point())?;
            self.schedule(ctx, self.desktop.check_at);
            return Ok(());
        }
        let page = self.model.nav.page;
        let moving = self.move_island(ctx)?;
        if !moving {
            self.input(ctx);
        }
        self.desktop.place(&self.model.prefs, ctx)?;
        if !self.model.prefs.oled {
            self.drift = 0;
        } else if now >= self.shift_at && !self.model.nav.open && ctx.pointer_hover_pos().is_none()
        {
            self.drift = match self.drift {
                3 => 2,
                -3 => -2,
                _ => {
                    let phase = (now / 45.) as i32 % 12;
                    let goal = 3 - (phase - 3).abs() + 2 * (phase - 9).max(0);
                    self.drift + (goal - self.drift).signum()
                }
            };
            self.shift_at = now + 45.;
        }
        let target = self.model.target();
        let target_height = target.size.y;
        // A native icon has no visible capsule to expand from. Present the
        // complete panel on its first frame without moving the anchor.
        let animate_size =
            self.model.prefs.motion && !(cfg!(not(target_os = "linux")) && self.model.prefs.tray);
        let active = self.model.motion.advance(target, now, animate_size)
            || (self.model.prefs.motion && now - self.model.motion.changed < 0.29);
        self.fit_surface(ctx, target_height, active);
        let contour = self.contour(ctx);
        let editing = self.model.desk.editing.is_some();
        #[cfg(windows)]
        if self.model.nav.open
            && self.model.nav.page == Page::Settings
            && self.model.nav.panel == model::Panel::Messages
            && ctx.input(|i| i.pointer.primary_clicked())
        {
            // Windows presents the access prompt for the foreground UI thread.
            self.desktop.text_focus(true)?;
        }
        #[cfg(not(target_os = "linux"))]
        let recording = self.model.recording.is_some();
        self.render(ctx, &contour, moving);
        #[cfg(not(target_os = "linux"))]
        {
            if self.model.nav.page != Page::Settings
                || self.model.nav.panel != model::Panel::Shortcuts
            {
                self.model.recording = None;
            }
            if recording != self.model.recording.is_some() {
                self.desktop.text_focus(self.model.recording.is_some())?;
            }
        }
        if was_open != self.model.nav.open || alert_before != self.model.alerts.current.is_some() {
            ctx.request_repaint();
        }
        let editor_open = self.model.desk.editing.is_some();
        if editing != editor_open || editor_open && ctx.input(|i| i.pointer.primary_pressed()) {
            self.desktop.text_focus(editor_open)?;
        }
        let view_changed = page != self.model.nav.page || editing != editor_open;
        // A long vertical island can shrink past a stationary pointer even
        // when the same page opens. Wait for actual motion before folding.
        if self.model.nav.open
            && (!was_open || page != self.model.nav.page)
            && self.model.target().size.y < old_height - 4.
        {
            self.pointer_watch = None;
            self.resting = ctx.pointer_hover_pos();
        }
        self.desktop.sync(contour, ctx.pixels_per_point())?;
        if self.model.nav.dragging.is_none() && self.drag.is_none() {
            self.model.persist();
        }
        let clicked = ctx.input(|i| i.pointer.any_click());
        let period = self.model.paint_interval(
            active || clicked || view_changed || self.drag.is_some(),
            self.desktop.frame_period,
        );
        self.schedule(ctx, now + period);
        Ok(())
    }
}

fn greeting(c: &mut Canvas<'_>, m: &Model, rect: Rect) {
    let elapsed = (m.now - m.motion.greeting.unwrap()) as f32;
    let t = if m.prefs.motion { elapsed } else { 0.75 };
    let pose = Greeting::at(t);
    let xy = rect.center() - c.origin;
    c.paint.set_opacity(pose.alpha);
    if c.theme.new_year {
        new_year::celebrate(c, xy, t, pose);
        return;
    }
    c.head(
        xy.into(),
        Head {
            width: 143. * pose.scale,
            angle: pose.angle,
            happy: true,
            look: Vec2::ZERO,
        },
    );
    for (x, y, s, color) in [
        (-60., -42., 16., GOLD),
        (72., -15., 13., ICE),
        (59., 38., 10., GOLD),
    ] {
        c.icon(
            "spark",
            [xy.x + x * pose.scale, xy.y + y * pose.scale, s * pose.scale],
            color,
        );
    }
}

fn small(c: &mut Canvas<'_>, m: &mut Model, rect: Rect) {
    let alpha = (1. - 3. * m.motion.reveal.x).clamp(0., 1.);
    c.paint.set_clip_rect(rect);
    c.paint.set_opacity(alpha);
    if m.alerts.current.is_some() {
        c.origin = rect.center() - vec2(172., 38.);
        c.paint.set_opacity(
            alpha * smooth((rect.height() - 48.) / 24.) * smooth((rect.width() - 205.) / 130.),
        );
        pages::toast(c, m);
    } else {
        if m.prefs.vertical {
            c.origin.x = rect.center().x - 24.;
            let height = m.prefs.compact_size(m.playing()).y;
            c.origin.y = rect.center().y - height / 2.;
            c.paint
                .set_opacity(alpha * smooth((rect.height() - 84.) / (height - 84.)));
            pages::vertical(c, m, height);
        } else {
            c.origin.y = rect.center().y - 24.;
            pages::compact(c, m, rect.width());
        }
        if c.click && !m.nav.open && m.motion.greeting.is_none() {
            m.tap();
        }
    }
}

fn panel(c: &mut Canvas<'_>, m: &mut Model, rect: Rect) {
    let t = m.motion.reveal.x.clamp(0., 1.);
    let alpha = ((t - 0.24) * 1.65).clamp(0., 1.);
    let layer = LayerId::new(Order::Middle, Id::new("content"));
    let ctx = c.paint.ctx().clone();
    c.paint = Painter::new(ctx.clone(), layer, rect.shrink(1.));
    c.paint.set_opacity(alpha);
    c.origin = pos2(rect.center().x - 237., rect.top());
    let click = c.click;
    c.click &= m.nav.open && t > 0.75;
    let editing = m.desk.editing.is_some();
    c.click &= !editing;
    let header_hit = pages::header(c, m);
    c.click &= !header_hit;
    let nav_hit = !editing && m.nav.page != Page::Settings && pages::nav(c, m, rect.height());
    c.click &= !nav_hit;
    let fade = if m.prefs.motion {
        smooth(((m.now - m.motion.changed) / 0.285) as f32)
    } else {
        1.
    };
    c.origin.x += 16. * (1. - fade);
    c.paint.set_opacity(alpha * (0.08 + 0.92 * fade));
    if editing {
        c.click = click && m.nav.open;
    }
    c.origin.y += match m.nav.page {
        Page::Home | Page::Focus | Page::Music => 59.,
        Page::Shelf | Page::Inbox => 35.,
        _ => 0.,
    };
    let action = pages::body(c, m) || header_hit || nav_hit;
    if !action && click && m.nav.open {
        m.tap();
    }
    let scale = 0.82 + 0.18 * t;
    let shift = rect.center().to_vec2() * (1. - scale) - vec2(0., 9. * (1. - t));
    ctx.transform_layer_shapes(layer, TSTransform::new(shift, scale));
}

impl eframe::App for Island {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if let Err(e) = self.frame(ctx) {
            eprintln!("桌面窗口更新失败 {e}");
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }
    fn clear_color(&self, _: &Visuals) -> [f32; 4] {
        [0.; 4]
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        let _ = self.desktop.text_focus(false);
        self.model.persist();
        if let Some(gl) = gl {
            self.glass.release(gl);
        }
    }
}

fn main() -> eframe::Result {
    let viewport = ViewportBuilder::default()
        .with_title("小浣熊灵动岛")
        .with_icon(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
                .expect("应用图标 PNG 无效"),
        )
        .with_app_id("raccoon-island")
        .with_inner_size(WINDOW_SIZE)
        .with_decorations(false)
        .with_active(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_transparent(true)
        .with_always_on_top();
    let options = eframe::NativeOptions {
        viewport,
        vsync: true,
        persist_window: false,
        #[cfg(target_os = "linux")]
        event_loop_builder: Some(Box::new(|b| {
            b.with_x11();
        })),
        ..Default::default()
    };
    eframe::run_native(
        "raccoon-island",
        options,
        Box::new(|cc| Ok(Box::new(Island::new(cc)?))),
    )
}
