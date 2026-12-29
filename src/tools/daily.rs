use super::*;
use crate::{art::GOLD, model::clock};
use chrono::{Duration, Offset, Utc};
use chrono_tz::Tz;
use std::sync::LazyLock;

pub fn water(c: &Canvas<'_>, m: &mut Model) {
    let today = Local::now().date_naive();
    let b = &mut m.desk.book;
    let total = b.total(today);
    c.label(&format!("{total} ml"), [27., 126., 32., 219.], c.theme.text);
    c.label(
        &format!("每日目标  {} ml", b.goal),
        [28., 163., 13., 190.],
        c.theme.dim,
    );
    c.bar([28., 189., 192.], total as f32 / b.goal as f32, false);
    c.icon("drop", [384., 144., 59.], c.theme.accent);
    c.centered(
        &format!("{}%", total * 100 / u32::from(b.goal)),
        [305., 144., 23.],
        c.theme.accent,
    );
    if button(c, "撤销", [376., 68., 74.])
        && let Some(log) = b.drinks.get_mut(&today)
    {
        log.pop();
        m.desk.dirty = true;
    }
    if button(
        c,
        &format!("喝一杯   +{} ml", b.portions),
        [24., 268., 194.],
    ) {
        b.drinks.entry(today).or_default().push(b.portions);
        m.desk.dirty = true;
    }
    if button(c, "目标", [24., 225., 92.]) {
        b.goal = if b.goal >= 3500 { 1000 } else { b.goal + 250 };
        m.desk.dirty = true;
    }
    if button(c, "杯量", [126., 225., 92.]) {
        b.portions = if b.portions >= 500 {
            100
        } else {
            b.portions + 50
        };
        m.desk.dirty = true;
    }
    let hours = b.water_hours.map_or("全天提醒".to_string(), |[a, z]| {
        format!("{a:02}:00 至 {z:02}:00")
    });
    if button(c, &hours, [236., 225., 214.]) {
        b.water_hours = match b.water_hours {
            None => Some([8, 22]),
            Some([8, 22]) => Some([9, 18]),
            _ => None,
        };
        m.desk.dirty = true;
    }
    if let Some(i) = m
        .plugins
        .entries
        .iter()
        .position(|r| r.plugin.id == "water")
    {
        let minutes = m.plugins.entries[i].plugin.interval(&m.prefs);
        let label = if minutes == 0 {
            "提醒已关闭".into()
        } else {
            format!("每 {minutes} 分钟提醒")
        };
        if button(c, &label, [236., 268., 214.]) {
            m.cycle_plugin(i);
        }
    } else {
        c.centered("未安装喝水提醒", [343., 268., 13.], c.theme.dim);
    }
}

pub struct BrewTimer {
    pub end: Option<f64>,
    seconds: u32,
    paused: Option<f64>,
    round: u32,
}
impl Default for BrewTimer {
    fn default() -> Self {
        Self {
            end: None,
            seconds: 180,
            paused: None,
            round: 1,
        }
    }
}
impl BrewTimer {
    pub fn left(&self, now: f64) -> f64 {
        self.end
            .map(|t| (t - now).max(0.))
            .or(self.paused)
            .unwrap_or(self.seconds as f64)
    }
    pub fn finish(&mut self, now: f64) -> bool {
        if self.end.is_none_or(|t| now < t) {
            return false;
        }
        self.end = None;
        self.round += 1;
        true
    }
}
pub fn brew(c: &Canvas<'_>, m: &mut Model) {
    let t = &mut m.desk.brew;
    if button(c, "重新冲泡", [350., 68., 100.]) {
        *t = Default::default();
    }
    c.centered(&format!("第 {} 泡", t.round), [237., 112., 14.], GOLD);
    c.centered(&clock(t.left(m.now)), [237., 159., 46.], c.theme.text);
    c.bar(
        [92., 197., 290.],
        1. - (t.left(m.now) as f32 / t.seconds as f32),
        false,
    );
    for (i, seconds) in [15, 30, 60, 180, 300].into_iter().enumerate() {
        if button(
            c,
            &format!("{seconds} 秒"),
            [24. + i as f32 * 86., 230., 80.],
        ) {
            t.seconds = seconds;
            t.end = None;
            t.paused = None;
        }
    }
    let caption = if t.end.is_some() {
        "暂停"
    } else if t.paused.is_some() {
        "继续"
    } else {
        "开始计时"
    };
    if button(c, caption, [24., 274., 426.]) {
        let left = t.left(m.now);
        if t.end.take().is_some() {
            t.paused = Some(left);
        } else {
            t.end = Some(m.now + left);
            t.paused = None;
        }
    }
}

pub fn city(name: &str) -> Option<(String, Tz)> {
    static CITIES: LazyLock<BTreeMap<&str, Tz>> = LazyLock::new(|| {
        include_str!("../../assets/cities.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut cols = l.split('\t');
                Some((cols.next()?, cols.nth(1)?.parse().ok()?))
            })
            .collect()
    });
    let tz = CITIES
        .get(name)
        .copied()
        .or_else(|| name.parse::<Tz>().ok())?;
    Some((name.into(), tz))
}
pub fn world(c: &Canvas<'_>, m: &mut Model) {
    if button(c, "添加城市", [352., 68., 98.]) {
        editor::start(m, World, None, String::new());
        return;
    }
    let utc = Utc::now();
    let local = utc.with_timezone(&Local);
    let len = m.desk.book.cities.len();
    for (i, n) in pager(c, m, len, 4).enumerate() {
        let name = &m.desk.book.cities[n];
        let y = 117. + i as f32 * 52.;
        c.fill([24., y - 23., 426., 46.], 14, c.ink(0.065));
        if let Some((_, tz)) = city(name) {
            let t = utc.with_timezone(&tz);
            let diff = t.offset().fix().local_minus_utc() - local.offset().local_minus_utc();
            let delta = (t.date_naive() - local.date_naive()).num_days();
            let phase = match delta {
                0 => "今天",
                1 => "明天",
                -1 => "昨天",
                _ => "异日",
            };
            let day = (6..18).contains(&t.hour());
            c.icon(
                if day { "sun" } else { "moon" },
                [48., y, 20.],
                if day { GOLD } else { c.theme.accent },
            );
            c.label(name, [69., y, 15., 119.], c.theme.text);
            c.label(
                &format!("{phase}   {:+} h", diff as f32 / 3600.),
                [190., y, 13., 115.],
                c.theme.dim,
            );
            c.centered(&t.format("%H:%M").to_string(), [354., y, 23.], c.theme.text);
        } else {
            c.label("时区不可用", [69., y, 14., 230.], c.theme.dim);
        }
        if len > 1 && c.tool("close", [429., y], c.theme.dim) {
            m.desk.book.cities.remove(n);
            m.desk.dirty = true;
            return;
        }
    }
}
pub fn hours(b: &Book) -> [NaiveTime; 2] {
    b.work_hours
        .unwrap_or_else(|| [9, 18].map(|h| NaiveTime::from_hms_opt(h, 0, 0).unwrap()))
}
pub fn shift(c: &Canvas<'_>, m: &mut Model) {
    if button(c, "调整时段", [350., 68., 100.]) {
        editor::start(m, Shift, None, String::new());
    }
    let [a, z] = hours(&m.desk.book);
    let now = Local::now().time();
    let (caption, left) = if now < a {
        ("距离上班", a - now)
    } else if now < z {
        ("距离下班", z - now)
    } else {
        ("今天辛苦了", Duration::zero())
    };
    c.centered(caption, [237., 122., 16.], c.theme.accent);
    c.centered(
        &format!(
            "{:02}:{:02}:{:02}",
            left.num_hours(),
            left.num_minutes() % 60,
            left.num_seconds() % 60
        ),
        [237., 175., 43.],
        c.theme.text,
    );
    c.bar(
        [58., 231., 358.],
        (now - a).num_seconds() as f32 / (z - a).num_seconds().max(1) as f32,
        false,
    );
    for (t, x) in [(a, 62.), (z, 412.)] {
        c.centered(&t.format("%H:%M").to_string(), [x, 257., 13.], c.theme.dim);
    }
}
pub fn options(s: &str) -> impl Iterator<Item = &str> {
    s.split([',', '，', '\n', '、'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}
pub fn picker(c: &Canvas<'_>, m: &mut Model) {
    if button(c, "编辑选项", [350., 68., 100.]) {
        editor::start(m, Picker, None, String::new());
    }
    let choices: Vec<_> = options(&m.desk.book.choices).collect();
    c.centered(
        &format!("共 {} 个选项", choices.len()),
        [237., 122., 14.],
        c.theme.dim,
    );
    let label = if m.desk.choice.is_empty() {
        "今天选什么？"
    } else {
        &m.desk.choice
    };
    c.centered(
        &label.chars().take(14).collect::<String>(),
        [237., 178., 26.],
        c.theme.text,
    );
    if button(c, "抽一个", [85., 250., 304.]) && !choices.is_empty() {
        m.desk.choice =
            choices[Utc::now().timestamp_subsec_nanos() as usize % choices.len()].to_owned();
    }
}
pub fn focus(c: &Canvas<'_>, m: &mut Model) {
    if button(c, "去专注", [350., 68., 100.]) {
        m.show(Page::Focus);
    }
    let day = Local::now().date_naive();
    let log = &m.desk.book.focus;
    let week: Vec<_> = (0..7)
        .rev()
        .map(|i| day - Duration::days(i))
        .map(|d| (d, log.get(&d).copied().unwrap_or(0)))
        .collect();
    let peak = week.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1);
    let total: u32 = week.iter().map(|(_, n)| *n).sum();
    c.label(
        &format!("近七天完成   {total} 分钟"),
        [27., 111., 17., 286.],
        c.theme.text,
    );
    for (i, (d, n)) in week.into_iter().enumerate() {
        let x = 56. + 60. * i as f32;
        let h = 96. * n as f32 / peak as f32 + 3.;
        c.fill(
            [x - 12., 249. - h, 24., h],
            8,
            c.theme
                .accent
                .gamma_multiply(if d == day { 1. } else { 0.6 }),
        );
        c.centered(&n.to_string(), [x, 235. - h, 12.], c.theme.text);
        c.centered(&d.format("%m/%d").to_string(), [x, 272., 12.], c.theme.dim);
    }
}
