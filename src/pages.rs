use crate::{
    alerts::{Alert, Source},
    art::{CORAL, Canvas, GOLD, Head, ICE, UV, WHITE},
    model::{Model, PAGES, Page, clock},
    services::{Command, Control},
    tools::{self, Kind},
};
use chrono::{Datelike, Local, Timelike};
use eframe::egui::{emath::Rot2, *};
use std::{f32::consts::TAU, path::Path, sync::LazyLock, thread};

pub fn open_path(path: &Path) {
    let path = path.to_owned();
    #[cfg(windows)]
    thread::spawn(move || {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            );
        }
    });
    #[cfg(unix)]
    thread::spawn(move || {
        match std::process::Command::new(if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        })
        .arg(&path)
        .status()
        {
            Ok(s) if s.success() => {}
            Ok(s) => eprintln!("打开路径失败 {s}"),
            Err(e) => eprintln!("无法打开文件 {e}"),
        }
    });
}

fn head_pose(c: &Canvas<'_>, m: &Model, w: f32) -> Head {
    let t = if m.prefs.motion { m.now as f32 } else { 0. };
    let look = c.cursor.map_or(Vec2::ZERO, |p| {
        ((p - c.pt([350., 112.])) / 41.).clamp(vec2(-4., -3.), vec2(4., 3.))
    });
    let beat = if m.playing() {
        (t * 6.).sin() * 0.06
    } else {
        0.
    };
    Head {
        width: w,
        angle: 0.03 + (t * 1.44).sin() * 0.075 + beat,
        happy: t % 4.8 > 4.63,
        look,
    }
}

fn playing_title(m: &Model) -> Option<&str> {
    let track = m
        .song
        .as_ref()
        .filter(|s| s.playing && m.timer.end.is_none())?;
    Some(
        m.lyrics
            .as_ref()
            .and_then(|l| l.current(m.song_position))
            .unwrap_or(&track.title),
    )
}

fn compact_time(m: &Model) -> String {
    if m.timer.end.is_some() {
        clock(m.timer.seconds(m.now))
    } else {
        Local::now().format("%H:%M").to_string()
    }
}

pub fn compact(c: &Canvas<'_>, m: &Model, w: f32) {
    let y = 24.;
    c.head([29., y], head_pose(c, m, 36.));
    if let Some(text) = playing_title(m) {
        c.label(text, [56., y, 15., w - 118.], c.theme.text);
    } else {
        c.centered(&compact_time(m), [w * 0.5 - 2., y, 19.], c.theme.text);
    }
    spectrum(c, m, [w - 55., y, 6.]);
}

pub fn vertical(c: &Canvas<'_>, m: &Model, h: f32) {
    c.head([24., 29.], head_pose(c, m, 36.));
    let y = h * 0.5;
    if let Some(text) = playing_title(m) {
        let rows = ((h - 104.) / 18.) as usize;
        let letters = text.chars().filter(|ch| !ch.is_whitespace());
        let length = letters.clone().take(rows + 1).count();
        let count = length.min(rows);
        let top = y - (count as f32 - 1.) * 9.;
        for (i, ch) in letters.take(count).enumerate() {
            let ch = if i + 1 == count && length > rows {
                '…'
            } else {
                ch
            };
            c.centered(
                ch.encode_utf8(&mut [0; 4]),
                [24., top + 18. * i as f32, 15.],
                c.theme.text,
            );
        }
    } else if let Some((upper, lower)) = compact_time(m).split_once(':') {
        c.centered(upper, [24., y - 17., 21.], c.theme.text);
        for x in [21., 27.] {
            c.paint.circle_filled(c.pt([x, y]), 1.35, c.theme.accent);
        }
        c.centered(lower, [24., y + 17., 21.], c.theme.text);
    }
    spectrum(c, m, [9., h - 28., 4.5]);
}

fn spectrum(c: &Canvas<'_>, m: &Model, [x, y, step]: [f32; 3]) {
    for (i, len) in [6., 12., 19., 9., 16., 10., 5.].iter().enumerate() {
        let amp = if m.playing() && m.prefs.motion {
            0.78 + 0.38 * (m.now as f32 * 8. + i as f32 * 1.9).sin()
        } else {
            1.
        };
        use crate::preferences::Spectrum;
        let h = match m.prefs.spectrum {
            Spectrum::Bars => len * amp,
            Spectrum::Wave => {
                5. + (i as f32 * 0.7
                    + if m.playing() && m.prefs.motion {
                        m.now as f32 * 5.
                    } else {
                        0.
                    })
                .sin()
                .abs()
                    * 12.
            }
            Spectrum::Mirror => (18. - (i as f32 - 3.).abs() * 4.) * amp,
            Spectrum::Dots => 4. * amp,
        };
        let color = if i % 2 == 0 {
            c.theme.accent
        } else if c.theme.new_year {
            CORAL
        } else {
            Color32::from_rgb(106, 200, 248)
        };
        c.fill([x + i as f32 * step, y - h * 0.5, 3., h], 2, color);
    }
}

#[cfg(test)]
#[test]
fn hidden_app_banners_reveal_neither_title_nor_body() {
    let app = Alert::new(Source::App, "chat", "title", "body");
    assert_eq!(contents(&app, true), ("收到一条新消息", "内容已隐藏"));
    assert_eq!(contents(&app, false), ("title", "body"));
}

fn contents(a: &Alert, private: bool) -> (&str, &str) {
    if private && a.source == Source::App {
        ("收到一条新消息", "内容已隐藏")
    } else {
        (&a.title, &a.detail)
    }
}

pub fn toast(c: &Canvas<'_>, m: &mut Model) {
    let Some(a) = &m.alerts.current else {
        return;
    };
    let color = match a.source {
        Source::Battery => CORAL,
        Source::Plugin(_) => GOLD,
        _ => c.theme.accent,
    };
    let (title, detail) = contents(a, m.prefs.private || m.prefs.presentation);
    c.fill([15., 17., 42., 42.], 21, color.gamma_multiply(0.16));
    c.icon(&a.icon, [36., 38., 24.], color);
    c.label(title, [70., 27., 16., 222.], c.theme.text);
    c.label(detail, [70., 50., 13., 222.], c.theme.dim);
    if c.tool("close", [317., 38.], c.theme.dim) {
        m.alerts.dismiss();
    } else if c.click && a.source != Source::System {
        if let Source::Agenda(k) = a.source {
            m.alerts.dismiss();
            tools::open(m, Some(k));
        } else if matches!(&a.source,Source::Plugin(id) if id=="water")
            && m.desk.enabled(Kind::Water)
        {
            m.alerts.dismiss();
            tools::open(m, Some(Kind::Water));
        } else {
            m.show(Page::Inbox);
        }
    }
}

pub fn drag_area(rect: Rect) -> Rect {
    Rect::from_min_size(rect.min, vec2(204., 50.))
}

fn position_lock(c: &Canvas<'_>, locked: bool) -> bool {
    let clicked = c.hit([209., 14., 32., 32.]);
    let color = if locked { c.theme.dim } else { c.theme.accent };
    let stroke = Stroke::new(1.65_f32, color);
    let center = c.pt([225., 29.]);
    let mut shackle: Vec<_> = (0..=10)
        .map(|i| {
            let angle = TAU * (0.5 + i as f32 / 20.);
            center + vec2(4.3 * angle.cos(), -2. + 4.3 * angle.sin())
        })
        .collect();
    if !locked {
        for p in &mut shackle {
            *p += vec2(7., -1.);
        }
    }
    shackle.insert(0, pos2(shackle[0].x, center.y));
    if locked {
        shackle.push(center + vec2(4.3, 0.));
    }
    c.paint.add(Shape::line(shackle, stroke));
    c.paint.rect_stroke(
        c.rect([218.5, 28.5, 13., 9.5]),
        2.5,
        stroke,
        StrokeKind::Middle,
    );
    c.paint.circle_filled(c.pt([225., 33.]), 1.25, color);
    clicked
}

pub fn header(c: &Canvas<'_>, m: &mut Model) -> bool {
    if let Some(a) = &m.alerts.current {
        let (title, _) = contents(a, m.prefs.private || m.prefs.presentation);
        let color = if a.source == Source::Battery {
            CORAL
        } else {
            c.theme.accent
        };
        c.fill([17., 13., 187., 34.], 17, c.ink(0.08));
        c.icon(&a.icon, [35., 30., 18.], color);
        c.label(title, [51., 30., 14., 116.], color);
        if c.tool("close", [187., 30.], c.theme.dim) {
            m.alerts.dismiss();
        }
    } else if c.hover([209., 14., 32., 32.]) {
        c.label(
            if m.prefs.locked {
                "解锁位置"
            } else {
                "锁定当前位置"
            },
            [26., 30., 13., 174.],
            c.theme.accent,
        );
    } else if !m.prefs.locked && (m.nav.page == Page::Settings || c.hover([0., 0., 204., 50.])) {
        for x in [29., 35.] {
            for y in [24., 30., 36.] {
                c.paint.circle_filled(c.pt([x, y]), 1.5, c.theme.accent);
            }
        }
        c.label("拖动这里移动", [49., 30., 13., 150.], c.theme.accent);
    } else {
        let now = Local::now();
        let day = ["一", "二", "三", "四", "五", "六", "日"]
            [now.weekday().num_days_from_monday() as usize];
        c.icon(
            if (6..18).contains(&now.hour()) {
                "sun"
            } else {
                "moon"
            },
            [32., 30., 18.],
            GOLD,
        );
        c.label(
            &format!("{}月{}日    星期{}", now.month(), now.day(), day),
            [49., 30., 13., 154.],
            c.theme.dim,
        );
    }
    let mut consumed = position_lock(c, m.prefs.locked);
    if consumed {
        m.prefs.locked = !m.prefs.locked;
    }
    if let Some(b) = m.power.battery {
        c.icon(
            "battery",
            [266., 30., 17.],
            if b.percent <= 20 { CORAL } else { c.theme.dim },
        );
        c.label(
            &format!("{}%", b.percent),
            [279., 30., 12., 42.],
            c.theme.dim,
        );
    }
    if m.nav.page == Page::Tools {
        c.fill([310., 14., 32., 32.], 16, c.ink(0.12));
    }
    if c.tool("grid", [326., 30.], c.theme.accent) {
        tools::open(m, None);
        consumed = true;
    }
    if m.nav.pinned {
        c.fill([346., 14., 32., 32.], 16, c.ink(0.12));
    }
    if c.tool(
        "pin",
        [362., 30.],
        if m.nav.pinned {
            c.theme.accent
        } else {
            c.theme.dim
        },
    ) {
        m.nav.pinned = !m.nav.pinned;
        consumed = true;
    }
    let settings = m.nav.page == Page::Settings;
    if settings {
        c.fill([382., 14., 32., 32.], 16, c.ink(0.12));
    }
    if c.tool(
        "settings",
        [398., 30.],
        if settings {
            c.theme.accent
        } else {
            c.theme.dim
        },
    ) {
        m.show(if settings {
            m.nav.previous
        } else {
            Page::Settings
        });
        consumed = true;
    }
    if c.tool("chevron", [434., 30.], c.theme.dim) {
        m.fold();
        consumed = true;
    }
    consumed
}

pub fn nav(c: &Canvas<'_>, m: &mut Model, h: f32) -> bool {
    let y = h - 36.;
    c.fill([24., y - 31., 426., 1.], 0, c.ink(0.09));
    if m.nav.page != Page::Tools {
        c.fill(
            [24. + 85.2 * m.motion.tab.x, y - 20., 85.2, 40.],
            20,
            c.ink(0.135),
        );
    }
    let tabs = [
        ("home", "此刻"),
        ("music", "音乐"),
        ("timer", "专注"),
        ("bell", "消息"),
        ("tray", "置物"),
    ];
    let mut selected = None;
    let x = |i: usize| 24. + i as f32 * 85.2;
    let color = |i: usize| {
        if m.nav.page == PAGES[i] {
            c.theme.text
        } else {
            c.theme.dim
        }
    };
    // Keep the five atlas images in one draw instead of alternating textures.
    for (i, (_, title)) in tabs.iter().enumerate() {
        let bounds = [x(i), y - 20., 85., 40.];
        if c.hit(bounds) {
            selected = Some(PAGES[i]);
        }
        c.label(title, [x(i) + 40., y, 13.5, 40.], color(i));
    }
    for (i, (name, _)) in tabs.iter().enumerate() {
        c.icon(name, [x(i) + 26., y, 17.], color(i));
    }
    if m.alerts.unread && !m.prefs.presentation {
        c.paint
            .circle_filled(c.pt([x(Page::Inbox as usize) + 32., y - 8.]), 3.5, CORAL);
    }
    if let Some(page) = selected {
        m.show(page);
    }
    selected.is_some()
}

fn home(c: &Canvas<'_>, m: &mut Model) -> bool {
    let now = Local::now();
    let time = now.format("%H:%M").to_string();
    let digits = c.paint.text(
        c.pt([29., 93.]),
        Align2::LEFT_CENTER,
        &time,
        FontId::proportional(59.),
        c.theme.text,
    );
    c.paint.text(
        digits.right_center() + vec2(9., 12.),
        Align2::LEFT_CENTER,
        now.format("%S").to_string(),
        FontId::proportional(21.),
        c.theme.dim,
    );
    let hello = match now.hour() {
        0..=5 => "夜深了",
        6..=10 => "早上好",
        11..=13 => "中午好",
        14..=17 => "下午好",
        _ => "晚上好",
    };
    let caption = if m.timer.end.is_some() {
        format!("专注中   ·   {}", clock(m.timer.seconds(m.now)))
    } else if c.theme.new_year {
        "新年快乐   ·   摸摸我的头".to_owned()
    } else {
        format!("{hello}   ·   摸摸我的头")
    };
    c.label(&caption, [30., 145., 14., 224.], c.theme.dim);
    let t = if m.prefs.motion { m.now as f32 } else { 0. };
    fn orbit(a: f32) -> Vec2 {
        Rot2::from_angle(-0.36) * vec2(88. * a.cos(), 34. * a.sin())
    }
    static ORBIT: LazyLock<[Vec2; 91]> =
        LazyLock::new(|| std::array::from_fn(|i| orbit(i as f32 * TAU / 90.)));
    let center = c.pt([350., 108.]);
    let pts = ORBIT.iter().map(|&v| center + v).collect();
    c.paint
        .add(Shape::line(pts, Stroke::new(1.0_f32, c.ink(0.16))));
    let star = center + orbit(2.3 + t * 0.38);
    for i in (1..5).rev() {
        c.paint.circle_filled(
            star,
            3. * i as f32,
            GOLD.gamma_multiply(if i == 1 { 1. } else { 0.05 }),
        );
    }
    c.icon("spark", [285., 73. + (t * 1.8).sin() * 3., 16.], GOLD);
    c.icon(
        "spark",
        [416., 141., 12.],
        if c.theme.new_year { CORAL } else { ICE },
    );
    let (y, hitbox) = if c.theme.new_year {
        (115., [285., 48., 131., 117.])
    } else {
        (108., [285., 62., 131., 96.])
    };
    let hover = c.hover(hitbox);
    let mut pose = head_pose(c, m, if hover { 126. } else { 117. });
    pose.happy |= hover && c.down;
    c.head([352., y + (t * 1.45).sin() * 3.], pose);
    if hover {
        c.paint.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if hover && c.click {
        m.greet();
        return true;
    }
    false
}

fn music(c: &Canvas<'_>, m: &mut Model) -> bool {
    let disk = c.pt([118., 109.]);
    c.paint
        .circle_filled(disk, 46., Color32::from_rgb(23, 24, 39));
    for n in (18..45).step_by(3) {
        c.paint.circle_stroke(
            disk,
            n as f32,
            Stroke::new(1.0_f32, WHITE.gamma_multiply(0.16)),
        );
    }
    c.paint.image(
        c.art.cover.id(),
        c.rect([45., 62., 95., 95.]),
        UV,
        Color32::WHITE,
    );
    let Some(song) = &m.song else {
        c.label("还没有音乐在播放", [196., 90., 18., 252.], c.theme.text);
        c.label(
            "请打开支持系统媒体控制的播放器",
            [196., 122., 13., 252.],
            c.theme.dim,
        );
        #[cfg(target_os = "macos")]
        if tools::button(c, "连接音乐或 Spotify", [295., 151., 186.]) {
            m.services.connect_music();
            return true;
        }
        return false;
    };
    c.label(&song.title, [196., 77., 17., 254.], c.theme.text);
    let line = m.lyrics.as_ref().and_then(|l| l.current(m.song_position));
    c.label(
        line.unwrap_or(&song.artist),
        [196., 99., 13., 245.],
        if line.is_some() {
            c.theme.accent
        } else {
            c.theme.dim
        },
    );
    if m.lyrics.is_some() && c.tool("close", [148., 71.], WHITE) {
        m.lyrics = None;
        return true;
    }
    if m.desk.enabled(Kind::Audio) && c.tool("volume", [57., 144.], WHITE) {
        tools::open(m, Some(Kind::Audio));
        return true;
    }
    let fraction = (m.song_position / song.length.max(1.)) as f32;
    c.bar([196., 118., 231.], fraction, song.length > 0.);
    c.label(&clock(m.song_position), [196., 146., 12., 48.], c.theme.dim);
    c.label(&clock(song.length), [395., 146., 12., 54.], c.theme.dim);
    let toggle = if song.playing { "pause" } else { "play" };
    c.fill([297., 131., 30., 30.], 15, c.theme.text);
    let control_color = contrast(c.theme.text);
    let cmd = if c.tool("prev", [258., 146.], c.theme.dim) {
        Command::Previous
    } else if c.tool(toggle, [312., 146.], control_color) {
        Command::PlayPause
    } else if c.tool("next", [366., 146.], c.theme.dim) {
        Command::Next
    } else if c.click && song.length > 0. && c.hover([192., 111., 240., 14.]) {
        let f = ((c.cursor.unwrap().x - c.origin.x - 196.) / 231.).clamp(0., 1.);
        Command::Seek(((f as f64 * song.length - m.song_position) * 1e6) as i64)
    } else {
        return false;
    };
    m.services.control(Control {
        bus: song.bus.clone(),
        command: cmd,
    });
    true
}

fn contrast(background: Color32) -> Color32 {
    if Rgba::from(background).intensity() < 0.33 {
        WHITE
    } else {
        Color32::from_rgb(18, 40, 54)
    }
}
fn focus(c: &Canvas<'_>, m: &mut Model) -> bool {
    let timer = &mut m.timer;
    let left = timer.seconds(m.now);
    let progress = 1. - left as f32 / (timer.minutes * 60) as f32;
    c.paint
        .circle_stroke(c.pt([89., 110.]), 47., Stroke::new(4.0_f32, c.ink(0.14)));
    let arc = (0..=90)
        .map(|i| {
            let a = (progress * i as f32 / 90. - 0.25) * TAU;
            c.pt([89., 110.]) + vec2(a.cos(), a.sin()) * 47.
        })
        .collect();
    c.paint
        .add(Shape::line(arc, Stroke::new(4.0_f32, c.theme.accent)));
    c.centered(&clock(left), [89., 109., 25.], c.theme.text);
    c.label(
        if timer.resting {
            "休息计时"
        } else {
            "专注计时"
        },
        [169., 73., 17., 115.],
        c.theme.text,
    );
    if timer.end.is_none()
        && timer.paused.is_none()
        && tools::button(
            c,
            if timer.resting { "专注" } else { "小休" },
            [303., 72., 77.],
        )
    {
        timer.resting = !timer.resting;
        timer.minutes = if timer.resting { 5 } else { 25 };
        return true;
    }
    if c.tool("reset", [417., 73.], c.theme.dim) {
        timer.reset();
        return true;
    }
    let intervals = if timer.resting {
        [3, 5, 10, 15]
    } else {
        [15, 25, 45, 60]
    };
    for (i, minutes) in intervals.into_iter().enumerate() {
        let x = 169. + i as f32 * 68.;
        let b = [x, 91., 60., 27.];
        if timer.minutes == minutes {
            c.fill(b, 14, c.ink(0.15));
        }
        c.centered(&format!("{minutes} 分"), [x + 30., 104., 13.], c.theme.text);
        if c.hit(b) {
            timer.minutes = minutes;
            timer.reset();
            return true;
        }
    }
    let b = [169., 128., 264., 31.];
    c.fill(b, 16, c.theme.accent);
    let text = if timer.end.is_some() {
        "暂停"
    } else if timer.paused.is_some() {
        "继续"
    } else if timer.resting {
        "开始休息"
    } else {
        "开始专注"
    };
    c.centered(text, [301., 143., 14.], contrast(c.theme.accent));
    if c.hit(b) {
        timer.toggle(m.now);
        return true;
    }
    false
}
fn collection(c: &Canvas<'_>, m: &mut Model) -> bool {
    let inbox = m.nav.page == Page::Inbox;
    let len = if inbox {
        m.alerts.history.len()
    } else {
        m.files.len()
    };
    let title = if inbox {
        "消息中心"
    } else {
        "临时置物架"
    };
    c.label(
        &format!("{title}    {len}"),
        [28., 67., 16., 242.],
        c.theme.text,
    );
    if !inbox && m.desk.enabled(Kind::Clips) && tools::button(c, "剪贴板", [186., 67., 91.]) {
        tools::open(m, Some(Kind::Clips));
        return true;
    }
    if len == 0 {
        c.icon(
            if inbox { "bell" } else { "tray" },
            [237., 126., 32.],
            c.theme.accent,
        );
        let empty = match (inbox, m.prefs.notifications, m.listening) {
            (false, _, _) => "把文件拖到岛上，点击文件名即可打开",
            #[cfg(windows)]
            (true, _, _) if !m.notification_available => "接收其他应用的通知需要 MSIX 版",
            #[cfg(windows)]
            (true, false, _) => "可在「设置 → 通知与电池」开启应用通知",
            #[cfg(target_os = "macos")]
            (true, false, _) => "这里会显示本应用的提醒",
            #[cfg(target_os = "linux")]
            (true, false, _) => "应用通知已关闭",
            (true, true, false) => "系统暂未允许读取应用通知",
            _ => "没有新的消息",
        };
        c.centered(empty, [237., 173., 14.], c.theme.dim);
        return false;
    }
    m.nav.scroll = m.nav.scroll.min(len.saturating_sub(3));
    if len > 3 {
        if c.tool("back", [310., 67.], c.theme.dim) {
            m.nav.scroll = m.nav.scroll.saturating_sub(3);
            return true;
        }
        if c.tool("arrow", [349., 67.], c.theme.dim) {
            m.nav.scroll = (m.nav.scroll + 3).min(len - 3);
            return true;
        }
    }
    c.centered(
        if inbox { "清空" } else { "全部移除" },
        [411., 67., 13.],
        c.theme.dim,
    );
    if c.hit([374., 53., 74., 28.]) {
        if inbox {
            m.alerts.clear()
        } else {
            m.files.clear()
        }
        return true;
    }
    for i in m.nav.scroll..len.min(m.nav.scroll + 3) {
        let y = 104. + (i - m.nav.scroll) as f32 * 45.;
        c.fill([24., y - 21., 426., 42.], 13, c.ink(0.06));
        if inbox {
            let a = &m.alerts.history[i];
            let (title, detail) = contents(a, m.prefs.private || m.prefs.presentation);
            c.icon(&a.icon, [46., y, 20.], c.theme.accent);
            c.label(title, [66., y - 8., 14., 300.], c.theme.text);
            c.label(detail, [66., y + 9., 12., 283.], c.theme.dim);
            if !m.prefs.private
                && !m.prefs.presentation
                && m.desk.enabled(Kind::Tasks)
                && c.tool("plus", [369., y], c.theme.accent)
            {
                let title = format!("{} {}", a.title, a.detail);
                tools::new_task(m, title);
                return true;
            }
            c.label(&a.stamp, [397., y - 6., 12., 44.], c.theme.dim);
        } else {
            let file = &m.files[i];
            c.icon("file", [46., y, 20.], c.theme.accent);
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            c.label(&name, [66., y, 14., 242.], c.theme.text);
            if file
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ics"))
                && m.desk.enabled(Kind::Calendar)
                && tools::button(c, "导入", [313., y, 57.])
            {
                let path = file.clone();
                tools::open(m, Some(Kind::Calendar));
                m.desk.import(&path);
                return true;
            }
            if let Some(ext) = file.extension()
                && (ext.eq_ignore_ascii_case("json") || ext.eq_ignore_ascii_case("lrc"))
            {
                let lrc = ext.eq_ignore_ascii_case("lrc");
                if tools::button(c, if lrc { "配词" } else { "样式" }, [313., y, 57.]) {
                    let applied = if lrc {
                        m.song
                            .as_ref()
                            .ok_or_else(|| anyhow::anyhow!("请先打开播放器"))
                            .and_then(|song| crate::media_files::Lyrics::load(file, song))
                            .map(|lyrics| {
                                m.lyrics = Some(lyrics);
                                "已为当前曲目配词"
                            })
                    } else {
                        crate::media_files::apply(file, &mut m.prefs)
                    };
                    let message = match applied {
                        Ok(summary) => summary.to_string(),
                        Err(e) => format!("无法应用 · {e}"),
                    };
                    m.alerts
                        .push(Alert::new(Source::System, "file", &message, ""));
                    return true;
                }
            }
            if c.tool("folder", [390., y], c.theme.dim) {
                if let Some(dir) = file.parent() {
                    open_path(dir);
                }
                return true;
            }
            if c.hit([26., y - 20., 283., 40.]) {
                open_path(file);
                return true;
            }
            if c.tool("close", [426., y], c.theme.dim) {
                m.files.remove(i);
                return true;
            }
        }
    }
    false
}

pub fn body(c: &Canvas<'_>, m: &mut Model) -> bool {
    match m.nav.page {
        Page::Tools => tools::body(c, m),
        Page::Home => home(c, m),
        Page::Music => music(c, m),
        Page::Focus => focus(c, m),
        Page::Inbox | Page::Shelf => collection(c, m),
        Page::Settings => crate::settings::show(c, m),
    }
}
