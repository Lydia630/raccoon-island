use anyhow::{Context, Result, ensure};
use eframe::egui::{Vec2, vec2};
#[cfg(target_os = "linux")]
use rustix::fs::inotify::{self, ReadFlags, WatchFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};
#[cfg(target_os = "linux")]
use std::{mem::MaybeUninit, os::fd::OwnedFd};

#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Skin {
    Black,
    #[default]
    Glass,
    Cream,
    Aurora,
    NewYear,
}

#[derive(Default, Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Spectrum {
    #[default]
    Bars,
    Wave,
    Mirror,
    Dots,
}

// Fractions of the space left after laying out the island, not X11 root pixels.
// Presets follow the primary display. Dragging binds the position to a monitor.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Position {
    pub display: String,
    pub x: f32,
    pub y: f32,
}

impl Position {
    pub fn preset(x: f32, y: f32) -> Self {
        Self {
            display: String::new(),
            x,
            y,
        }
    }

    pub fn fraction(&self) -> Vec2 {
        vec2(self.x.clamp(0., 1.), self.y.clamp(0., 1.))
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub tray: bool,
    pub hotkeys: BTreeMap<String, String>,
    pub width: u16,
    pub locked: bool,
    pub vertical: bool,
    pub horizontal_position: Position,
    pub vertical_position: Position,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transparency: Option<u8>,
    pub skin: Skin,
    pub notch: bool,
    pub motion: bool,
    // Older Windows builds saved the Linux default without offering consent.
    #[cfg_attr(windows, serde(rename = "windows_notifications"))]
    pub notifications: bool,
    pub private: bool,
    pub battery: bool,
    pub presentation: bool,
    pub oled: bool,
    pub spectrum: Spectrum,
    pub skin_override: Option<[[u8; 3]; 3]>,
    pub intervals: BTreeMap<String, u16>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            tray: false,
            hotkeys: BTreeMap::new(),
            width: 196,
            locked: true,
            vertical: false,
            horizontal_position: Position::preset(0.5, 0.),
            vertical_position: Position::preset(1., 0.5),
            transparency: None,
            skin: Skin::Glass,
            notch: false,
            motion: true,
            notifications: cfg!(target_os = "linux"),
            private: false,
            battery: true,
            presentation: false,
            oled: false,
            spectrum: Spectrum::default(),
            skin_override: None,
            intervals: BTreeMap::new(),
        }
    }
}

#[cfg(all(windows, test))]
#[test]
fn windows_notifications_require_separate_opt_in() {
    let legacy: Preferences = serde_json::from_str(r#"{"notifications":true}"#).unwrap();
    assert!(!legacy.notifications);
    let opted_in = Preferences {
        notifications: true,
        ..legacy
    };
    let saved = serde_json::to_string(&opted_in).unwrap();
    assert!(
        serde_json::from_str::<Preferences>(&saved)
            .unwrap()
            .notifications
    );
}

impl Preferences {
    pub fn position(&self) -> &Position {
        if self.vertical {
            &self.vertical_position
        } else {
            &self.horizontal_position
        }
    }

    pub fn set_position(&mut self, position: Position) {
        if self.vertical {
            self.vertical_position = position;
        } else {
            self.horizontal_position = position;
        }
    }

    pub fn offset(&self, area: Vec2, size: Vec2) -> Vec2 {
        let position = self.position();
        let fraction = position.fraction();
        let offset = (area - size) * fraction;
        if position.display.is_empty() && !self.notch {
            offset + (Vec2::splat(0.5) - fraction) * 48.
        } else {
            offset
        }
    }

    pub fn compact_size(&self, playing: bool) -> Vec2 {
        let length = self.width.max(if playing { 242 } else { 164 }) as f32;
        if self.vertical {
            vec2(48., length)
        } else {
            vec2(length, 48.)
        }
    }
}

pub struct Store {
    pub plugins: PathBuf,
    path: PathBuf,
    saved: Preferences,
}

impl Store {
    pub fn open() -> Result<(Self, Preferences)> {
        #[cfg(windows)]
        let base = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .context("找不到 LocalAppData")?;
        #[cfg(target_os = "macos")]
        let base = PathBuf::from(env::var_os("HOME").context("找不到用户目录")?)
            .join("Library/Application Support");
        #[cfg(target_os = "linux")]
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|s| PathBuf::from(s).join(".config")))
            .context("找不到配置目录")?;
        let folder = base.join("raccoon-island");
        let plugins = folder.join("plugins");
        let path = folder.join("settings.json");
        if !plugins.try_exists()? {
            fs::create_dir_all(&plugins)?;
            fs::write(
                plugins.join("water.json"),
                include_bytes!("../plugins/water.json"),
            )?;
            fs::write(
                plugins.join("stand.json"),
                include_bytes!("../plugins/stand.json"),
            )?;
        }
        let mut saved: Preferences = if path.try_exists()? {
            serde_json::from_slice(&fs::read(&path)?)?
        } else {
            Preferences::default()
        };
        saved.width = saved.width.clamp(164, 322);
        saved.transparency = saved.transparency.map(|v| v.min(100));
        let prefs = saved.clone();
        Ok((
            Self {
                plugins,
                path,
                saved,
            },
            prefs,
        ))
    }
    pub fn save(&mut self, prefs: &Preferences) -> Result<()> {
        if self.saved != *prefs {
            let tmp = self.path.with_extension("tmp");
            fs::write(&tmp, serde_json::to_vec_pretty(prefs)?)?;
            fs::rename(tmp, &self.path)?;
            self.saved = prefs.clone();
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
pub struct PluginWatch(PathBuf);
#[cfg(not(target_os = "linux"))]
impl PluginWatch {
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self(path.into()))
    }
    pub fn listen(self, mut changed: impl FnMut()) -> Result<()> {
        use notify::{RecursiveMode, Watcher};
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.as_ref().map_or(true, |e| {
                    !e.kind.is_access()
                        && e.paths
                            .iter()
                            .any(|p| p.extension().is_some_and(|s| s == "json"))
                }) {
                    let _ = tx.try_send(());
                }
            })?;
        watcher.watch(&self.0, RecursiveMode::NonRecursive)?;
        while rx.recv().is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(80));
            changed();
        }
        Ok(())
    }
}
#[cfg(target_os = "linux")]
pub struct PluginWatch(OwnedFd);

#[cfg(target_os = "linux")]
impl PluginWatch {
    pub fn new(folder: &Path) -> Result<Self> {
        let fd = inotify::init(inotify::CreateFlags::CLOEXEC)?;
        let changes = WatchFlags::CLOSE_WRITE
            | WatchFlags::MOVED_TO
            | WatchFlags::MOVED_FROM
            | WatchFlags::DELETE
            | WatchFlags::MOVE_SELF
            | WatchFlags::DELETE_SELF
            | WatchFlags::ATTRIB;
        inotify::add_watch(&fd, folder, changes)?;
        Ok(Self(fd))
    }

    pub fn listen(self, mut changed: impl FnMut()) -> Result<()> {
        let mut buf = [MaybeUninit::uninit(); 32768];
        let mut reader = inotify::Reader::new(self.0, &mut buf);
        let mut dirty = false;
        loop {
            let event = reader.next()?;
            let lost = ReadFlags::IGNORED | ReadFlags::MOVE_SELF | ReadFlags::DELETE_SELF;
            ensure!(!event.events().intersects(lost), "插件目录已移动或删除");
            // Atomic saves can rename a temporary file onto a plugin. On queue
            // overflow the kernel provides no name, so rescan unconditionally.
            dirty |= event.events().contains(ReadFlags::QUEUE_OVERFLOW)
                || event
                    .file_name()
                    .is_some_and(|name| name.to_bytes().ends_with(b".json"));
            if reader.is_buffer_empty() {
                if std::mem::take(&mut dirty) {
                    changed();
                }
                // Leave successive editor writes in the kernel queue so inotify
                // can merge them. Only this directory's worker waits.
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
        }
    }
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub title: String,
    pub message: String,
    pub minutes: Vec<u16>,
    #[serde(default)]
    enabled_by_default: bool,
    #[serde(default)]
    pub icon: String,
}

impl Plugin {
    fn read(path: &Path) -> Result<Self> {
        ensure!(
            path.symlink_metadata()?.file_type().is_file() && path.metadata()?.len() <= 16384,
            "提醒文件应为 16 KiB 以内的普通文件"
        );
        let mut plugin: Plugin = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(
            !plugin.id.is_empty()
                && plugin.id.len() <= 64
                && plugin
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "无效插件标识"
        );
        ensure!(
            !plugin.title.trim().is_empty() && !plugin.name.trim().is_empty(),
            "提醒需要名称和标题"
        );
        ensure!(
            !plugin.minutes.is_empty() && plugin.minutes.iter().all(|m| (1..=1440).contains(m)),
            "提醒间隔应为 1–1440 分钟"
        );
        let mut seen = std::collections::BTreeSet::new();
        plugin.minutes.retain(|n| seen.insert(*n));
        Ok(plugin)
    }
    pub fn interval(&self, prefs: &Preferences) -> u16 {
        prefs
            .intervals
            .get(&self.id)
            .copied()
            .filter(|n| *n == 0 || self.minutes.contains(n))
            .unwrap_or(if self.enabled_by_default {
                self.minutes[0]
            } else {
                0
            })
    }
    pub fn next_interval(&self, prefs: &Preferences) -> u16 {
        let current = self.interval(prefs);
        if current == 0 {
            return self.minutes[0];
        }
        let next = self.minutes.iter().position(|m| *m == current).unwrap() + 1;
        self.minutes.get(next).copied().unwrap_or(0)
    }
}

pub struct Reminder {
    pub plugin: Plugin,
    period: u16,
    pub deadline: f64,
}

#[derive(Default)]
pub struct Reminders {
    pub entries: Vec<Reminder>,
    next: Option<f64>,
    pub errors: Vec<String>,
}

impl Reminders {
    pub fn reload(&mut self, folder: &Path, prefs: &Preferences, now: f64) -> Result<()> {
        let mut available = BTreeMap::new();
        let mut errors = Vec::new();
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if !path.extension().is_some_and(|x| x == "json") {
                continue;
            }
            match Plugin::read(&path) {
                Ok(plugin) if !available.contains_key(&plugin.id) => {
                    available.insert(plugin.id.clone(), plugin);
                }
                Ok(plugin) => errors.push(format!("重复的提醒 ID {}", plugin.id)),
                Err(e) => errors.push(format!("{} {e}", path.display())),
            }
        }
        if self.errors != errors {
            for err in &errors {
                eprintln!("{err}");
            }
        }
        self.errors = errors;
        // BTreeMap keeps both generations ordered by id.
        self.entries = available
            .into_values()
            .map(|plugin| {
                let period = plugin.interval(prefs);
                let old = self.find(&plugin.id).filter(|r| r.period == period);
                let deadline = old.map_or(now + period as f64 * 60., |r| r.deadline);
                Reminder {
                    plugin,
                    period,
                    deadline,
                }
            })
            .collect();
        self.update_deadline();
        Ok(())
    }
    pub fn find(&self, id: &str) -> Option<&Reminder> {
        let i = self
            .entries
            .binary_search_by(|r| r.plugin.id.as_str().cmp(id))
            .ok()?;
        Some(&self.entries[i])
    }
    pub fn cycle(&mut self, index: usize, prefs: &mut Preferences, now: f64) -> Option<String> {
        let r = &mut self.entries[index];
        r.period = r.plugin.next_interval(prefs);
        prefs.intervals.insert(r.plugin.id.clone(), r.period);
        r.deadline = now + f64::from(r.period) * 60.;
        let disabled = (r.period == 0).then(|| r.plugin.id.clone());
        self.update_deadline();
        disabled
    }
    pub fn deadline(&self) -> Option<f64> {
        self.next
    }
    fn update_deadline(&mut self) {
        self.next = self
            .entries
            .iter()
            .filter(|r| r.period != 0)
            .map(|r| r.deadline)
            .reduce(f64::min);
    }
    pub fn due(&mut self, now: f64) -> Vec<&Plugin> {
        if self.next.is_none_or(|deadline| now < deadline) {
            return Vec::new();
        }
        let mut due = Vec::new();
        self.next = None;
        for reminder in &mut self.entries {
            if reminder.period == 0 {
                continue;
            }
            if reminder.deadline <= now {
                reminder.deadline = now + f64::from(reminder.period) * 60.;
                due.push(&reminder.plugin);
            }
            self.next = Some(self.next.unwrap_or(f64::INFINITY).min(reminder.deadline));
        }
        due
    }
}
