use crate::{
    alerts::{Alert, Source},
    art::{CORAL, Canvas, WHITE},
    model::{Model, Navigation, Page, Panel, Slider},
    pages::open_path,
    preferences::{Position, Preferences, Skin},
    tools::button,
};
use eframe::egui::{Color32, Stroke, StrokeKind, ViewportCommand};

fn toggle(c: &Canvas<'_>, y: f32, label: &str, on: bool) -> bool {
    toggle_row(c, [25., y, 425.], label, on)
}

fn toggle_row(c: &Canvas<'_>, [x, y, w]: [f32; 3], label: &str, on: bool) -> bool {
    c.label(label, [x, y, 14., w - 52.], c.theme.text);
    let left = x + w - 38.;
    let color = if on { c.theme.accent } else { c.ink(0.17) };
    c.fill([left, y - 10., 38., 21.], 11, color);
    c.paint.circle_filled(
        c.pt([left + if on { 27. } else { 11. }, y + 0.5]),
        8.,
        if on {
            Color32::from_rgb(33, 43, 63)
        } else {
            WHITE
        },
    );
    c.hit([left - 7., y - 15., 48., 30.])
}

const TRACK_START: f32 = 112.;
const TRACK_WIDTH: f32 = 226.;

fn slider_input(c: &Canvas<'_>, nav: &mut Navigation, slider: Slider, y: f32) -> Option<f32> {
    let ctx = c.paint.ctx();
    if c.hover([TRACK_START - 7., y - 12., TRACK_WIDTH + 14., 24.]) {
        ctx.set_cursor_icon(eframe::egui::CursorIcon::PointingHand);
        if c.click || ctx.input(|i| i.pointer.primary_pressed()) {
            nav.dragging = Some(slider);
        }
    }
    if nav.dragging != Some(slider) {
        return None;
    }
    if !c.down {
        nav.dragging = None;
    }
    c.cursor
        .map(|p| ((p.x - c.origin.x - TRACK_START) / TRACK_WIDTH).clamp(0., 1.))
}

fn slider_bar(c: &Canvas<'_>, y: f32, fraction: f32, label: &str) {
    c.bar([TRACK_START, y, TRACK_WIDTH], fraction, true);
    c.centered(label, [370., y, 12.], c.theme.text);
}

fn appearance_sliders(c: &Canvas<'_>, m: &mut Model) {
    // Keep the reset controls legible even over a white wallpaper.
    let [r, g, b, alpha] = c.theme.tint;
    if c.composited && alpha < 0.64 {
        let [r, g, b] = [r, g, b].map(|v| (v * 255.).round() as u8);
        let opacity = (0.64 - alpha) / (1. - alpha);
        let backdrop = Color32::from_rgb(r, g, b).gamma_multiply(opacity);
        c.fill([15., 193., 444., 66.], 16, backdrop);
    }
    width_slider(c, m);
    transparency_slider(c, m);
}

fn width_slider(c: &Canvas<'_>, m: &mut Model) {
    let p = &mut m.prefs;
    c.label(
        if p.vertical {
            "收起高度"
        } else {
            "收起宽度"
        },
        [25., 210., 14., 82.],
        c.theme.text,
    );
    if let Some(t) = slider_input(c, &mut m.nav, Slider::Width, 210.) {
        p.width = 164 + (158. * t).round() as u16;
    }
    if button(c, "默认", [398., 210., 52.]) {
        p.width = Preferences::default().width;
    }
    slider_bar(
        c,
        210.,
        (p.width - 164) as f32 / 158.,
        &format!("{} px", p.width),
    );
}

fn transparency_slider(c: &Canvas<'_>, m: &mut Model) {
    let p = &mut m.prefs;
    let previous = p.transparency;
    if let Some(t) = slider_input(c, &mut m.nav, Slider::Transparency, 242.) {
        p.transparency = Some((100. * t).round() as u8);
    }
    if button(c, "默认", [398., 242., 52.]) {
        p.transparency = None;
    }
    if p.transparency != previous {
        // Glass is painted before the settings controls, including with motion off.
        c.paint.ctx().request_repaint();
    }
    let y = if c.composited { 242. } else { 236. };
    c.label("背景透明度", [25., y, 14., 82.], c.theme.text);
    if !c.composited {
        c.label("需桌面合成", [25., 251., 11., 82.], c.theme.dim);
    }
    let fraction = 1. - p.palette().tint[3];
    slider_bar(c, 242., fraction, &format!("{:.0}%", fraction * 100.));
}

fn appearance(c: &Canvas<'_>, m: &mut Model) {
    let p = &mut m.prefs;
    let skins = [
        ("曜石黑", Skin::Black, [17, 18, 25]),
        ("液态玻璃", Skin::Glass, [83, 133, 178]),
        ("奶油棕", Skin::Cream, [236, 180, 146]),
        ("流光云雾", Skin::Aurora, [183, 129, 230]),
        ("零点烟火", Skin::NewYear, [196, 52, 68]),
    ];
    let step = 432. / skins.len() as f32;
    for (i, (name, skin, [r, g, b])) in skins.into_iter().enumerate() {
        let x = 24. + step * i as f32;
        let mid = x + (step - 6.) / 2.;
        let bounds = [x, 99., step - 6., 60.];
        let selected = p.skin_override.is_none() && skin == p.skin;
        c.fill(bounds, 14, c.ink(if selected { 0.15 } else { 0.066 }));
        if selected {
            c.paint.rect_stroke(
                c.rect(bounds),
                14,
                Stroke::new(
                    1.0_f32,
                    if c.theme.new_year {
                        c.theme.accent
                    } else {
                        c.ink(0.36)
                    },
                ),
                StrokeKind::Inside,
            );
        }
        let center = c.pt([mid, 118.]);
        c.paint
            .circle_filled(center, 11., Color32::from_rgb(r, g, b));
        c.paint
            .circle_stroke(center, 11., Stroke::new(1.0_f32, WHITE.gamma_multiply(0.4)));
        if selected {
            c.icon("check", [mid, 118., 13.], WHITE);
        } else if skin == Skin::NewYear {
            c.icon("spark", [mid, 118., 14.], crate::art::GOLD);
        }
        c.centered(name, [mid, 144., 12.5], c.theme.text);
        if c.hit(bounds) && !selected {
            p.skin = skin;
            p.skin_override = None;
            if skin == Skin::NewYear {
                m.motion.sweep = m.now;
            }
        }
    }
    c.label("岛的形态", [25., 178., 14., 150.], c.theme.text);
    for (i, name) in ["胶囊", "刘海"].into_iter().enumerate() {
        let x = 346. + 53. * i as f32;
        let b = [x, 164., 51., 28.];
        if p.notch == (i == 1) {
            c.fill(b, 14, c.ink(0.16));
        }
        c.centered(name, [x + 25., 178., 13.], c.theme.text);
        if c.hit(b) {
            p.notch = i == 1;
        }
    }
    appearance_sliders(c, m);
    c.label("单击展开 · 双击摸头", [25., 274., 13., 210.], c.theme.dim);
    if toggle_row(c, [255., 274., 195.], "动态效果", m.prefs.motion) {
        m.prefs.motion = !m.prefs.motion;
    }
}

fn placement(c: &Canvas<'_>, p: &mut Preferences) {
    if toggle(c, 115., "锁定位置", p.locked) {
        p.locked = !p.locked;
    }
    let hint = if p.locked {
        "解锁后，拖动时钟区域或面板左上角即可移动"
    } else {
        "拖动时钟区域或面板左上角，点上方的锁固定位置"
    };
    c.label(hint, [25., 140., 12., 425.], c.theme.dim);
    c.label("收起方向", [25., 179., 14., 112.], c.theme.text);
    for (i, name) in ["横向", "竖向"].into_iter().enumerate() {
        let vertical = i == 1;
        let x = 226. + i as f32 * 115.;
        let b = [x, 161., 109., 36.];
        let selected = p.vertical == vertical;
        let color = if selected {
            c.theme.accent
        } else {
            c.theme.dim
        };
        c.fill(
            b,
            16,
            if selected {
                color.gamma_multiply(0.14)
            } else {
                c.ink(0.055)
            },
        );
        let (w, h) = if vertical { (8., 19.) } else { (19., 8.) };
        c.fill([x + 33. - w / 2., 179. - h / 2., w, h], 4, color);
        c.centered(name, [x + 69., 179., 13.], color);
        if c.hit(b) {
            p.vertical = vertical;
        }
    }
    c.label("快速定位", [25., 222., 14., 110.], c.theme.text);
    for (i, (text, x, y)) in [
        ("顶部居中", 0.5, 0.),
        ("左侧居中", 0., 0.5),
        ("右侧居中", 1., 0.5),
    ]
    .into_iter()
    .enumerate()
    {
        let left = 135. + i as f32 * 107.;
        if button(c, text, [left, 222., 101.]) {
            p.vertical = i != 0;
            p.set_position(Position::preset(x, y));
        }
    }
    c.label(
        "横向和竖向分别记住位置，贴边时可使用刘海形态",
        [25., 266., 12., 425.],
        c.theme.dim,
    );
}

fn reminders(c: &Canvas<'_>, m: &mut Model) {
    let len = m.plugins.entries.len();
    m.nav.scroll = m.nav.scroll.min(len.saturating_sub(3));
    for i in m.nav.scroll..len.min(m.nav.scroll + 3) {
        let reminder = &m.plugins.entries[i];
        let p = &reminder.plugin;
        let minutes = p.interval(&m.prefs);
        let y = 124. + (i - m.nav.scroll) as f32 * 51.;
        c.fill([24., y - 23., 426., 46.], 14, c.ink(0.06));
        c.icon(&p.icon, [47., y, 23.], c.theme.accent);
        c.label(&p.name, [70., y - 8., 14., 155.], c.theme.text);
        let sub = if minutes > 0 {
            format!(
                "{} 分钟后提醒",
                ((reminder.deadline - m.now) / 60.).ceil().max(0.)
            )
        } else {
            "已暂停".to_owned()
        };
        c.label(&sub, [70., y + 10., 11., 168.], c.theme.dim);
        let period = if minutes == 0 {
            "关闭".into()
        } else {
            format!("每 {minutes} 分钟")
        };
        c.centered(
            &period,
            [287., y, 13.],
            if minutes > 0 {
                c.theme.accent
            } else {
                c.theme.dim
            },
        );
        c.icon("arrow", [340., y, 14.], c.theme.dim);
        c.fill([373., y - 14., 65., 28.], 14, c.ink(0.10));
        c.centered("试一下", [405., y, 12.], c.theme.text);
        if c.hit([369., y - 17., 72., 34.]) {
            m.alerts.dismiss();
            m.alerts.push(Alert::reminder(p));
            m.fold();
            return;
        }
        if c.hit([226., y - 16., 128., 32.]) {
            m.cycle_plugin(i);
            return;
        }
    }
    if len == 0 {
        c.centered("暂无提醒插件", [237., 171., 15.], c.theme.dim);
    }
    if len > 3 {
        if c.tool("back", [246., 272.], c.theme.dim) {
            m.nav.scroll = m.nav.scroll.saturating_sub(3);
        }
        if c.tool("arrow", [284., 272.], c.theme.dim) {
            m.nav.scroll = (m.nav.scroll + 3).min(len - 3);
        }
    }
    c.label("点间隔切换或关闭", [26., 272., 12., 204.], c.theme.dim);
    c.icon("folder", [339., 272., 17.], c.theme.accent);
    c.label("插件目录", [355., 272., 13., 94.], c.theme.accent);
    if c.hit([323., 256., 123., 32.]) {
        open_path(&m.store.plugins);
    }
}

fn messages(c: &Canvas<'_>, m: &mut Model) {
    #[cfg(windows)]
    if m.notification_available {
        if toggle(
            c,
            123.,
            "接收其他应用的 Windows 通知",
            m.prefs.notifications,
        ) {
            m.set_notifications(!m.prefs.notifications);
        }
    } else {
        c.label(
            "当前版本仅支持自身提醒",
            [25., 123., 14., 420.],
            c.theme.dim,
        );
    }
    let p = &mut m.prefs;
    #[cfg(target_os = "macos")]
    c.label(
        "macOS 仅显示本应用提醒",
        [25., 123., 14., 420.],
        c.theme.dim,
    );
    #[cfg(target_os = "linux")]
    if toggle(c, 123., "接收应用通知", p.notifications) {
        p.notifications = !p.notifications;
        if m.services.monitor.send(p.notifications).is_err() {
            m.error = Some("通知监听线程已停止".into());
        }
        if !p.notifications {
            m.alerts.forget_apps();
        }
    }
    if toggle(c, 166., "隐藏消息内容", p.private) {
        p.private = !p.private;
    }
    if toggle(c, 209., "低电量提醒 · 20% 和 10%", p.battery) {
        p.battery = !p.battery;
        if !p.battery {
            m.alerts.remove(&Source::Battery);
            m.power = crate::services::Power::idle(m.power.battery);
        } else if let Some(a) = m.power.update(m.power.battery) {
            m.alerts.push(a);
        }
    }
    #[cfg(windows)]
    let status = m.notification_status;
    #[cfg(target_os = "macos")]
    let status = "macOS 未提供读取其他应用通知的公开接口";
    #[cfg(target_os = "linux")]
    let status = if !p.notifications {
        "已关闭应用通知"
    } else if m.listening {
        "仅保留最近 30 条，退出后清空"
    } else {
        "未连接系统通知服务，请检查会话总线权限"
    };
    c.label(status, [25., 250., 13., 424.], c.theme.dim);
    #[cfg(windows)]
    if m.notification_available {
        c.label(
            "Windows 通知隐私设置 ↗",
            [25., 275., 12., 240.],
            c.theme.accent,
        );
        if c.hit([22., 262., 170., 25.]) {
            open_path(std::path::Path::new("ms-settings:privacy-notifications"));
        }
    }
}

fn extras(c: &Canvas<'_>, m: &mut Model) {
    use crate::preferences::Spectrum;
    let p = &mut m.prefs;
    if toggle(c, 116., "演示保护 · 静默接收并隐藏应用消息", p.presentation) {
        p.presentation = !p.presentation;
        if p.presentation {
            m.alerts.remove(&Source::App);
        }
    }
    if toggle(c, 176., "OLED 像素偏移", p.oled) {
        p.oled = !p.oled;
    }
    c.label("音乐律动", [25., 238., 14., 120.], c.theme.text);
    for (i, (label, mode)) in [
        ("音柱", Spectrum::Bars),
        ("波浪", Spectrum::Wave),
        ("镜像", Spectrum::Mirror),
        ("圆点", Spectrum::Dots),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 150. + i as f32 * 76.;
        let b = [x, 224., 70., 28.];
        if p.spectrum == mode {
            c.fill(b, 14, c.ink(0.15));
        }
        c.centered(label, [x + 35., 238., 13.], c.theme.text);
        if c.hit(b) {
            p.spectrum = mode;
        }
    }
    c.label(
        "拖入主题 JSON 或本地 LRC 到置物架即可应用",
        [25., 275., 12., 422.],
        c.theme.dim,
    );
}

pub fn show(c: &Canvas<'_>, m: &mut Model) -> bool {
    for (title, tab, x, width) in [
        ("外观", Panel::Appearance, 24., 94.),
        ("位置", Panel::Placement, 118., 94.),
        ("提醒插件", Panel::Reminders, 212., 110.),
        ("通知与电池", Panel::Messages, 322., 128.),
    ] {
        let b = [x, 54., width, 34.];
        if m.nav.panel == tab {
            c.fill(b, 17, c.ink(0.13));
        }
        c.centered(
            title,
            [x + width / 2., 71., 14.],
            if m.nav.panel == tab {
                c.theme.text
            } else {
                c.theme.dim
            },
        );
        if c.hit(b) {
            m.nav.panel = tab;
            m.nav.scroll = 0;
        }
    }
    match m.nav.panel {
        Panel::Appearance => appearance(c, m),
        Panel::Placement => placement(c, &mut m.prefs),
        Panel::Reminders => reminders(c, m),
        Panel::Messages => messages(c, m),
        Panel::Extras => extras(c, m),
        #[cfg(not(target_os = "linux"))]
        Panel::Shortcuts => crate::shortcuts::settings(c, m),
    }
    let foot = m
        .storage_error
        .as_deref()
        .or(m.error.as_deref())
        .or_else(|| {
            m.plugins
                .errors
                .first()
                .map(|_| "有提醒文件无效，请检查插件目录")
        });
    if let Some(error) = foot {
        c.label(error, [124., 290., 11., 249.], CORAL);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let label = if m.prefs.tray {
            "恢复悬浮"
        } else if cfg!(windows) {
            "切至托盘"
        } else {
            "切至菜单栏"
        };
        if button(c, label, [127., 337., 106.]) {
            m.prefs.tray = !m.prefs.tray;
        }
        if button(c, "快捷键", [243., 337., 102.]) {
            m.nav.panel = Panel::Shortcuts;
            m.nav.scroll = 0;
        }
    }
    if button(c, "交互与特效", [177., 305., 120.]) {
        m.nav.panel = Panel::Extras;
    }
    c.icon("power", [37., 312., 16.], c.theme.dim);
    c.label("退出应用", [52., 312., 12., 90.], c.theme.dim);
    if c.hit([25., 299., 97., 26.]) {
        c.paint.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    c.fill([373., 298., 74., 28.], 14, c.ink(0.13));
    c.centered("完成", [410., 312., 13.], c.theme.text);
    if c.hit([373., 298., 74., 28.]) {
        m.show(if m.nav.previous == Page::Settings {
            Page::Home
        } else {
            m.nav.previous
        });
    }
    c.click
}
