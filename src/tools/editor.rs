use super::*;
use agenda::Repeat;
use anyhow::{Context, ensure};
use eframe::egui::{Area, FontId, Id, Key, Order, TextEdit};

pub struct Draft {
    kind: Kind,
    index: Option<usize>,
    text: String,
    day: String,
    time: String,
    repeat: Repeat,
    initial: bool,
    error: String,
}

pub fn start(m: &mut Model, k: Kind, index: Option<usize>, text: String) {
    let now = Local::now();
    let day = if k == Calendar {
        m.desk.day
    } else {
        now.date_naive()
    };
    let mut d = Draft {
        kind: k,
        index,
        text,
        day: day.to_string(),
        time: String::new(),
        repeat: Repeat::Once,
        initial: true,
        error: String::new(),
    };
    match k {
        Calendar | Alarm => {
            let next = now + chrono::Duration::minutes(15);
            if day == now.date_naive() {
                d.day = next.date_naive().to_string();
            }
            d.time = next.format("%H:%M").to_string()
        }
        Habits => d.repeat = Repeat::Daily,
        Shift => {
            d.text = daily::hours(&m.desk.book)
                .map(|t| t.format("%H:%M").to_string())
                .join(" ")
        }
        Picker => d.text = m.desk.book.choices.clone(),
        _ => {}
    }
    if let Some(i) = index {
        if k == Notes {
            d.text = m.desk.book.notes[i].clone();
        } else {
            let e = &m.desk.book.entries[i];
            d.text = e.title.clone();
            d.day = e.date.to_string();
            d.repeat = e.repeat;
            d.time = e
                .time
                .map(|t| t.format("%H:%M").to_string())
                .unwrap_or_default();
        }
    }
    m.desk.status = None;
    m.desk.editing = Some(d);
}

fn parse_time(s: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").context("时间请用 24 小时制，例如 09:30")
}

impl Draft {
    fn hint(&self) -> &'static str {
        match self.kind {
            Notes => "写点什么…",
            World => "输入城市名或时区，例如 伦敦、Asia/Tokyo",
            Weather => "城市名将发送给 Open-Meteo，例如 上海",
            Picker => "用中文或英文逗号分隔选项",
            Shift => "上班和下班时间，例如 09:00 18:00",
            Calendar => "日程名称，可粘贴会议链接",
            _ => "输入名称",
        }
    }
    fn commit(&self, desk: &mut Desk, ctx: &eframe::egui::Context) -> Result<()> {
        let b = &mut desk.book;
        let text = self.text.trim();
        ensure!(!text.is_empty(), "请先填写内容");
        match self.kind {
            Notes => {
                if let Some(i) = self.index {
                    b.notes[i] = text.into();
                } else {
                    b.notes.insert(0, text.into());
                }
            }
            World => {
                let city =
                    daily::city(text).context("未找到城市，请输入完整的中文城市名或 IANA 时区")?;
                ensure!(!b.cities.contains(&city.0), "这座城市已在列表中");
                b.cities.insert(0, city.0);
            }
            Weather => {
                ensure!(text.chars().count() <= 60, "城市名称过长");
                weather::request(desk, ctx, text.to_owned())?;
                return Ok(());
            }
            Shift => {
                let mut times = text.split_whitespace();
                let a = parse_time(times.next().unwrap_or_default())?;
                let z = parse_time(times.next().unwrap_or_default())?;
                ensure!(
                    a < z && times.next().is_none(),
                    "请填写同一天的上班与下班时间"
                );
                b.work_hours = Some([a, z]);
            }
            Picker => {
                ensure!(daily::options(text).count() >= 2, "请至少填两个选项");
                b.choices = text.to_owned();
                desk.choice.clear();
            }
            _ => {
                let day = self
                    .day
                    .trim()
                    .parse::<NaiveDate>()
                    .context("日期格式为 2026-12-31")?;
                let mut e = Entry::new(self.kind, text.into(), day);
                e.repeat = self.repeat;
                if !self.time.trim().is_empty() {
                    e.time = Some(parse_time(&self.time)?);
                }
                if self.kind == Alarm {
                    let at = day.and_time(e.time.context("请填写提醒时间")?);
                    ensure!(
                        self.repeat != Repeat::Once || at > Local::now().naive_local(),
                        "请设置未来的提醒时间"
                    );
                }
                if let Some(i) = self.index {
                    b.entries[i].revise(e);
                } else {
                    b.entries.insert(0, e);
                }
                desk.day = day;
                desk.last_minute = i64::MIN;
            }
        }
        desk.dirty = true;
        Ok(())
    }
}
fn field(c: &Canvas<'_>, s: &mut String, [x, y, w, h]: [f32; 4], focus: bool) {
    let ctx = c.paint.ctx();
    c.fill([x, y, w, h], 12, c.ink(0.09));
    let multiline = h > 55.;
    let id = Id::new(("draft", x as u32, y as u32));
    Area::new(id)
        .movable(false)
        .fade_in(false)
        .order(Order::Foreground)
        .fixed_pos(c.pt([x + 10., y + 8.]))
        .show(ctx, |ui| {
            let edit = if multiline {
                TextEdit::multiline(s).desired_rows(4)
            } else {
                TextEdit::singleline(s)
            };
            let edit = edit
                .id(id.with("edit"))
                .text_color(c.theme.text)
                .font(FontId::proportional(15.))
                .frame(false)
                .desired_width(w - 20.)
                .char_limit(1024);
            let response = if multiline {
                eframe::egui::ScrollArea::vertical()
                    .max_height(h - 15.)
                    .max_width(w - 20.)
                    .show(ui, |ui| ui.add(edit))
                    .inner
            } else {
                ui.add(edit)
            };
            if focus {
                response.request_focus();
            }
        });
}
fn schedule(c: &Canvas<'_>, d: &mut Draft) {
    c.label("日期", [26., 175., 12., 120.], c.theme.dim);
    field(c, &mut d.day, [24., 189., 156., 37.], false);
    if d.kind == Days {
        return;
    }
    c.label(
        if d.kind == Alarm {
            "时间"
        } else {
            "时间 · 可留空"
        },
        [195., 175., 12., 130.],
        c.theme.dim,
    );
    field(c, &mut d.time, [193., 189., 126., 37.], false);
    c.label("重复", [337., 175., 12., 100.], c.theme.dim);
    if button(c, d.repeat.label(), [334., 207., 116.]) {
        d.repeat = d.repeat.next();
    }
}
pub fn show(c: &Canvas<'_>, m: &mut Model) {
    let mut d = m.desk.editing.take().unwrap();
    c.label(d.kind.title(), [25., 66., 18., 180.], c.theme.text);
    c.label(d.hint(), [26., 94., 13., 421.], c.theme.dim);
    if d.initial {
        for (x, y) in [(24u32, 111u32), (24, 189), (193, 189)] {
            TextEdit::store_state(
                c.paint.ctx(),
                Id::new(("draft", x, y)).with("edit"),
                Default::default(),
            );
        }
    }
    let multi = matches!(d.kind, Notes | Picker);
    c.centered(
        if multi {
            "Ctrl + Enter 保存    ·    Esc 取消"
        } else {
            "Enter 保存    ·    Esc 取消"
        },
        [237., 325., 12.],
        c.theme.dim,
    );
    field(
        c,
        &mut d.text,
        [24., 111., 426., if multi { 112. } else { 38. }],
        d.initial,
    );
    d.initial = false;
    if matches!(d.kind, Calendar | Tasks | Habits | Days | Alarm) {
        schedule(c, &mut d);
    }
    let ctx = c.paint.ctx();
    let cancel = button(c, "取消", [254., 271., 87.]) || ctx.input(|i| i.key_pressed(Key::Escape));
    let save = button(c, "保存", [352., 271., 98.])
        || ctx.input(|i| i.key_pressed(Key::Enter) && (!multi || i.modifiers.command));
    if cancel {
        return;
    }
    if save {
        match d.commit(&mut m.desk, ctx) {
            Ok(()) => {
                m.nav.scroll = 0;
                return;
            }
            Err(e) => d.error = e.to_string(),
        }
    }
    c.label(&d.error, [25., 268., 12., 224.], crate::art::CORAL);
    m.desk.editing = Some(d);
}
