use crate::{
    alerts::{Alert, Source},
    preferences::PluginWatch,
};
#[cfg(target_os = "linux")]
use dbus::{
    MessageType,
    arg::{PropMap, prop_cast},
    blocking::{Connection, stdintf::org_freedesktop_dbus::Properties},
};
use eframe::egui::Context;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
const WAIT: Duration = Duration::from_millis(750);
#[cfg(target_os = "linux")]
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
#[cfg(target_os = "linux")]
const MEDIA_PATH: &str = "/org/mpris/MediaPlayer2";
#[cfg(target_os = "linux")]
const POWER_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";

#[cfg(windows)]
#[path = "services/windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "services/macos.rs"]
mod native;
#[cfg(windows)]
pub mod notifications_windows;
#[cfg(not(target_os = "linux"))]
use native::watch_music;

#[cfg(not(target_os = "linux"))]
fn watch_power(out: Events) -> anyhow::Result<()> {
    let mut last = None;
    loop {
        let battery = native::battery();
        if last != battery {
            last = battery;
            out.send(Event::Power(battery));
        }
        thread::sleep(Duration::from_secs(60));
    }
}

pub enum Event {
    Notice(Alert),
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Replace(u32, Alert),
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Listening(bool),
    Power(Option<Battery>),
    Song(Option<Track>),
    PollPlugins,
}
#[derive(Clone)]
struct Events {
    tx: SyncSender<Event>,
    ctx: Context,
}
impl Events {
    fn send(&self, e: Event) {
        if self.tx.send(e).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

pub struct Services {
    pub events: Receiver<Event>,
    #[cfg(target_os = "linux")]
    pub monitor: mpsc::Sender<bool>,
    #[cfg(windows)]
    pub monitor: notifications_windows::Monitor,
    plugins_changed: Arc<AtomicBool>,
    media: SyncSender<MediaRequest>,
}

impl Services {
    pub fn take_plugin_changes(&self) -> bool {
        self.plugins_changed.swap(false, Ordering::Relaxed)
    }
    #[cfg(target_os = "macos")]
    pub fn connect_music(&self) {
        let _ = self.media.try_send(MediaRequest::Connect);
    }
    pub fn control(&self, cmd: Control) {
        if let Err(e) = self.media.try_send(MediaRequest::Control(cmd)) {
            eprintln!("媒体控制失败 {e}");
        }
    }
    pub fn start(ctx: Context, listen: bool, plugins: anyhow::Result<PluginWatch>) -> Self {
        let (tx, events) = mpsc::sync_channel(64);
        let out = Events { tx, ctx };

        let (media, commands) = mpsc::sync_channel(8);
        let reminders = out.clone();
        let plugins_changed = Arc::new(AtomicBool::new(false));
        let dirty = plugins_changed.clone();
        thread::spawn(move || {
            let request = || {
                if !dirty.swap(true, Ordering::Relaxed) {
                    reminders
                        .ctx
                        .request_repaint_after(Duration::from_millis(20));
                }
            };
            if let Err(e) = plugins.and_then(|watch| watch.listen(request)) {
                eprintln!("无法监听插件目录，改用定时检查 {e}");
                reminders.send(Event::PollPlugins);
            }
        });
        #[cfg(target_os = "linux")]
        let monitor = {
            let (monitor, enabled) = mpsc::channel();
            let notifications = out.clone();
            thread::spawn(move || watch_notifications(notifications, enabled, listen));
            monitor
        };
        #[cfg(windows)]
        let monitor = notifications_windows::Monitor::new(
            out.ctx.clone(),
            listen && notifications_windows::Monitor::available(),
        );
        #[cfg(target_os = "macos")]
        let _ = listen;
        let power = out.clone();
        thread::spawn(move || {
            if let Err(e) = watch_power(power) {
                eprintln!("电池状态不可用 {e}")
            }
        });
        let updates = media.clone();
        thread::spawn(move || {
            if let Err(e) = watch_music(out, commands, updates) {
                eprintln!("媒体服务不可用 {e}")
            }
        });
        Self {
            events,
            plugins_changed,
            #[cfg(any(target_os = "linux", windows))]
            monitor,
            media,
        }
    }
}

fn clean(s: &str) -> String {
    s.chars()
        .take(320)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(target_os = "linux")]
fn subscribe() -> Result<Connection, dbus::Error> {
    let c = Connection::new_session()?;
    let bus = c.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", WAIT);
    let rules = vec![
        "type='method_return',sender='org.freedesktop.Notifications'",
        "type='method_call',interface='org.freedesktop.Notifications',member='Notify',path='/org/freedesktop/Notifications'",
    ];
    let (): () = bus.method_call(
        "org.freedesktop.DBus.Monitoring",
        "BecomeMonitor",
        (rules, 0u32),
    )?;
    Ok(c)
}

#[cfg(target_os = "linux")]
fn notification(msg: &dbus::Message) -> Option<Pending> {
    if msg.msg_type() != MessageType::MethodCall
        || &*msg.member()? != "Notify"
        || &*msg.interface()? != "org.freedesktop.Notifications"
    {
        return None;
    }
    let (app, replaces, _, title, body) = msg.read5::<&str, u32, &str, &str, &str>().ok()?;
    let heading = if title.is_empty() {
        clean(app)
    } else {
        clean(title)
    };
    let detail = if app.is_empty() || body.is_empty() || title.is_empty() {
        clean(if body.is_empty() { app } else { body })
    } else {
        format!("{} · {}", clean(app), clean(body))
    };
    Some(Pending {
        sender: msg.sender()?.to_string(),
        serial: msg.get_serial()?,
        expires: Instant::now() + Duration::from_millis(300),
        replaces,
        alert: Alert::new(Source::App, "chat", &heading, &detail),
    })
}

#[cfg(target_os = "linux")]
struct Pending {
    sender: String,
    serial: u32,
    expires: Instant,
    replaces: u32,
    alert: Alert,
}
#[cfg(target_os = "linux")]
impl Pending {
    fn finish(mut self, out: &Events, id: Option<u32>) {
        self.alert.notification_id = id.or_else(|| (self.replaces != 0).then_some(self.replaces));
        out.send(if self.replaces == 0 {
            Event::Notice(self.alert)
        } else {
            Event::Replace(self.replaces, self.alert)
        });
    }
    fn reply(&self, msg: &dbus::Message) -> bool {
        msg.msg_type() == MessageType::MethodReturn
            && msg.get_reply_serial() == Some(self.serial)
            && msg.destination().is_some_and(|dest| *dest == self.sender)
    }
}

#[cfg(target_os = "linux")]
fn listen(out: &Events, commands: &Receiver<bool>) -> Result<(), dbus::Error> {
    // A monitor must never reply to observed calls. Keep it on a dedicated connection.
    let conn = subscribe()?;
    out.send(Event::Listening(true));
    let mut pending = std::collections::VecDeque::<Pending>::new();
    loop {
        if let Ok(false) | Err(mpsc::TryRecvError::Disconnected) = commands.try_recv() {
            return Ok(());
        }
        let timeout = pending.front().map_or(Duration::from_millis(450), |a| {
            a.expires.saturating_duration_since(Instant::now())
        });
        if let Some(msg) = conn.channel().blocking_pop_message(timeout)? {
            if let Some(a) = notification(&msg) {
                pending.push_back(a);
            } else if let Some(i) = pending.iter().position(|a| a.reply(&msg)) {
                pending
                    .remove(i)
                    .unwrap()
                    .finish(out, msg.read1::<u32>().ok());
            }
        }
        while pending
            .front()
            .is_some_and(|a| a.expires <= Instant::now() || pending.len() > 32)
        {
            pending.pop_front().unwrap().finish(out, None);
        }
    }
}

#[cfg(target_os = "linux")]
fn watch_notifications(out: Events, commands: Receiver<bool>, mut enabled: bool) {
    loop {
        if enabled {
            if let Err(e) = listen(&out, &commands) {
                eprintln!("系统通知监听不可用 {e}");
            }
            out.send(Event::Listening(false));
        }
        match commands.recv() {
            Ok(on) => enabled = on,
            Err(_) => break,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub discharging: bool,
}
#[cfg(target_os = "linux")]
impl Battery {
    fn read(p: &PropMap) -> Option<Self> {
        if !*prop_cast::<bool>(p, "IsPresent")? || prop_cast::<u32>(p, "Type") != Some(&2) {
            return None;
        }
        let n = *prop_cast::<f64>(p, "Percentage")?;
        if !(0.0..=100.0).contains(&n) {
            return None;
        }
        Some(Self {
            percent: n.ceil() as u8,
            discharging: prop_cast::<u32>(p, "State") == Some(&2),
        })
    }
}

#[derive(Default)]
pub struct Power {
    pub battery: Option<Battery>,
    warned: u8,
}
impl Power {
    pub fn idle(battery: Option<Battery>) -> Self {
        Self { battery, warned: 0 }
    }
    pub fn update(&mut self, b: Option<Battery>) -> Option<Alert> {
        self.battery = b;
        let Some(b) = b.filter(|b| b.discharging && b.percent <= 22) else {
            self.warned = 0;
            return None;
        };
        let level = match b.percent {
            0..=10 => 2,
            11..=20 => 1,
            _ => 0,
        };
        if level <= self.warned {
            return None;
        }
        self.warned = level;
        Some(Alert::new(
            Source::Battery,
            "battery",
            &format!("电量剩余 {}%", b.percent),
            if level == 2 {
                "请尽快接上电源，记得保存工作。"
            } else {
                "电量偏低，记得接上电源。"
            },
        ))
    }
}
#[cfg(target_os = "linux")]
fn watch_power(out: Events) -> Result<(), dbus::Error> {
    let conn = Connection::new_system()?;
    conn.add_match_no_cb(&format!("type='signal',sender='org.freedesktop.UPower',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='{POWER_PATH}'"))?;
    let proxy = conn.with_proxy("org.freedesktop.UPower", POWER_PATH, WAIT);
    let mut previous = None;
    loop {
        let battery = proxy
            .get_all("org.freedesktop.UPower.Device")
            .ok()
            .and_then(|p| Battery::read(&p));
        if battery != previous {
            out.send(Event::Power(battery));
            previous = battery;
        }
        conn.process(Duration::from_secs(60))?;
    }
}

#[derive(Clone)]
pub struct Track {
    pub bus: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub length: f64,
    base: f64,
    pub rate: f64,
    at: Instant,
}
impl Track {
    pub fn position(&self) -> f64 {
        let dt = if self.playing {
            self.at.elapsed().as_secs_f64() * self.rate
        } else {
            0.
        };
        (self.base + dt).max(0.)
    }
    #[cfg(target_os = "linux")]
    fn read(conn: &Connection, bus: String) -> Option<Self> {
        let p = conn
            .with_proxy(bus.as_str(), MEDIA_PATH, WAIT)
            .get_all(PLAYER)
            .ok()?;
        let meta = prop_cast::<PropMap>(&p, "Metadata")?;
        let title = clean(prop_cast::<String>(meta, "xesam:title")?);
        let artist = prop_cast::<Vec<String>>(meta, "xesam:artist")
            .map(|a| clean(&a.join(" / ")))
            .unwrap_or_default();
        let playing = prop_cast::<String>(&p, "PlaybackStatus").is_some_and(|s| s == "Playing");
        let length = prop_cast::<i64>(meta, "mpris:length").copied().unwrap_or(0) as f64 / 1e6;
        let base = prop_cast::<i64>(&p, "Position").copied().unwrap_or(0) as f64 / 1e6;
        let rate = prop_cast::<f64>(&p, "Rate").copied().unwrap_or(1.);
        Some(Self {
            bus,
            title,
            artist,
            playing,
            length,
            base,
            rate,
            at: Instant::now(),
        })
    }
}
pub enum Command {
    Previous,
    PlayPause,
    Next,
    Seek(i64),
}
pub struct Control {
    pub bus: String,
    pub command: Command,
}
#[cfg(target_os = "linux")]
impl Control {
    fn execute(self, c: &Connection) -> Result<(), dbus::Error> {
        let proxy = c.with_proxy(self.bus, MEDIA_PATH, WAIT);
        let method = match self.command {
            Command::Previous => "Previous",
            Command::PlayPause => "PlayPause",
            Command::Next => "Next",
            Command::Seek(offset) => return proxy.method_call(PLAYER, "Seek", (offset,)),
        };
        proxy.method_call(PLAYER, method, ())
    }
}

#[cfg(target_os = "linux")]
fn current(c: &Connection) -> Result<Option<Track>, dbus::Error> {
    let proxy = c.with_proxy("org.freedesktop.DBus", "/org/freedesktop/DBus", WAIT);
    let (names,): (Vec<String>,) = proxy.method_call("org.freedesktop.DBus", "ListNames", ())?;
    let mut paused = None;
    for bus in names
        .into_iter()
        .filter(|n| n.starts_with("org.mpris.MediaPlayer2."))
    {
        if let Some(track) = Track::read(c, bus) {
            if track.playing {
                return Ok(Some(track));
            }
            paused = Some(track);
        }
    }
    Ok(paused)
}
enum MediaRequest {
    Control(Control),
    #[cfg(not(target_os = "macos"))]
    Changed,
    #[cfg(target_os = "linux")]
    Poll,
    #[cfg(target_os = "macos")]
    Connect,
}

#[cfg(target_os = "linux")]
fn affects_track(signal: &dbus::Message) -> bool {
    if signal.msg_type() != MessageType::Signal {
        return false;
    }
    if !signal
        .member()
        .is_some_and(|member| &*member == "PropertiesChanged")
    {
        return true;
    }
    let Ok((_, changed, invalidated)) = signal.read3::<&str, PropMap, Vec<String>>() else {
        return true;
    };
    changed.keys().chain(&invalidated).any(|k| {
        matches!(
            k.as_str(),
            "Metadata" | "PlaybackStatus" | "Rate" | "Position"
        )
    })
}

#[cfg(target_os = "linux")]
fn media_signals(
    updates: &SyncSender<MediaRequest>,
    pending: &AtomicBool,
) -> Result<(), dbus::Error> {
    let bus = Connection::new_session()?;
    bus.add_match_no_cb("type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'")?;
    bus.add_match_no_cb(&format!("type='signal',path='{MEDIA_PATH}',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',arg0='{PLAYER}'"))?;
    bus.add_match_no_cb(&format!(
        "type='signal',path='{MEDIA_PATH}',interface='{PLAYER}',member='Seeked'"
    ))?;
    // Close the race between startup enumeration and the last AddMatch.
    // Each refresh reads the latest player state. Reserve the queue for user controls.
    let refresh =
        || pending.swap(true, Ordering::Relaxed) || updates.send(MediaRequest::Changed).is_ok();
    if !refresh() {
        return Ok(());
    }
    loop {
        let Some(signal) = bus
            .channel()
            .blocking_pop_message(Duration::from_secs(60))?
        else {
            continue;
        };
        if affects_track(&signal) && !refresh() {
            return Ok(());
        }
    }
}

fn same_track(old: Option<&Track>, new: Option<&Track>) -> bool {
    match (old, new) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.bus == b.bus
                && a.title == b.title
                && a.artist == b.artist
                && a.playing == b.playing
                && a.rate == b.rate
                && a.length == b.length
                && (a.position() - b.position()).abs() < 0.25
        }
        _ => false,
    }
}

#[cfg(target_os = "linux")]
fn watch_music(
    out: Events,
    commands: Receiver<MediaRequest>,
    updates: SyncSender<MediaRequest>,
) -> Result<(), dbus::Error> {
    let c = Connection::new_session()?;
    let pending = Arc::new(AtomicBool::new(false));
    let queued = pending.clone();
    thread::spawn(move || {
        if let Err(e) = media_signals(&updates, &queued) {
            eprintln!("无法监听播放器事件，改用定时检查 {e}");
            let _ = updates.send(MediaRequest::Poll);
        }
    });
    let mut previous = None;
    let mut reconcile = Duration::from_secs(30);
    loop {
        let song = current(&c)?;
        if !same_track(previous.as_ref(), song.as_ref()) {
            previous = song.clone();
            out.send(Event::Song(song));
        }
        match commands.recv_timeout(reconcile) {
            Ok(MediaRequest::Control(command)) => {
                if let Err(e) = command.execute(&c) {
                    out.send(Event::Notice(Alert::new(
                        Source::System,
                        "music",
                        "播放器未响应",
                        &clean(&e.to_string()),
                    )));
                }
            }
            Ok(MediaRequest::Poll) => reconcile = Duration::from_secs(2),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(MediaRequest::Changed) => pending.store(false, Ordering::Relaxed),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
#[cfg(windows)]
pub(crate) use native::with_runtime;
