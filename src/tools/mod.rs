mod agenda;
mod board;
mod clipboard;
mod daily;
mod editor;
mod linux;
mod lunar;
mod meeting;
mod planner;
mod weather;

use crate::{
    alerts::{Alert, Alerts, Source},
    art::Canvas,
    model::{Model, Page},
};
use agenda::Entry;
use anyhow::Result;
use chrono::{Datelike, Local, NaiveDate, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum Kind {
    Today,
    Calendar,
    Tasks,
    Notes,
    Days,
    Habits,
    Water,
    Brew,
    World,
    Clips,
    Weather,
    Metrics,
    Devices,
    Audio,
    Shift,
    Picker,
    Alarm,
    FocusLog,
}

struct Plugin {
    kind: Kind,
    title: &'static str,
    icon: &'static str,
    hint: &'static str,
    render: fn(&Canvas<'_>, &mut Model),
}
use Kind::*;
#[cfg(not(target_os = "linux"))]
pub fn targets() -> impl Iterator<Item = (Kind, &'static str)> {
    PLUGINS.iter().map(|p| (p.kind, p.title))
}
const PLUGINS: &[Plugin] = &[
    Plugin {
        kind: Today,
        title: "今日一览",
        icon: "sun",
        hint: "工作台",
        render: planner::today,
    },
    Plugin {
        kind: Calendar,
        title: "日历日程",
        icon: "calendar",
        hint: "农历与节气",
        render: planner::calendar,
    },
    Plugin {
        kind: Tasks,
        title: "待办清单",
        icon: "tasks",
        hint: "计划与提醒",
        render: planner::list,
    },
    Plugin {
        kind: Notes,
        title: "便签本",
        icon: "note",
        hint: "随手记",
        render: planner::list,
    },
    Plugin {
        kind: Days,
        title: "我的日子",
        icon: "heart",
        hint: "纪念与倒数",
        render: planner::list,
    },
    Plugin {
        kind: Habits,
        title: "习惯打卡",
        icon: "check",
        hint: "每天一点点",
        render: planner::list,
    },
    Plugin {
        kind: Water,
        title: "喝水记录",
        icon: "drop",
        hint: "今日饮水",
        render: daily::water,
    },
    Plugin {
        kind: Brew,
        title: "冲泡计时",
        icon: "tea",
        hint: "茶与咖啡",
        render: daily::brew,
    },
    Plugin {
        kind: World,
        title: "世界时钟",
        icon: "globe",
        hint: "城市时差",
        render: daily::world,
    },
    Plugin {
        kind: Clips,
        title: "剪贴板",
        icon: "clip",
        hint: "最近复制",
        render: clipboard::show,
    },
    Plugin {
        kind: Weather,
        title: "天气预报",
        icon: "cloud",
        hint: "未来七天",
        render: weather::show,
    },
    Plugin {
        kind: Metrics,
        title: "系统监控",
        icon: "pulse",
        hint: "负载与网速",
        render: linux::metrics,
    },
    Plugin {
        kind: Devices,
        title: "蓝牙设备",
        icon: "bt",
        hint: "连接与电量",
        render: linux::devices,
    },
    Plugin {
        kind: Audio,
        title: "音量控制",
        icon: "volume",
        hint: "系统输出",
        render: linux::audio,
    },
    Plugin {
        kind: Shift,
        title: "下班倒计时",
        icon: "case",
        hint: "工作进度",
        render: daily::shift,
    },
    Plugin {
        kind: Picker,
        title: "帮我选",
        icon: "dice",
        hint: "随机抽取",
        render: daily::picker,
    },
    Plugin {
        kind: Alarm,
        title: "定时提醒",
        icon: "bell",
        hint: "单次或重复",
        render: planner::list,
    },
    Plugin {
        kind: FocusLog,
        title: "专注统计",
        icon: "timer",
        hint: "最近七天",
        render: daily::focus,
    },
];

impl Kind {
    fn plugin(self) -> &'static Plugin {
        &PLUGINS[self as usize]
    }
    pub fn title(self) -> &'static str {
        self.plugin().title
    }
    pub fn icon(self) -> &'static str {
        self.plugin().icon
    }
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Book {
    disabled: BTreeSet<Kind>,
    order: Vec<Kind>,
    entries: Vec<Entry>,
    notes: Vec<String>,
    cities: Vec<String>,
    drinks: BTreeMap<NaiveDate, Vec<u16>>,
    goal: u16,
    portions: u16,
    work_hours: Option<[NaiveTime; 2]>,
    focus: BTreeMap<NaiveDate, u32>,
    choices: String,
    record_clips: bool,
    weather: Option<weather::Forecast>,
    water_hours: Option<[u32; 2]>,
}
impl Book {
    fn normalize(&mut self) {
        if self.goal == 0 {
            self.goal = 2000;
        }
        if self.portions == 0 {
            self.portions = 250;
        }
        let mut known = BTreeSet::new();
        self.order.retain(|k| known.insert(*k));
        self.order.extend(
            PLUGINS
                .iter()
                .map(|p| p.kind)
                .filter(|k| !known.contains(k)),
        );
        if self.cities.is_empty() {
            self.cities = ["北京", "东京", "伦敦", "纽约"].map(str::to_owned).into();
        }
        if self.choices.is_empty() {
            self.choices = "米饭，面条，饺子，火锅，沙拉，寿司".into();
        }
    }
    fn enabled(&self, k: Kind) -> bool {
        !self.disabled.contains(&k)
    }
    fn total(&self, day: NaiveDate) -> u32 {
        self.drinks
            .get(&day)
            .into_iter()
            .flatten()
            .map(|n| u32::from(*n))
            .sum()
    }
}

pub struct Desk {
    book: Book,
    path: PathBuf,
    dirty: bool,
    pub selected: Option<Kind>,
    pub editing: Option<editor::Draft>,
    managing: bool,
    group: usize,
    day: NaiveDate,
    last_minute: i64,
    marked: Option<(NaiveDate, u32)>,
    rows: planner::RowIndex,
    counts: Option<(NaiveDate, [usize; PLUGINS.len()])>,
    pub brew: daily::BrewTimer,
    pub clips: clipboard::History,
    choice: String,
    system: linux::System,
    forecast: linux::Job<weather::Forecast>,
    weather_at: f64,
    status: Option<String>,
    status_until: Option<f64>,
}
impl Desk {
    pub fn open(path: PathBuf) -> Result<Self> {
        let mut book: Book = if path.try_exists()? {
            serde_json::from_slice(&fs::read(&path)?)?
        } else {
            Book::default()
        };
        book.normalize();
        Ok(Self {
            book,
            path,
            dirty: false,
            selected: None,
            editing: None,
            managing: false,
            group: 0,
            day: Local::now().date_naive(),
            marked: None,
            rows: Default::default(),
            counts: None,
            last_minute: i64::MIN,
            brew: Default::default(),
            clips: Default::default(),
            choice: String::new(),
            system: Default::default(),
            forecast: Default::default(),
            weather_at: 0.,
            status: None,
            status_until: None,
        })
    }
    fn markers(&mut self, first: NaiveDate) -> u32 {
        if !self.dirty
            && let Some((month, marks)) = self.marked
            && first == month
        {
            return marks;
        }
        let mut marks = 0;
        for e in &self.book.entries {
            if !matches!(e.kind, Calendar | Tasks | Days) || !self.enabled(e.kind) {
                continue;
            }
            if e.repeat == agenda::Repeat::Once && e.span == 0 {
                if e.date.with_day(1) == Some(first) {
                    marks |= 1 << e.date.day();
                }
            } else {
                for n in 1..=31 {
                    if first.with_day(n).is_some_and(|d| e.occurs(d)) {
                        marks |= 1 << n;
                    }
                }
            }
        }
        self.marked = Some((first, marks));
        marks
    }
    pub fn save(&mut self) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        self.marked = None;
        self.rows.key = None;
        self.counts = None;
        let tmp = self.path.with_extension("tmp");
        let bytes = serde_json::to_vec(&self.book)?;
        let mut opts = fs::OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.create(true).truncate(true).write(true).open(&tmp)?;
        f.write_all(&bytes)?;
        drop(f);
        fs::rename(tmp, &self.path)?;
        self.dirty = false;
        Ok(())
    }
    pub fn enabled(&self, k: Kind) -> bool {
        self.book.enabled(k)
    }
    pub fn disable_clips(&mut self, e: anyhow::Error) {
        self.book.record_clips = false;
        self.status = Some(format!("剪贴板不可用 {e}"));
        self.dirty = true;
    }
    pub fn recording(&self) -> bool {
        self.enabled(Clips) && self.book.record_clips
    }
    pub fn water_due(&self) -> bool {
        let hour = Local::now().hour();
        self.book
            .water_hours
            .is_none_or(|[a, b]| (a..b).contains(&hour))
    }
    pub fn record_focus(&mut self, minutes: u32) {
        if self.enabled(FocusLog) {
            *self
                .book
                .focus
                .entry(Local::now().date_naive())
                .or_default() += minutes;
            self.dirty = true;
        }
    }
    pub fn tick(&mut self, now: f64, alerts: &mut Alerts) {
        if self.status_until.is_some_and(|t| t <= now) {
            self.status = None;
            self.status_until = None;
        }
        if let Some(report) = self.forecast.take()
            && self.enabled(Weather)
        {
            self.book.weather = Some(report);
            self.dirty = true;
            self.weather_at = now + 900.;
        }
        if self.brew.finish(now) {
            alerts.push(Alert::new(
                Source::Agenda(Brew),
                "tea",
                "冲泡完成",
                "时间刚好，可以出汤啦。",
            ));
        }
        let utc = chrono::Utc::now();
        let minute = utc.timestamp().div_euclid(60);
        if self.last_minute == minute {
            return;
        }
        self.last_minute = minute;
        let wall = utc.with_timezone(&Local).naive_local();
        for entry in &mut self.book.entries {
            if !self.book.disabled.contains(&entry.kind)
                && let Some(a) = entry.reminder(wall)
            {
                alerts.push(a);
                self.dirty = true;
            }
        }
    }
    pub fn import(&mut self, path: &std::path::Path) {
        match agenda::import(path, &mut self.book.entries) {
            Ok(summary) => {
                self.dirty = true;
                self.status = Some(summary);
                self.last_minute = i64::MIN;
            }
            Err(e) => self.status = Some(format!("导入失败 · {e}")),
        }
    }
    pub fn deadline(&self) -> Option<f64> {
        [self.brew.end, self.status_until]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }
    pub fn interval(&self) -> f64 {
        match self.selected {
            Some(Metrics | Shift) => 1.,
            Some(Brew) | None if self.brew.end.is_some() => 1.,
            Some(Devices | Audio) => 5.,
            _ => 60.,
        }
    }
    pub fn select(&mut self, k: Option<Kind>) {
        self.selected = k;
        self.status_until = None;
        self.status = None;
        self.managing = false;
        self.day = Local::now().date_naive();
        self.system.refresh_at = 0.;
    }
    pub fn turn(&mut self, step: isize) {
        let count = self
            .book
            .order
            .iter()
            .filter(|k| self.managing || self.enabled(**k))
            .count();
        let groups = count.div_ceil(9).max(1);
        self.group = (self.group as isize + step).rem_euclid(groups as isize) as usize;
    }
}
pub fn open(m: &mut Model, k: Option<Kind>) {
    m.show(Page::Tools);
    m.desk.select(k.filter(|k| m.desk.enabled(*k)));
    m.nav.scroll = 0;
    m.motion.changed = m.now;
}
pub fn body(c: &Canvas<'_>, m: &mut Model) -> bool {
    if m.desk.status.is_some() && c.click && c.hover([24., 263., 426., 34.]) {
        m.desk.status = None;
        return true;
    }
    if m.desk.editing.is_some() {
        editor::show(c, m);
    } else if let Some(k) = m.desk.selected {
        if c.tool("back", [37., 68.], c.theme.dim) {
            open(m, None);
            return true;
        }
        c.icon(k.icon(), [67., 68., 18.], c.theme.accent);
        c.label(k.title(), [83., 68., 16., 130.], c.theme.text);
        (k.plugin().render)(c, m);
    } else {
        board::show(c, m);
    }
    if let Some(s) = &m.desk.status {
        let b = [24., 263., 426., 34.];
        c.fill(b, 16, eframe::egui::Color32::from_rgb(32, 44, 65));
        c.label(s, [38., 280., 13., 370.], crate::art::WHITE);
        c.icon("close", [428., 280., 15.], crate::art::WHITE);
        m.desk.status_until.get_or_insert(m.now + 2.5);
    } else {
        m.desk.status_until = None;
    }
    c.click
}
pub fn button(c: &Canvas<'_>, label: &str, [x, y, w]: [f32; 3]) -> bool {
    let b = [x, y - 15., w, 30.];
    c.fill(b, 15, c.ink(0.094));
    c.centered(label, [x + w * 0.5, y, 13.], c.theme.accent);
    c.hit(b)
}
fn pager(c: &Canvas<'_>, m: &mut Model, len: usize, rows: usize) -> std::ops::Range<usize> {
    let last = len.saturating_sub(rows);
    let pos = &mut m.nav.scroll;
    *pos = (*pos).min(last);
    if last > 0 {
        if c.tool("back", [267., 68.], c.theme.dim) {
            *pos = pos.saturating_sub(rows);
        }
        if c.tool("arrow", [305., 68.], c.theme.dim) {
            *pos = (*pos + rows).min(last);
        }
    }
    *pos..len.min(*pos + rows)
}
fn empty(c: &Canvas<'_>, k: Kind, message: &str) {
    c.icon(k.icon(), [237., 164., 35.], c.theme.accent);
    c.centered(message, [237., 212., 14.], c.theme.dim);
}
fn copy(c: &Canvas<'_>, text: &str) {
    c.paint.ctx().copy_text(text.to_owned());
}

pub fn new_task(m: &mut Model, title: String) {
    open(m, Some(Tasks));
    editor::start(m, Tasks, None, title);
}
