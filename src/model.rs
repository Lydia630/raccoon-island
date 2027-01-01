use crate::{
    alerts::{Alert, Alerts, Source},
    motion::{Motion, Target},
    preferences::{PluginWatch, Preferences, Reminders, Store},
    services::{Event, Power, Services, Track},
};
use anyhow::Result;
use eframe::egui::{Context, vec2};
use std::path::PathBuf;

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Page {
    #[default]
    Home,
    Music,
    Focus,
    Inbox,
    Shelf,
    Settings,
    Tools,
}
pub const PAGES: [Page; 5] = [
    Page::Home,
    Page::Music,
    Page::Focus,
    Page::Inbox,
    Page::Shelf,
];
#[derive(PartialEq, Default)]
pub enum Panel {
    #[default]
    Appearance,
    Placement,
    Reminders,
    Messages,
    Extras,
    #[cfg(not(target_os = "linux"))]
    Shortcuts,
}

pub struct Timer {
    pub minutes: u32,
    pub end: Option<f64>,
    pub paused: Option<f64>,
    pub resting: bool,
}
impl Default for Timer {
    fn default() -> Self {
        Self {
            minutes: 25,
            end: None,
            paused: None,
            resting: false,
        }
    }
}
impl Timer {
    pub fn seconds(&self, now: f64) -> f64 {
        self.end
            .map(|t| (t - now).max(0.))
            .or(self.paused)
            .unwrap_or((self.minutes * 60) as f64)
    }
    pub fn toggle(&mut self, now: f64) {
        let left = self.seconds(now);
        if self.end.take().is_some() {
            self.paused = Some(left)
        } else {
            self.end = Some(now + left);
            self.paused = None
        }
    }
    pub fn reset(&mut self) {
        self.end = None;
        self.paused = None;
    }
}
pub fn clock(seconds: f64) -> String {
    let n = seconds.max(0.).ceil() as u32;
    format!("{:02}:{:02}", n / 60, n % 60)
}

// A countdown changes at offsets from its own end, not at wall-clock boundaries.
fn countdown_tick(remaining: f64, unit: f64) -> f64 {
    let partial = remaining.rem_euclid(unit);
    if partial > 0. { partial } else { unit }
}

const FOLD: f64 = 0.34;
const DOUBLE_CLICK: f64 = 0.34;

#[derive(Clone, Copy, PartialEq)]
pub enum Slider {
    Width,
    Transparency,
}

#[derive(Default)]
pub struct Navigation {
    pub page: Page,
    pub previous: Page,
    pub panel: Panel,
    pub open: bool,
    pub pinned: bool,
    pub explicit: bool,
    fold_at: Option<f64>,
    pub tap: Option<f64>,
    pub scroll: usize,
    pub last_wheel: f64,
    pub dragging: Option<Slider>,
}
pub struct Model {
    pub prefs: Preferences,
    #[cfg(not(target_os = "linux"))]
    pub hotkey_errors: std::collections::BTreeMap<String, String>,
    #[cfg(not(target_os = "linux"))]
    pub recording: Option<String>,
    #[cfg(not(target_os = "linux"))]
    pub pending_binding: Option<(String, String)>,
    pub nav: Navigation,
    pub motion: Motion,
    pub store: Store,
    pub desk: crate::tools::Desk,
    pub plugins: Reminders,
    pub alerts: Alerts,
    pub services: Services,
    pub listening: bool,
    #[cfg(windows)]
    pub notification_available: bool,
    #[cfg(windows)]
    pub notification_status: &'static str,
    pub power: Power,
    pub song: Option<Track>,
    pub song_position: f64,
    pub lyrics: Option<crate::media_files::Lyrics>,
    pub timer: Timer,
    pub files: Vec<PathBuf>,
    pub now: f64,
    pub error: Option<String>,
    pub storage_error: Option<String>,
    next_reload: Option<f64>,
}

impl Model {
    pub fn new(ctx: Context) -> Result<Self> {
        let (store, prefs) = Store::open()?;
        let watch = PluginWatch::new(&store.plugins);
        let mut plugins = Reminders::default();
        plugins.reload(&store.plugins, &prefs, 0.)?;
        let services = Services::start(ctx, prefs.notifications, watch);
        #[cfg(windows)]
        let notification_available = crate::services::notifications_windows::Monitor::available();
        Ok(Self {
            #[cfg(windows)]
            notification_available,
            #[cfg(windows)]
            notification_status: if !notification_available {
                "请安装带通知权限的 MSIX 版，再到此处开启"
            } else if prefs.notifications {
                "正在检查 Windows 授权…"
            } else {
                "开启后仅接收新通知，最近 30 条保存在内存中"
            },
            motion: Motion::new(prefs.compact_size(false)),
            prefs,
            #[cfg(not(target_os = "linux"))]
            hotkey_errors: Default::default(),
            #[cfg(not(target_os = "linux"))]
            recording: None,
            #[cfg(not(target_os = "linux"))]
            pending_binding: None,
            desk: crate::tools::Desk::open(store.plugins.with_file_name("workbench.json"))?,
            store,
            plugins,
            services,
            nav: Navigation::default(),
            alerts: Alerts::default(),
            power: Power::default(),
            listening: false,
            song: None,
            song_position: 0.,
            lyrics: None,
            timer: Timer::default(),
            files: Vec::new(),
            now: 0.,
            error: None,
            storage_error: None,
            next_reload: None,
        })
    }
    pub fn show(&mut self, page: Page) {
        if !self.nav.open {
            self.motion.sweep = self.now;
        }
        if page != self.nav.page {
            self.nav.dragging = None;
            self.desk.editing = None;
            self.nav.previous = self.nav.page;
            self.nav.scroll = 0;
            self.motion.changed = self.now;
        }
        self.nav.page = page;
        self.nav.open = true;
        self.nav.tap = None;
        self.nav.fold_at = None;
        if page == Page::Inbox {
            self.alerts.dismiss();
        }
        self.motion.greeting = None;
        if page == Page::Inbox {
            self.alerts.read();
        }
    }
    pub fn fold(&mut self) {
        self.desk.editing = None;
        self.nav.open = false;
        self.nav.explicit = false;
        #[cfg(not(target_os = "linux"))]
        {
            self.recording = None;
        }
        self.nav.fold_at = None;
        self.nav.pinned = false;
        self.nav.tap = None;
        self.nav.dragging = None;
        if self.nav.page == Page::Settings {
            self.nav.page = self.nav.previous;
        }
    }
    pub fn greet(&mut self) {
        self.fold();
        self.motion.greeting = Some(self.now);
        self.motion.shake = self.now;
        if self.prefs.palette().new_year {
            self.motion.sweep = self.now;
        }
    }
    pub fn playing(&self) -> bool {
        self.song.as_ref().is_some_and(|t| t.playing)
    }
    pub fn relevant(&self) -> Page {
        if self.alerts.current.is_some() {
            Page::Inbox
        } else if self.playing() {
            Page::Music
        } else if self.timer.end.is_some() {
            Page::Focus
        } else {
            self.nav.page
        }
    }
    pub fn target(&self) -> Target {
        let size = if self.nav.open {
            vec2(474., 362.)
        } else if self.alerts.current.is_some() {
            vec2(344., 76.)
        } else {
            self.prefs.compact_size(self.playing())
        };
        Target {
            size,
            open: self.nav.open,
            tab: (self.nav.page as usize).min(4),
            unread: !self.prefs.presentation
                && self.alerts.unread
                && !self.nav.open
                && self.alerts.current.is_none()
                && self.motion.greeting.is_none(),
        }
    }
    pub fn fold_on_leave(&mut self, inside: bool, down: bool) {
        let n = &mut self.nav;
        if inside
            || down
            || !n.open
            || n.explicit
            || n.pinned
            || n.page == Page::Settings
            || self.desk.editing.is_some()
        {
            n.fold_at = None;
        } else if self.now >= *n.fold_at.get_or_insert(self.now + FOLD) {
            self.fold();
        }
    }
    pub fn tap(&mut self) {
        if self.nav.tap.is_some_and(|t| self.now <= t + DOUBLE_CLICK) {
            self.greet();
        } else {
            self.nav.tap = Some(self.now);
        }
    }
    fn receive(&mut self, a: Alert) {
        let silent = self.prefs.presentation && a.source == Source::App;
        self.alerts.push(a);
        if silent {
            self.alerts.remove(&Source::App);
        }
    }
    #[cfg(windows)]
    pub fn set_notifications(&mut self, enabled: bool) {
        if !self.notification_available {
            return;
        }
        self.prefs.notifications = enabled;
        self.listening = false;
        self.notification_status = if enabled {
            "请在 Windows 对话框中确认授权"
        } else {
            self.alerts.forget_apps();
            "已关闭并清空岛内应用通知"
        };
        self.services.monitor.set_enabled(enabled);
    }

    #[cfg(windows)]
    fn poll_notifications(&mut self) {
        use crate::services::notifications_windows::Update;
        while let Some(update) = self.services.monitor.try_recv() {
            if !self.prefs.notifications {
                continue;
            }
            match update {
                Update::Status(on, message) => {
                    if !on {
                        self.set_notifications(false);
                    }
                    self.listening = on;
                    self.notification_status = message;
                }
                Update::Toast(alert) if self.listening => {
                    if let Some(id) = alert.notification_id {
                        self.alerts.replace(id);
                    }
                    self.receive(alert);
                }
                Update::Toast(_) => {}
            }
        }
    }
    fn desktop_event(&mut self, event: Event) {
        match event {
            Event::Notice(a) if a.source != Source::App || self.prefs.notifications => {
                self.receive(a)
            }
            Event::Notice(_) => {}
            Event::Replace(id, a) if self.prefs.notifications => {
                self.alerts.replace(id);
                self.receive(a);
            }
            Event::Replace(_, _) => {}
            Event::Listening(on) => self.listening = on,
            Event::Power(b) => {
                if !self.prefs.battery {
                    self.power.battery = b;
                } else if let Some(a) = self.power.update(b) {
                    self.alerts.push(a);
                }
                if b.is_none_or(|p| !p.discharging || p.percent > 22) {
                    self.alerts.remove(&Source::Battery);
                }
            }
            Event::Song(t) => {
                if let Some(lyrics) = &self.lyrics
                    && t.as_ref().is_none_or(|track| !lyrics.matches(track))
                {
                    self.lyrics = None;
                }
                self.song = t;
            }
            Event::PollPlugins => self.next_reload = Some(self.now),
        }
    }
    fn reload(&mut self) {
        if let Err(e) = self
            .plugins
            .reload(&self.store.plugins, &self.prefs, self.now)
        {
            self.error = Some(e.to_string());
            return;
        }
        self.alerts.remove_if(|source| {
            matches!(source, Source::Plugin(id) if self.plugins.find(id)
                .is_none_or(|r| r.plugin.interval(&self.prefs) == 0))
        });
    }
    pub fn tick(&mut self, now: f64, hidden: bool) {
        self.now = now;
        #[cfg(windows)]
        self.poll_notifications();
        for _ in 0..64 {
            let Ok(e) = self.services.events.try_recv() else {
                break;
            };
            self.desktop_event(e);
        }
        if self.services.take_plugin_changes() {
            self.reload();
        } else if self.next_reload.is_some_and(|t| now >= t) {
            self.next_reload = Some(now + 2.);
            self.reload();
        }
        // Use the same playback instant for the displayed lyric and its next deadline.
        self.song_position = self.song.as_ref().map_or(0., Track::position);
        self.desk.tick(now, &mut self.alerts);
        if self.timer.end.is_some_and(|t| t <= now) {
            if !self.timer.resting {
                self.desk.record_focus(self.timer.minutes);
            }
            self.timer.reset();
            self.alerts.push(Alert::new(
                Source::Focus,
                "timer",
                if self.timer.resting {
                    "休息结束"
                } else {
                    "专注完成"
                },
                if self.timer.resting {
                    "回来继续专注吧。"
                } else {
                    "休息一下，让眼睛看看远处。"
                },
            ));
        }
        for plugin in self.plugins.due(now) {
            if plugin.id != "water" || self.desk.water_due() {
                self.alerts.push(Alert::reminder(plugin));
            }
        }
        if self.nav.open && self.nav.page == Page::Inbox {
            self.alerts.read();
        }
        if self.motion.greeting.is_some_and(|t| now - t >= 1.85) {
            self.motion.greeting = None;
        }
        if self.nav.tap.is_some_and(|t| now >= t + DOUBLE_CLICK) {
            self.nav.tap = None;
            if !self.nav.open {
                self.show(self.relevant());
            }
        }
        if self
            .alerts
            .advance(now, !hidden && self.motion.greeting.is_none())
        {
            self.motion.shake = now;
            self.motion.sweep = now;
        }
    }
    pub fn next_event(&self) -> f64 {
        [
            self.next_reload,
            self.nav.fold_at,
            self.nav.tap.map(|t| t + DOUBLE_CLICK),
            self.alerts.expiry(),
            self.timer.end,
            self.desk.deadline(),
            self.plugins.deadline(),
            self.motion.greeting.map(|t| t + 1.85),
        ]
        .into_iter()
        .flatten()
        .fold(f64::INFINITY, f64::min)
    }

    pub fn paint_interval(&self, active: bool, frame: f64) -> f64 {
        if active || (self.prefs.motion && self.motion.greeting.is_some()) {
            return frame;
        }
        let home = self.nav.open && self.nav.page == Page::Home;
        let wave = !self.nav.open && self.playing() && self.alerts.current.is_none();
        if self.prefs.motion && (home || wave) {
            // Slow breathing and level bars only need a divisor of the display rate.
            return frame * (1. / (30. * frame)).round().max(1.);
        }
        if self.nav.open && self.nav.page == Page::Music && self.playing() {
            return 0.2;
        }
        if wave
            && self.timer.end.is_none()
            && let (Some(song), Some(lyrics)) = (&self.song, &self.lyrics)
        {
            return self
                .clock_interval(false)
                .min(lyrics.next_change(self.song_position, song.rate));
        }
        if self.nav.open && self.nav.page == Page::Tools {
            return self.desk.interval().min(self.clock_interval(false));
        }
        self.clock_interval(home)
    }

    fn clock_interval(&self, home: bool) -> f64 {
        let period = if home { 1000 } else { 60_000 };
        let wall =
            (period - chrono::Utc::now().timestamp_millis().rem_euclid(period)) as f64 / 1000.;
        let n = &self.nav;
        if n.open && n.page == Page::Settings && n.panel == Panel::Reminders {
            return self
                .plugins
                .entries
                .iter()
                .skip(n.scroll)
                .take(3)
                .filter(|r| r.plugin.interval(&self.prefs) > 0)
                .map(|r| countdown_tick(r.deadline - self.now, 60.))
                .fold(wall, f64::min);
        }
        let compact = !n.open && self.alerts.current.is_none();
        if let Some(end) = self.timer.end
            && (compact || home || (n.open && n.page == Page::Focus))
        {
            return wall.min(countdown_tick(end - self.now, 1.));
        }
        wall
    }
    pub fn persist(&mut self) {
        self.storage_error = self
            .store
            .save(&self.prefs)
            .and_then(|_| self.desk.save())
            .err()
            .map(|e| format!("设置保存失败 {e}"));
    }
    pub fn cycle_plugin(&mut self, index: usize) {
        if let Some(id) = self.plugins.cycle(index, &mut self.prefs, self.now) {
            self.alerts.remove(&Source::Plugin(id));
        }
    }
}
