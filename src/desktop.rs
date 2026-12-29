use crate::preferences::{Position, Preferences};
use anyhow::{Result, bail, ensure};
use eframe::egui::{Context, Pos2, Rect, Vec2, pos2, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::Duration,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::{ConnectionExt as _, ModeFlag, ModeInfo, NotifyMask},
        shape::{ConnectionExt as _, SK, SO},
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::*,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

x11rb::atom_manager! {
    pub Atoms: AtomSet {
        _NET_WM_WINDOW_TYPE,_NET_WM_WINDOW_TYPE_DOCK,_NET_WM_STATE,_NET_WM_STATE_ABOVE,
        _NET_WM_STATE_SKIP_TASKBAR,_NET_WM_STATE_SKIP_PAGER,_KDE_NET_WM_BLUR_BEHIND_REGION,
        _NET_ACTIVE_WINDOW,_NET_WM_STATE_FULLSCREEN,_RACCOON_ISLAND_INSTANCE,
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Outline {
    x: i16,
    y: i16,
    w: u16,
    h: u16,
    r: u16,
    shoulder: u16,
}

impl Outline {
    fn pixels(rect: Rect, scale: f32, r: f32, shoulder: f32) -> Self {
        Self {
            x: (rect.left() * scale).round() as i16,
            y: (rect.top() * scale).round() as i16,
            w: (rect.width() * scale).round() as u16,
            h: (rect.height() * scale).round() as u16,
            r: (r * scale).round() as u16,
            shoulder: (shoulder * scale).round() as u16,
        }
    }
    fn inset(&self, row: u16) -> i16 {
        let y = row as f32 + 0.5;
        let bottom = self.h as f32 - y;
        let arc = |radius: f32, dist: f32| {
            radius
                - (radius * radius - (radius - dist).max(0.).powi(2))
                    .max(0.)
                    .sqrt()
        };
        if self.shoulder > 0 && y < bottom {
            return -arc(self.shoulder as f32, y).round() as i16;
        }
        arc(self.r as f32, y.min(bottom)).round() as i16
    }
    fn append(&self, rects: &mut Vec<Rectangle>) {
        let mut row = 0;
        let corner = self.r.max(self.shoulder);
        while row < self.h {
            // The straight middle rows are one span regardless of display scale.
            let rows = if row == corner {
                self.h.saturating_sub(2 * corner).max(1)
            } else {
                1
            };
            let inset = self.inset(row);
            let x = self.x + inset;
            let width = (self.w as i32 - 2 * inset as i32).max(1) as u16;
            let y = self.y + row as i16;
            if let Some(last) = rects.last_mut()
                && last.x == x
                && last.width == width
                && last.y + last.height as i16 == y
            {
                last.height += rows;
            } else {
                rects.push(Rectangle {
                    x,
                    y,
                    width,
                    height: rows,
                });
            }
            row += rows;
        }
    }
}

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

    // The shape generator works in top-notch coordinates. Rotate its spans
    // as a group so the input, compositor blur and visible edge stay aligned.
    fn append(self, mut outline: Outline, regions: &mut Vec<Rectangle>) {
        if self == Self::Top {
            outline.append(regions);
            return;
        }
        let (x, y) = (outline.x, outline.y);
        outline.x = 0;
        outline.y = 0;
        if matches!(self, Self::Left | Self::Right) {
            std::mem::swap(&mut outline.w, &mut outline.h);
        }
        outline.append(regions);
        for span in regions {
            if matches!(self, Self::Bottom | Self::Right) {
                span.y = outline.h as i16 - span.y - span.height as i16;
            }
            if matches!(self, Self::Left | Self::Right) {
                std::mem::swap(&mut span.x, &mut span.y);
                std::mem::swap(&mut span.width, &mut span.height);
            }
            span.x += x;
            span.y += y;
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

const POLL_INTERVAL: f64 = 0.85;
const DEFAULT_PERIOD: f64 = 1. / 60.;

fn frame_period(mode: &ModeInfo) -> f64 {
    let mut hz = f64::from(mode.dot_clock) / (f64::from(mode.htotal) * f64::from(mode.vtotal));
    if mode.mode_flags.contains(ModeFlag::INTERLACE) {
        hz *= 2.;
    }
    if mode.mode_flags.contains(ModeFlag::DOUBLE_SCAN) {
        hz /= 2.;
    }
    // Virtual outputs can advertise a zero or missing pixel clock.
    if (1.0..=1000.).contains(&hz) {
        1. / hz
    } else {
        DEFAULT_PERIOD
    }
}

// Only coverage of the island affects its visibility. Focus changes between
// ordinary windows should never schedule a draw or enumerate the outputs.
struct Focus {
    conn: Arc<RustConnection>,
    root: Window,
    atoms: Atoms,
    active: Option<Window>,
    watching_geometry: bool,
    position: (i32, i32),
    covered: bool,
}
impl Focus {
    fn changed(&mut self) -> Result<bool> {
        let covered = self.fullscreen(self.position.0, self.position.1)?;
        let changed = self.covered != covered;
        self.covered = covered;
        Ok(changed)
    }
    fn follow(&mut self, active: Option<Window>) -> Result<()> {
        if self.active != active {
            if let Some(old) = self.active {
                self.conn.change_window_attributes(
                    old,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
                )?;
            }
            if let Some(new) = active {
                self.conn.change_window_attributes(
                    new,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
                )?;
            }
            self.active = active;
            self.watching_geometry = false;
        }
        Ok(())
    }
    fn fullscreen(&mut self, center: i32, y: i32) -> Result<bool> {
        let a = self.atoms;
        let w = self
            .conn
            .get_property(
                false,
                self.root,
                a._NET_ACTIVE_WINDOW,
                AtomEnum::WINDOW,
                0,
                1,
            )?
            .reply()?;
        self.follow(
            w.value32()
                .and_then(|mut v| v.next())
                .filter(|x| *x != 0 && *x != self.root),
        )?;
        let Some(active) = self.active else {
            return Ok(false);
        };
        let states = self
            .conn
            .get_property(false, active, a._NET_WM_STATE, AtomEnum::ATOM, 0, 64)?
            .reply()?;
        let fullscreen = states
            .value32()
            .is_some_and(|mut v| v.any(|a1| a1 == a._NET_WM_STATE_FULLSCREEN));
        // A fullscreen window can move to another monitor without changing state.
        if self.watching_geometry != fullscreen {
            let mut mask = EventMask::PROPERTY_CHANGE;
            if fullscreen {
                mask |= EventMask::STRUCTURE_NOTIFY;
            }
            self.conn.change_window_attributes(
                active,
                &ChangeWindowAttributesAux::new().event_mask(mask),
            )?;
            self.conn.flush()?;
            self.watching_geometry = fullscreen;
        }
        if !fullscreen {
            return Ok(false);
        }
        let active_at_island = self
            .conn
            .translate_coordinates(self.root, active, center as i16, y as i16)?
            .reply()?;
        let bounds = self.conn.get_geometry(active)?.reply()?;
        Ok(
            (0..bounds.width as i32).contains(&(active_at_island.dst_x as i32))
                && (0..bounds.height as i32).contains(&(active_at_island.dst_y as i32)),
        )
    }
}

// Only needed when a page shrinks past the stationary pointer. X11 pointer
// warps can bypass raw motion events, so confirm displacement off the UI thread.
pub struct PointerWatch(Arc<AtomicBool>);
impl PointerWatch {
    pub fn moved(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

struct Monitor {
    name: String,
    bounds: Rect,
    period: f64,
}

pub struct Desktop {
    conn: Arc<RustConnection>,
    changes: Receiver<()>,
    focus: Arc<Mutex<Focus>>,
    return_focus: Option<Window>,
    pub frame_period: f64,
    pub check_at: f64,
    check_interval: f64,
    win: Window,
    root: Window,
    atoms: Atoms,
    cm: Atom,
    previous: Option<([Outline; 3], Option<Edge>)>,
    monitors: Vec<Monitor>,
    active_bounds: Rect,
    pub origin: Pos2,
    pub composited: bool,
    pub hidden: bool,
}

impl Desktop {
    pub fn attach(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        let win = match cc.window_handle()?.as_raw() {
            RawWindowHandle::Xlib(h) => h.window as u32,
            RawWindowHandle::Xcb(h) => h.window.get(),
            _ => bail!("需要 X11 桌面"),
        };
        let (conn, index) = x11rb::connect(None)?;
        let root = conn.setup().roots[index].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        let cm = conn
            .intern_atom(false, format!("_NET_WM_CM_S{index}").as_bytes())?
            .reply()?
            .atom;
        let (sender, changes) = mpsc::sync_channel(1);
        let conn = Arc::new(conn);
        let focus = Focus {
            conn: conn.clone(),
            root,
            atoms,
            active: None,
            watching_geometry: false,
            position: (0, 0),
            covered: false,
        };
        let mut desktop = Self {
            conn,
            changes,
            focus: Arc::new(Mutex::new(focus)),
            return_focus: None,
            frame_period: DEFAULT_PERIOD,
            check_at: 0.,
            check_interval: 30.,
            win,
            root,
            atoms,
            cm,
            previous: None,
            monitors: Vec::new(),
            active_bounds: Rect::NOTHING,
            origin: Pos2::ZERO,
            composited: true,
            hidden: false,
        };
        desktop.prepare()?;
        if let Err(e) = desktop.subscribe() {
            eprintln!("X11 桌面事件不可用，改用定时检查 {e}");
            desktop.check_interval = POLL_INTERVAL;
        }
        // Even a partially successful subscription can leave queued events.
        desktop.watch(sender, cc.egui_ctx.clone());
        Ok(desktop)
    }
    pub fn text_focus(&mut self, editing: bool) -> Result<()> {
        if !editing && self.return_focus.is_none() {
            return Ok(());
        }
        let previous = self.conn.get_input_focus()?.reply()?.focus;
        if editing {
            if previous == self.win {
                return Ok(());
            }
            self.conn
                .set_input_focus(InputFocus::PARENT, self.win, x11rb::CURRENT_TIME)?
                .check()?;
            self.return_focus = Some(previous);
        } else if let Some(old) = self.return_focus.take()
            && previous == self.win
        {
            // The editor may outlive the application that previously had focus.
            if self
                .conn
                .set_input_focus(InputFocus::PARENT, old.max(1), x11rb::CURRENT_TIME)?
                .check()
                .is_err()
            {
                self.conn
                    .set_input_focus(InputFocus::POINTER_ROOT, 1u32, x11rb::CURRENT_TIME)?
                    .check()?;
            }
        }
        Ok(())
    }
    fn subscribe(&self) -> Result<()> {
        self.conn
            .change_window_attributes(
                self.root,
                &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
            )?
            .check()?;
        self.conn
            .randr_select_input(
                self.root,
                NotifyMask::SCREEN_CHANGE
                    | NotifyMask::CRTC_CHANGE
                    | NotifyMask::OUTPUT_CHANGE
                    | NotifyMask::RESOURCE_CHANGE,
            )?
            .check()?;
        self.conn.xfixes_query_version(5, 0)?.reply()?;
        let owners = SelectionEventMask::SET_SELECTION_OWNER
            | SelectionEventMask::SELECTION_WINDOW_DESTROY
            | SelectionEventMask::SELECTION_CLIENT_CLOSE;
        self.conn
            .xfixes_select_selection_input(self.win, self.cm, owners)?
            .check()?;
        Ok(())
    }
    fn watch(&self, tx: mpsc::SyncSender<()>, ctx: Context) {
        let conn = Arc::clone(&self.conn);
        let atoms = self.atoms;
        let focus = self.focus.clone();
        thread::spawn(move || {
            while let Ok(event) = conn.wait_for_event() {
                let changed = match event {
                    Event::PropertyNotify(p)
                        if p.atom != atoms._NET_ACTIVE_WINDOW && p.atom != atoms._NET_WM_STATE =>
                    {
                        false
                    }
                    Event::PropertyNotify(_)
                    | Event::ConfigureNotify(_)
                    | Event::DestroyNotify(_) => {
                        // A window may disappear between the event and our query.
                        // Ask the main loop to reconcile the state on failure.
                        focus.lock().unwrap().changed().unwrap_or(true)
                    }
                    Event::RandrNotify(_)
                    | Event::RandrScreenChangeNotify(_)
                    | Event::XfixesSelectionNotify(_) => true,
                    _ => false,
                };
                if changed && tx.try_send(()).is_ok() {
                    ctx.request_repaint();
                }
            }
            drop(tx);
            ctx.request_repaint();
        });
    }

    fn prepare(&self) -> Result<()> {
        let a = &self.atoms;
        let c = &self.conn;
        ensure!(
            c.get_selection_owner(a._RACCOON_ISLAND_INSTANCE)?
                .reply()?
                .owner
                == 0,
            "小浣熊灵动岛已在运行"
        );
        c.set_selection_owner(self.win, a._RACCOON_ISLAND_INSTANCE, x11rb::CURRENT_TIME)?;
        c.change_window_attributes(
            self.win,
            &ChangeWindowAttributesAux::new().override_redirect(1),
        )?
        .check()?;
        c.change_property32(
            PropMode::REPLACE,
            self.win,
            a._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[a._NET_WM_WINDOW_TYPE_DOCK],
        )?;
        c.change_property32(
            PropMode::REPLACE,
            self.win,
            a._NET_WM_STATE,
            AtomEnum::ATOM,
            &[
                a._NET_WM_STATE_ABOVE,
                a._NET_WM_STATE_SKIP_TASKBAR,
                a._NET_WM_STATE_SKIP_PAGER,
            ],
        )?;
        c.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            self.win,
            0,
            0,
            &[],
        )?
        .check()?;
        Ok(())
    }
    pub fn watch_pointer(&self, anchor: Pos2, ctx: &Context) -> PointerWatch {
        let watch = PointerWatch(Arc::new(AtomicBool::new(false)));
        let active = Arc::downgrade(&watch.0);
        let (conn, win) = (self.conn.clone(), self.win);
        let (ctx, scale) = (ctx.clone(), ctx.pixels_per_point());
        thread::spawn(move || {
            while let Some(moved) = active.upgrade() {
                let pointer = conn.query_pointer(win).ok().and_then(|p| p.reply().ok());
                if pointer.is_none_or(|p| {
                    let pos = pos2(p.win_x as f32 / scale, p.win_y as f32 / scale);
                    anchor.distance(pos) > 5.
                }) {
                    moved.store(true, Ordering::Relaxed);
                    ctx.request_repaint();
                    return;
                }
                drop(moved);
                thread::sleep(Duration::from_millis(80));
            }
        });
        watch
    }
    fn period(&self, output: u32) -> Result<f64> {
        let resources = self
            .conn
            .randr_get_screen_resources_current(self.root)?
            .reply()?;
        let timestamp = resources.config_timestamp;
        let crtc = self
            .conn
            .randr_get_output_info(output, timestamp)?
            .reply()?
            .crtc;
        if crtc == 0 {
            return Ok(DEFAULT_PERIOD);
        }
        let current = self
            .conn
            .randr_get_crtc_info(crtc, timestamp)?
            .reply()?
            .mode;
        Ok(resources
            .modes
            .iter()
            .find(|m| m.id == current)
            .map_or(DEFAULT_PERIOD, frame_period))
    }
    fn monitors(&self) -> Result<Vec<Monitor>> {
        let mut monitors = Vec::new();
        if let Ok(mut outputs) = self.conn.randr_get_monitors(self.root, true)?.reply() {
            outputs.monitors.sort_by_key(|m| !m.primary);
            for m in outputs.monitors {
                let name = self.conn.get_atom_name(m.name)?.reply()?.name;
                monitors.push(Monitor {
                    name: String::from_utf8_lossy(&name).into_owned(),
                    bounds: Rect::from_min_size(
                        pos2(m.x as f32, m.y as f32),
                        vec2(m.width as f32, m.height as f32),
                    ),
                    period: m
                        .outputs
                        .first()
                        .and_then(|&id| self.period(id).ok())
                        .unwrap_or(DEFAULT_PERIOD),
                });
            }
        }
        if monitors.is_empty() {
            let root = self.conn.get_geometry(self.root)?.reply()?;
            monitors.push(Monitor {
                name: "root".into(),
                bounds: Rect::from_min_size(
                    Pos2::ZERO,
                    vec2(root.width as f32, root.height as f32),
                ),
                period: DEFAULT_PERIOD,
            });
        }
        Ok(monitors)
    }
    fn monitor(&self, position: &Position) -> &Monitor {
        self.monitors
            .iter()
            .find(|m| m.name == position.display)
            .unwrap_or(&self.monitors[0])
    }
    pub fn pressed_pointer(&self) -> Result<Option<Pos2>> {
        let p = self.conn.query_pointer(self.root)?.reply()?;
        Ok(p.mask
            .contains(KeyButMask::BUTTON1)
            .then(|| pos2(p.root_x as f32, p.root_y as f32)))
    }
    pub fn dragged_position(&self, pointer: Pos2, rect: Rect, scale: f32) -> Position {
        let monitor = self
            .monitors
            .iter()
            .min_by(|a, b| {
                a.bounds
                    .distance_to_pos(pointer)
                    .total_cmp(&b.bounds.distance_to_pos(pointer))
            })
            .unwrap();
        let room = (monitor.bounds.size() - rect.size()).max(Vec2::splat(1.));
        let offset = rect.min - monitor.bounds.min;
        let fraction = |p: f32, span: f32| {
            if p <= 8. * scale {
                0.
            } else if span - p <= 8. * scale {
                1.
            } else {
                p / span
            }
        };
        Position {
            display: monitor.name.clone(),
            x: fraction(offset.x, room.x),
            y: fraction(offset.y, room.y),
        }
    }
    pub fn place(&mut self, prefs: &Preferences, ctx: &Context) -> Result<()> {
        let position = prefs.position();
        let monitor = self.monitor(position);
        let scale = ctx.pixels_per_point();
        let size = ctx.screen_rect().size() * scale;
        let origin = monitor.bounds.min + (monitor.bounds.size() - size) * position.fraction();
        let origin = pos2(origin.x.round(), origin.y.round());
        let period = monitor.period;
        let bounds = monitor.bounds;
        self.frame_period = period;
        let changed_display = self.active_bounds != bounds;
        if changed_display {
            self.active_bounds = bounds;
            self.check_at = 0.;
        }
        let moved = self.origin != origin;
        if moved {
            self.conn.configure_window(
                self.win,
                &ConfigureWindowAux::new()
                    .x(origin.x as i32)
                    .y(origin.y as i32)
                    .stack_mode(StackMode::ABOVE),
            )?;
            self.conn.flush()?;
            self.origin = origin;
        }
        if changed_display || moved {
            let compact = prefs.compact_size(false);
            let center =
                bounds.min + (prefs.offset(bounds.size() / scale, compact) + compact * 0.5) * scale;
            self.focus.lock().unwrap().position = (center.x as i32, center.y as i32);
        }
        Ok(())
    }
    pub fn refresh(&mut self, now: f64, prefs: &Preferences, ctx: &Context) -> Result<()> {
        let event = self.changes.try_recv();
        if event == Err(TryRecvError::Disconnected) {
            self.check_interval = POLL_INTERVAL;
            self.check_at = self.check_at.min(now + POLL_INTERVAL);
        }
        if event.is_err() && now < self.check_at {
            return Ok(());
        }
        self.check_at = now + POLL_INTERVAL;
        self.monitors = self.monitors()?;
        let geometry = self.conn.get_geometry(self.win)?;
        let compositor = self.conn.get_selection_owner(self.cm)?;
        let geometry = geometry.reply()?;
        let composited = compositor.reply()?.owner != 0;
        self.origin = pos2(geometry.x as f32, geometry.y as f32);
        self.place(prefs, ctx)?;
        let hidden = {
            let mut focus = self.focus.lock().unwrap();
            focus.changed()?;
            focus.covered
        };
        if composited != self.composited || hidden != self.hidden {
            self.previous = None;
            self.composited = composited;
            self.hidden = hidden;
            if !hidden {
                self.conn.configure_window(
                    self.win,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                )?;
            }
        }
        self.check_at = now + self.check_interval;
        Ok(())
    }
    pub fn sync(&mut self, c: Contour, scale: f32) -> Result<()> {
        let round = |r: Rect| Outline::pixels(r, scale, r.height() / 2., 0.);
        let outlines = if self.hidden {
            [Outline::default(); 3]
        } else {
            [
                Outline::pixels(
                    c.rect,
                    scale,
                    c.corner,
                    if c.edge.is_some() { 16. } else { 0. },
                ),
                c.orb.map(round).unwrap_or_default(),
                c.pet.map(round).unwrap_or_default(),
            ]
        };
        if self.previous == Some((outlines, c.edge)) {
            return Ok(());
        }
        let mut regions = Vec::new();
        c.edge
            .unwrap_or(Edge::Top)
            .append(outlines[0], &mut regions);
        outlines[1].append(&mut regions);
        self.conn.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            self.win,
            0,
            0,
            &regions,
        )?;
        self.blur(&regions)?;
        if !self.composited || self.hidden {
            outlines[2].append(&mut regions);
            self.conn.shape_rectangles(
                SO::SET,
                SK::BOUNDING,
                ClipOrdering::UNSORTED,
                self.win,
                0,
                0,
                &regions,
            )?;
        } else if self.previous.is_none() {
            self.conn
                .shape_mask(SO::SET, SK::BOUNDING, self.win, 0, 0, x11rb::NONE)?;
        }
        self.conn.flush()?;
        self.previous = Some((outlines, c.edge));
        Ok(())
    }
    fn blur(&self, regions: &[Rectangle]) -> Result<()> {
        let prop = self.atoms._KDE_NET_WM_BLUR_BEHIND_REGION;
        if self.composited && !regions.is_empty() {
            let pixels: Vec<u32> = regions
                .iter()
                .flat_map(|r| [r.x as u32, r.y as u32, r.width as u32, r.height as u32])
                .collect();
            self.conn.change_property32(
                PropMode::REPLACE,
                self.win,
                prop,
                AtomEnum::CARDINAL,
                &pixels,
            )?;
        } else {
            self.conn.delete_property(self.win, prop)?;
        }
        Ok(())
    }
}
