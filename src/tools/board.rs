use super::*;
use crate::art::{CORAL, GOLD, ICE};
use eframe::egui::Color32;

fn subtitle(k: Kind, m: &mut Model, day: NaiveDate) -> String {
    let b = &m.desk.book;
    match k {
        Today => format!("{} 条消息", m.alerts.history.len()),
        Calendar => lunar::for_date(day)
            .map(|d| d.solar_term.map(str::to_owned).unwrap_or(d.label))
            .unwrap_or_default(),
        Tasks | Habits | Alarm => {
            let n = m.desk.pending_count(k, day);
            format!("今日 {n} 项")
        }
        Notes => format!("{} 条记录", b.notes.len()),
        Water => format!("{} / {} ml", b.total(day), b.goal),
        World => format!("{} 座城市", b.cities.len()),
        Clips if !b.record_clips => "未开启记录".into(),
        Clips => format!("{} 条文字", m.desk.clips.len()),
        Brew if m.desk.brew.end.is_some() => crate::model::clock(m.desk.brew.left(m.now)),
        FocusLog => format!("今日 {} 分钟", b.focus.get(&day).copied().unwrap_or(0)),
        _ => k.plugin().hint.into(),
    }
}

fn toggle(m: &mut Model, k: Kind) {
    let desk = &mut m.desk;
    if !desk.book.disabled.remove(&k) {
        desk.book.disabled.insert(k);
        if k == Brew {
            desk.brew = Default::default();
        }
        if k == Clips {
            desk.clips.clear();
            desk.book.record_clips = false;
        }
        m.alerts.remove(&Source::Agenda(k));
    }
    desk.dirty = true;
    desk.last_minute = i64::MIN;
}
fn manage(c: &Canvas<'_>, m: &mut Model, k: Kind, [x, y]: [f32; 2]) {
    let enabled = m.desk.enabled(k);
    let label = if enabled { "已启用" } else { "已停用" };
    c.label(
        label,
        [x + 44., y + 43., 11.5, 60.],
        if enabled { c.theme.accent } else { c.theme.dim },
    );
    if c.tool("pin", [x + 118., y + 30.], c.theme.dim) {
        let b = &mut m.desk.book;
        b.order.retain(|p| *p != k);
        b.order.insert(0, k);
        m.desk.group = 0;
        m.desk.dirty = true;
    } else if c.hit([x, y, 101., 61.]) {
        toggle(m, k);
    }
}

pub fn show(c: &Canvas<'_>, m: &mut Model) {
    let edit = m.desk.managing;
    let cards: Vec<_> = m
        .desk
        .book
        .order
        .iter()
        .copied()
        .filter(|k| edit || m.desk.enabled(*k))
        .collect();
    let n = cards.len().div_ceil(9).max(1);
    m.desk.group = m.desk.group.min(n - 1);
    c.label(
        if edit { "插件管理" } else { "工作台" },
        [26., 68., 18., 106.],
        c.theme.text,
    );
    c.label(
        if edit {
            "点图钉移到首位"
        } else {
            "全部插件"
        },
        [112., 69., 12., 112.],
        c.theme.dim,
    );
    if n > 1 {
        c.centered(
            &format!("{} / {n}", m.desk.group + 1),
            [291., 68., 13.],
            c.theme.dim,
        );
        if c.tool("back", [248., 68.], c.theme.dim) {
            m.desk.turn(-1);
        }
        if c.tool("arrow", [334., 68.], c.theme.dim) {
            m.desk.turn(1);
        }
    }
    if button(c, if edit { "完成" } else { "管理" }, [374., 68., 76.]) {
        m.desk.managing = !edit;
        m.desk.group = 0;
        return;
    }
    if cards.is_empty() {
        empty(c, Today, "所有插件均已停用，点管理重新开启");
    }
    let day = Local::now().date_naive();
    let colors = if c.theme.new_year {
        [GOLD, CORAL, c.theme.text, CORAL, GOLD, c.theme.text]
    } else {
        [
            GOLD,
            Color32::from_rgb(143, 201, 255),
            ICE,
            Color32::from_rgb(208, 179, 255),
            CORAL,
            Color32::from_rgb(155, 229, 164),
        ]
    };
    for (i, k) in cards.into_iter().skip(m.desk.group * 9).take(9).enumerate() {
        let x = 24. + (i % 3) as f32 * 144.;
        let y = 94. + (i / 3) as f32 * 68.;
        let b = [x, y, 138., 61.];
        let accent = colors[k as usize % colors.len()];
        let tint = if m.desk.enabled(k) {
            accent
        } else {
            c.ink(0.32)
        };
        c.fill(b, 16, c.ink(0.064));
        c.fill([x + 8., y + 14., 32., 32.], 12, tint.gamma_multiply(0.15));
        c.icon(
            k.icon(),
            [x + 24., y + 30., 19.],
            if c.theme.text.r() < 100 {
                c.theme.accent
            } else {
                tint
            },
        );
        c.label(
            k.title(),
            [x + 44., y + 20., 13.5, if edit { 60. } else { 90. }],
            c.theme.text,
        );
        if edit {
            manage(c, m, k, [x, y]);
        } else {
            c.label(
                &subtitle(k, m, day),
                [x + 44., y + 42., 11.5, 90.],
                c.theme.dim,
            );
            if c.hit(b) {
                open(m, Some(k));
                return;
            }
        }
    }
}
