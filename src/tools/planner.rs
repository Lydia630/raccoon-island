use super::*;
use crate::art::{CORAL, GOLD};
use crate::pages::open_path;
use chrono::{Datelike, Months};
use std::path::Path;

#[derive(Default)]
pub(super) struct RowIndex {
    pub(super) key: Option<(Kind, NaiveDate)>,
    indices: Vec<usize>,
}
impl Desk {
    // A failed or deferred save may leave indices pointing to deleted entries.
    fn index_rows(&mut self, kind: Kind) -> usize {
        let key = (kind, self.day);
        if !self.dirty && self.rows.key == Some(key) {
            return self.rows.indices.len();
        }
        let rows = &mut self.rows.indices;
        rows.clear();
        for (i, entry) in self.book.entries.iter().enumerate() {
            let include = if kind == Calendar {
                matches!(entry.kind, Calendar | Days | Tasks)
                    && self.book.enabled(entry.kind)
                    && entry.occurs(self.day)
            } else {
                entry.kind == kind
            };
            if include {
                rows.push(i);
            }
        }
        if kind == Calendar {
            rows.sort_by_key(|&i| self.book.entries[i].time);
        }
        self.rows.key = Some(key);
        rows.len()
    }

    pub(super) fn pending_count(&mut self, kind: Kind, day: NaiveDate) -> usize {
        if !self.dirty
            && let Some((date, counts)) = &self.counts
            && *date == day
        {
            return counts[kind as usize];
        }
        let mut counts = [0; PLUGINS.len()];
        for e in &self.book.entries {
            if matches!(e.kind, Tasks | Habits | Alarm) && !e.finished(day) && e.occurs(day) {
                counts[e.kind as usize] += 1;
            }
        }
        self.counts = Some((day, counts));
        counts[kind as usize]
    }
}

pub fn today(c: &Canvas<'_>, m: &mut Model) {
    let now = Local::now();
    let d = now.date_naive();
    let pending = m.desk.pending_count(Tasks, d);
    let b = &m.desk.book;
    let next = b
        .entries
        .iter()
        .filter(|e| e.kind == Calendar && e.occurs(d) && !e.finished(d))
        .filter(|e| e.time.is_none_or(|t| t >= now.time()))
        .min_by_key(|e| e.time);
    let cards = [
        (
            Calendar,
            next.map(|e| e.title.clone())
                .unwrap_or_else(|| "暂无安排".into()),
        ),
        (Tasks, format!("待完成 {pending} 项")),
        (Water, format!("{} ml", b.total(d))),
        (Clips, format!("{} 条文字", m.desk.clips.len())),
    ];
    for (i, (k, caption)) in cards.iter().enumerate() {
        let x = 24. + (i % 2) as f32 * 216.;
        let y = 94. + (i / 2) as f32 * 70.;
        let area = [x, y, 210., 64.];
        c.fill(area, 15, c.ink(0.069));
        c.icon(k.icon(), [x + 21., y + 20., 17.], c.theme.accent);
        c.label(k.title(), [x + 37., y + 20., 13., 142.], c.theme.dim);
        c.label(
            if b.enabled(*k) { caption } else { "已停用" },
            [x + 15., y + 44., 15., 178.],
            c.theme.text,
        );
        if b.enabled(*k) && c.hit(area) {
            open(m, Some(*k));
            return;
        }
    }
    if button(
        c,
        &format!("消息  {}", m.alerts.history.len()),
        [24., 264., 210.],
    ) {
        m.show(Page::Inbox);
    }
    if button(c, &format!("置物架  {}", m.files.len()), [240., 264., 210.]) {
        m.show(Page::Shelf);
    }
}

fn month(c: &Canvas<'_>, desk: &mut Desk) {
    let today = Local::now().date_naive();
    let d = desk.day;
    c.label(
        &d.format("%Y 年 %m 月").to_string(),
        [26., 105., 14., 123.],
        c.theme.text,
    );
    if c.tool("back", [166., 105.], c.theme.dim) {
        desk.day = d.checked_sub_months(Months::new(1)).unwrap_or(d);
    }
    if c.tool("arrow", [208., 105.], c.theme.dim) {
        desk.day = d.checked_add_months(Months::new(1)).unwrap_or(d);
    }
    let first = d.with_day(1).unwrap();
    let offset = first.weekday().num_days_from_monday();
    let marked = desk.markers(first);
    for (i, day) in ["一", "二", "三", "四", "五", "六", "日"]
        .iter()
        .enumerate()
    {
        c.centered(day, [37. + i as f32 * 29., 135., 12.], c.theme.dim);
    }
    for n in 1..=31 {
        let Some(date) = d.with_day(n) else {
            break;
        };
        let cell = n - 1 + offset;
        let x = 37. + (cell % 7) as f32 * 29.;
        let y = 158. + (cell / 7) as f32 * 24.;
        let area = [x - 13., y - 11., 26., 23.];
        if date == d {
            c.fill(area, 10, c.theme.accent.gamma_multiply(0.24));
        }
        if marked & (1 << n) != 0 {
            c.paint.circle_filled(c.pt([x, y + 9.]), 1.65, GOLD);
        }
        c.centered(
            &n.to_string(),
            [x, y, 13.],
            if date == today {
                c.theme.accent
            } else {
                c.theme.text
            },
        );
        if c.hit(area) {
            desk.day = date;
        }
    }
}
pub fn calendar(c: &Canvas<'_>, m: &mut Model) {
    if button(c, "今天", [322., 68., 57.]) {
        m.desk.day = Local::now().date_naive();
    }
    if button(c, "新建", [386., 68., 64.]) {
        editor::start(m, Calendar, None, String::new());
        return;
    }
    let old = m.desk.day;
    month(c, &mut m.desk);
    if old != m.desk.day {
        m.nav.scroll = 0;
    }
    let day = m.desk.day;
    c.fill([239., 96., 1., 189.], 0, c.ink(0.1));
    let lunar = lunar::for_date(day)
        .map(|d| format!("{}  {}", d.label, d.solar_term.unwrap_or("")))
        .unwrap_or_default();
    c.label(
        &format!("{}  {lunar}", day.format("%m/%d")),
        [255., 105., 13., 195.],
        c.theme.accent,
    );
    let len = m.desk.index_rows(Calendar);
    if len == 0 {
        c.centered("这天还没有安排", [350., 180., 14.], c.theme.dim);
        c.centered("可从置物架导入 .ics", [350., 210., 12.], c.theme.dim);
    }
    for (j, n) in pager(c, m, len, 3).enumerate() {
        let i = m.desk.rows.indices[n];
        let e = &m.desk.book.entries[i];
        let y = 149. + j as f32 * 53.;
        c.label(&e.title, [255., y - 7., 13., 154.], c.theme.text);
        let t = e
            .time
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_else(|| "全天".into());
        c.label(
            &format!("{t} · {}", e.kind.title()),
            [255., y + 12., 11., 127.],
            c.theme.dim,
        );
        if let Some(link) = e.join.as_deref().filter(|s| meeting::service(s).is_some()) {
            c.label("入会", [386., y + 12., 12., 34.], c.theme.accent);
            if c.hit([379., y + 1., 40., 25.]) {
                open_path(Path::new(link));
                return;
            }
        }
        if c.tool("close", [435., y], c.theme.dim) {
            m.desk.book.entries.remove(i);
            m.desk.dirty = true;
            return;
        }
        if c.hit([251., y - 20., 162., 20.]) {
            editor::start(m, e.kind, Some(i), String::new());
            return;
        }
    }
}

fn note(c: &Canvas<'_>, m: &mut Model, i: usize, y: f32) {
    let b = &mut m.desk.book;
    c.label(
        &b.notes[i].replace('\n', "  "),
        [40., y, 14., 283.],
        c.theme.text,
    );
    if c.tool("pin", [342., y], c.theme.dim) {
        let s = b.notes.remove(i);
        b.notes.insert(0, s);
        m.desk.dirty = true;
    } else if c.tool("clip", [386., y], c.theme.accent) {
        copy(c, &b.notes[i]);
        m.desk.status = Some("已复制便签".into());
    } else if c.tool("close", [430., y], c.theme.dim) {
        b.notes.remove(i);
        m.desk.dirty = true;
    } else if c.hit([26., y - 20., 296., 40.]) {
        editor::start(m, Notes, Some(i), String::new());
    }
}

fn entry(c: &Canvas<'_>, m: &mut Model, i: usize, y: f32) {
    let e = &mut m.desk.book.entries[i];
    let day = Local::now().date_naive();
    let done = e.finished(day);
    let k = e.kind;
    if k == Days {
        let days = (e.date - day).num_days();
        let caption = match days {
            0 => "就是今天".into(),
            1.. => format!("还有 {days} 天"),
            _ => format!("已过 {} 天", -days),
        };
        c.label(&caption, [291., y, 15., 114.], c.theme.accent);
    } else {
        c.paint.circle_stroke(
            c.pt([48., y]),
            10.,
            (1.4, if done { c.theme.accent } else { c.theme.dim }),
        );
        if done {
            c.icon("check", [48., y, 15.], c.theme.accent);
        }
        if c.hit([29., y - 19., 38., 38.]) {
            e.toggle(day);
            m.desk.dirty = true;
            return;
        }
    }
    let x = if k == Days { 41. } else { 73. };
    c.label(
        &e.title,
        [x, y - 9., 14., if k == Days { 225. } else { 300. }],
        if done { c.theme.dim } else { c.theme.text },
    );
    let overdue = e.date < day && !done && e.repeat == agenda::Repeat::Once && k != Days;
    let subtitle = if done { "已完成".into() } else { e.when() };
    c.label(
        &subtitle,
        [x, y + 10., 12., 220.],
        if overdue { CORAL } else { c.theme.dim },
    );
    if c.tool("close", [430., y], c.theme.dim) {
        m.desk.book.entries.remove(i);
        m.desk.dirty = true;
    } else if c.hit([x, y - 21., 403. - x, 42.]) {
        editor::start(m, k, Some(i), String::new());
    }
}
pub fn list(c: &Canvas<'_>, m: &mut Model) {
    let k = m.desk.selected.unwrap();
    if button(c, "＋ 新建", [354., 68., 96.]) {
        editor::start(m, k, None, String::new());
        return;
    }
    let len = if k == Notes {
        m.desk.book.notes.len()
    } else {
        m.desk.index_rows(k)
    };
    if len == 0 {
        empty(c, k, "点右上角新建第一条记录");
    }
    let count = m.desk.book.entries.len() + m.desk.book.notes.len();
    for (j, n) in pager(c, m, len, 4).enumerate() {
        let y = 117. + j as f32 * 52.;
        c.fill([24., y - 23., 426., 46.], 14, c.ink(0.064));
        if k == Notes {
            note(c, m, n, y);
        } else {
            entry(c, m, m.desk.rows.indices[n], y);
        }
        if count != m.desk.book.entries.len() + m.desk.book.notes.len() {
            return;
        }
    }
}
