use crate::{
    alerts::Alert,
    art::{CORAL, Canvas},
    model::{Model, Page},
    tools::{self, Kind, button},
};
use eframe::egui::{Context, Event, Key, Modifiers};
use std::collections::BTreeMap;

const PAGES: [(&str, &str, Page); 7] = [
    ("home", "此刻", Page::Home),
    ("music", "音乐", Page::Music),
    ("focus", "专注", Page::Focus),
    ("inbox", "消息", Page::Inbox),
    ("shelf", "置物", Page::Shelf),
    ("settings", "设置", Page::Settings),
    ("tools", "工作台", Page::Tools),
];

fn tool_id(k: Kind) -> String {
    format!("tool.{k:?}")
}
fn binding(key: Key, mods: Modifiers) -> Option<String> {
    let name = key.name();
    if mods.mac_cmd
        || !(mods.ctrl || mods.alt)
        || name.len() != 1
        || !name.as_bytes()[0].is_ascii_alphanumeric()
    {
        return None;
    }
    Some(format!(
        "{}{}{}{}",
        if mods.ctrl { "Ctrl+" } else { "" },
        if mods.alt { "Alt+" } else { "" },
        if mods.shift { "Shift+" } else { "" },
        name.to_ascii_uppercase()
    ))
}

impl Model {
    // Leave disabled targets in settings, but release their system registrations.
    pub fn with_active_bindings(&mut self, dispatch: impl FnOnce(&mut Self)) {
        let change = self.pending_binding.take().map(|(id, value)| {
            let old = self.prefs.hotkeys.insert(id.clone(), value);
            (id, old)
        });
        if self.prefs.hotkeys.is_empty() {
            return dispatch(self);
        }
        let mut inactive = BTreeMap::new();
        if self.recording.is_some() {
            inactive = std::mem::take(&mut self.prefs.hotkeys);
        } else {
            for (k, _) in tools::targets().filter(|(k, _)| !self.desk.enabled(*k)) {
                let id = tool_id(k);
                if let Some(v) = self.prefs.hotkeys.remove(&id) {
                    inactive.insert(id, v);
                }
            }
            self.prefs.hotkeys.retain(|id, v| {
                if let Some(name) = id.strip_prefix("reminder.")
                    && self.plugins.find(name).is_none()
                {
                    inactive.insert(id.clone(), v.clone());
                    return false;
                }
                true
            });
        }
        dispatch(self);
        self.prefs.hotkeys.append(&mut inactive);
        if let Some((id, old)) = change
            && let Some(err) = self.hotkey_errors.get(&id)
        {
            self.error = Some(format!("{err}，已保留原设置"));
            if let Some(value) = old {
                self.prefs.hotkeys.insert(id, value);
            } else {
                self.prefs.hotkeys.remove(&id);
            }
        }
    }

    pub fn activate(&mut self, id: &str) {
        if self.desk.editing.is_some() || self.recording.is_some() {
            return;
        }
        if let Some(name) = id.strip_prefix("reminder.") {
            if let Some(r) = self.plugins.find(name) {
                self.alerts.dismiss();
                self.alerts.push(Alert::reminder(&r.plugin));
            }
            return;
        }
        let tool = tools::targets()
            .find(|(k, _)| tool_id(*k) == id)
            .map(|(k, _)| k);
        let page = if id == "main" {
            self.nav.page
        } else if let Some(k) = tool {
            if !self.desk.enabled(k) {
                return;
            }
            Page::Tools
        } else if let Some((_, _, p)) = PAGES.iter().find(|(key, _, _)| *key == id) {
            *p
        } else {
            return;
        };
        if self.nav.open
            && (id == "main"
                || (self.nav.page == page && (page != Page::Tools || self.desk.selected == tool)))
        {
            self.fold();
            return;
        }
        if page == Page::Tools && id != "main" {
            tools::open(self, tool);
        } else {
            self.show(page);
        }
        self.nav.explicit = true;
    }

    pub fn capture(&mut self, ctx: &Context) {
        let Some(id) = self.recording.clone() else {
            return;
        };
        let event = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = event else { return };
        if key == Key::Escape {
            self.recording = None;
            ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Escape);
            });
            self.error = None;
            ctx.request_repaint();
            return;
        }
        let Some(value) = binding(key, mods) else {
            self.error = Some("请使用修饰键与字母或数字".into());
            return;
        };
        if self
            .prefs
            .hotkeys
            .iter()
            .any(|(k, v)| *k != id && v == &value)
        {
            self.error = Some("此组合已分配给其他插件".into());
            return;
        }
        self.pending_binding = Some((id, value));
        self.recording = None;
        self.error = None;
        ctx.request_repaint();
    }
}

pub fn settings(c: &Canvas<'_>, m: &mut Model) {
    let mut rows = vec![("main".to_owned(), "主面板".to_owned())];
    rows.extend(
        PAGES
            .iter()
            .map(|(id, label, _)| (id.to_string(), label.to_string())),
    );
    rows.extend(tools::targets().map(|(k, label)| (tool_id(k), label.to_string())));
    rows.extend(m.plugins.entries.iter().map(|r| {
        (
            format!("reminder.{}", r.plugin.id),
            format!("预览 · {}", r.plugin.name),
        )
    }));
    let last = rows.len().saturating_sub(4);
    m.nav.scroll = m.nav.scroll.min(last);
    for (row, (id, title)) in rows.iter().skip(m.nav.scroll).take(4).enumerate() {
        let y = 113. + row as f32 * 40.;
        let capture = m.recording.as_ref() == Some(id);
        c.label(title, [25., y, 14., 140.], c.theme.text);
        let value = m.prefs.hotkeys.get(id).map_or("点击录制", String::as_str);
        if button(
            c,
            if capture { "按下组合键…" } else { value },
            [167., y, 169.],
        ) {
            m.recording = (!capture).then(|| id.clone());
            m.error = None;
        }
        if m.hotkey_errors.contains_key(id) {
            c.label("冲突", [342., y, 12., 38.], CORAL);
        }
        if button(c, "清除", [385., y, 62.]) {
            m.prefs.hotkeys.remove(id);
            m.recording = None;
            m.error = None;
        }
    }
    c.label(
        "Ctrl 或 Alt + 字母或数字 · 可加 Shift · Esc 取消",
        [25., 268., 12., 314.],
        c.theme.dim,
    );
    if c.tool("back", [371., 268.], c.theme.dim) {
        m.nav.scroll = m.nav.scroll.saturating_sub(4);
    }
    if c.tool("arrow", [422., 268.], c.theme.dim) {
        m.nav.scroll = (m.nav.scroll + 4).min(last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_format() {
        assert_eq!(
            binding(Key::F, Modifiers::CTRL | Modifiers::ALT).as_deref(),
            Some("Ctrl+Alt+F")
        );
        assert_eq!(
            binding(Key::Num4, Modifiers::CTRL | Modifiers::SHIFT).as_deref(),
            Some("Ctrl+Shift+4")
        );
        assert_eq!(binding(Key::F12, Modifiers::CTRL), None);
        assert_eq!(binding(Key::A, Modifiers::NONE), None);
    }
    #[test]
    fn unique_tools() {
        let ids: std::collections::BTreeSet<_> =
            tools::targets().map(|(k, _)| tool_id(k)).collect();
        assert_eq!(ids.len(), 18);
    }
}
