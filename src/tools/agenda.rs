use super::{Kind, meeting};
use crate::alerts::{Alert, Source};
use anyhow::{Context, Result, ensure};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use ical::property::Property;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Default, Copy, Clone, Serialize, Deserialize, PartialEq)]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    Weekly,
    Weekdays,
}
impl Repeat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "单次",
            Self::Daily => "每天",
            Self::Weekly => "每周",
            Self::Weekdays => "周一至五",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Once => Self::Daily,
            Self::Daily => Self::Weekly,
            Self::Weekly => Self::Weekdays,
            Self::Weekdays => Self::Once,
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub kind: Kind,
    pub title: String,
    pub date: NaiveDate,
    pub time: Option<NaiveTime>,
    pub repeat: Repeat,
    pub done: Option<NaiveDate>,
    alerted: Option<NaiveDate>,
    pub join: Option<String>,
    pub(super) span: u32,
}

impl Entry {
    pub fn new(kind: Kind, title: String, date: NaiveDate) -> Self {
        let join = meeting::find(&title);
        Self {
            kind,
            title,
            date,
            time: None,
            repeat: Repeat::Once,
            done: None,
            alerted: None,
            join,
            span: 0,
        }
    }
    pub fn revise(&mut self, mut edited: Entry) {
        if (self.date, self.time, self.repeat) == (edited.date, edited.time, edited.repeat) {
            edited.done = self.done;
            edited.alerted = self.alerted;
        }
        if edited.join.is_none() && meeting::find(&self.title).is_none() {
            edited.join = self.join.take();
        }
        edited.span = self.span;
        *self = edited;
    }
    pub fn occurs(&self, day: NaiveDate) -> bool {
        let diff = (day - self.date).num_days();
        diff >= 0
            && match self.repeat {
                Repeat::Once => diff <= i64::from(self.span),
                Repeat::Daily => true,
                Repeat::Weekly => diff % 7 == 0,
                Repeat::Weekdays => day.weekday().num_days_from_monday() < 5,
            }
    }
    pub fn finished(&self, day: NaiveDate) -> bool {
        if self.repeat == Repeat::Once {
            self.done.is_some()
        } else {
            self.done == Some(day)
        }
    }
    pub fn toggle(&mut self, day: NaiveDate) {
        self.done = (!self.finished(day)).then_some(day);
    }
    pub fn when(&self) -> String {
        let t = self
            .time
            .map(|t| t.format("%H:%M").to_string())
            .unwrap_or_else(|| "全天".into());
        format!(
            "{}   {t}   {}",
            self.date.format("%m/%d"),
            self.repeat.label()
        )
    }
    pub fn reminder(&mut self, now: NaiveDateTime) -> Option<Alert> {
        let clock = self.time?;
        // A five-minute lead can fall on the day before the meeting.
        let day = if self.kind == Kind::Calendar
            && now.time() > clock
            && clock < NaiveTime::from_hms_opt(0, 5, 0)?
            && now.time() >= NaiveTime::from_hms_opt(23, 55, 0)?
        {
            now.date().succ_opt()?
        } else {
            now.date()
        };
        let at = day.and_time(clock);
        let start = if self.kind == Kind::Calendar {
            at - Duration::minutes(5)
        } else {
            at
        };
        if self.alerted == Some(day)
            || self.finished(day)
            || !self.occurs(day)
            || (self.repeat == Repeat::Once && day != self.date)
            || now < start
            || now >= at + Duration::minutes(1)
        {
            return None;
        }
        self.alerted = Some(day);
        Some(Alert::new(
            Source::Agenda(self.kind),
            self.kind.icon(),
            &format!("{} · {}", self.kind.title(), at.format("%H:%M")),
            &self.title,
        ))
    }
}

fn local_date(prop: &Property) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let raw = prop.value.as_deref()?;
    if raw.len() == 8 {
        return Some((NaiveDate::parse_from_str(raw, "%Y%m%d").ok()?, None));
    }
    let stamp = NaiveDateTime::parse_from_str(raw.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let zone = prop
        .params
        .as_ref()
        .and_then(|pairs| pairs.iter().find(|(k, _)| k == "TZID"))
        .and_then(|(_, v)| v.first());
    let local = if raw.ends_with('Z') {
        stamp.and_utc().with_timezone(&Local).naive_local()
    } else if let Some(name) = zone {
        name.parse::<chrono_tz::Tz>()
            .ok()?
            .from_local_datetime(&stamp)
            .earliest()?
            .with_timezone(&Local)
            .naive_local()
    } else {
        stamp
    };
    Some((local.date(), Some(local.time())))
}

fn parse_event(properties: &[Property]) -> Option<Entry> {
    let field = |name: &str| properties.iter().find(|p| p.name == name);
    let text = |name: &str| field(name)?.value.as_deref();
    if text("STATUS") == Some("CANCELLED")
        || field("EXDATE").is_some()
        || field("RECURRENCE-ID").is_some()
    {
        return None;
    }
    let start = field("DTSTART")?;
    let (date, time) = local_date(start)?;
    let title = text("SUMMARY")?
        .trim()
        .replace("\\,", ",")
        .replace("\\n", " ");
    if title.is_empty() || title.len() > 2048 {
        return None;
    }
    let mut entry = Entry::new(Kind::Calendar, title, date);
    entry.time = time;
    // Do not silently turn a bounded or exception-based recurrence into an endless reminder.
    entry.repeat = match text("RRULE") {
        None => Repeat::Once,
        Some("FREQ=DAILY") => Repeat::Daily,
        Some("FREQ=WEEKLY") => Repeat::Weekly,
        Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR") => Repeat::Weekdays,
        _ => return None,
    };
    // A fixed local time cannot represent recurring remote DST transitions.
    if entry.repeat != Repeat::Once
        && (start.value.as_deref()?.ends_with('Z')
            || start.params.iter().flatten().any(|(k, _)| k == "TZID"))
    {
        return None;
    }
    if let Some(end_prop) = field("DTEND") {
        let (end, clock) = local_date(end_prop)?;
        if (end, clock) < (date, time) {
            return None;
        }
        let exclusive = clock.is_none_or(|t| t == NaiveTime::MIN);
        entry.span = ((end - date).num_days() - i64::from(exclusive)).max(0) as u32;
    }
    entry.join = [
        "CONFERENCE",
        "X-GOOGLE-CONFERENCE",
        "URL",
        "LOCATION",
        "DESCRIPTION",
        "X-ALT-DESC",
        "SUMMARY",
    ]
    .iter()
    .filter_map(|name| text(name))
    .find_map(|s| meeting::find(&s.replace("\\;", ";")));
    if entry.repeat != Repeat::Once && entry.span > 0 {
        return None;
    }
    Some(entry)
}

pub fn import(path: &Path, entries: &mut Vec<Entry>) -> Result<String> {
    use std::io::Read;
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut opts,
        rustix::fs::OFlags::NONBLOCK.bits() as i32,
    );
    let f = opts.read(true).open(path)?;
    let meta = f.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 2_097_152,
        "请选择 2 MB 以内的日历文件"
    );
    let mut keys: std::collections::HashSet<_> = entries
        .iter()
        .filter(|e| e.kind == Kind::Calendar)
        .map(|e| (e.date, e.time, e.title.clone()))
        .collect();
    let mut added = Vec::new();
    let mut skipped = 0;
    for calendar in ical::IcalParser::new(std::io::BufReader::new(f.take(2_097_153))) {
        for event in calendar.context("无法解析日历")?.events {
            let Some(entry) = parse_event(&event.properties) else {
                skipped += 1;
                continue;
            };
            if !keys.insert((entry.date, entry.time, entry.title.clone())) {
                skipped += 1;
                continue;
            }
            ensure!(entries.len() + added.len() < 3000, "日程数量超过上限");
            added.push(entry);
        }
    }
    ensure!(!added.is_empty() || skipped > 0, "文件里没有日程");
    let count = added.len();
    entries.extend(added);
    Ok(format!(
        "导入 {count} 条，跳过 {skipped} 条重复或不支持的日程"
    ))
}
