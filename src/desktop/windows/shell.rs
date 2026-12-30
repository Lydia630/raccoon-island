//! Use the existing winit HWND and its message pump. The callback never
//! borrows the application model, even if Windows dispatches recursively.
use crate::model::Model;
use anyhow::{Result, ensure};
use eframe::egui::{Context, Pos2, pos2};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ptr::null,
    sync::mpsc::{self, Receiver, Sender},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::Threading::CreateMutexW,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 0x340;
const ICON_ID: u32 = 1;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

enum Event {
    Tray(&'static str),
    Shortcut(i32),
    Restart,
    Display,
    Deactivate,
}

struct Listener {
    tx: Sender<Event>,
    ctx: Context,
    restart: u32,
}

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

unsafe extern "system" fn receive(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let handled = LISTENER.with_borrow(|listener| {
        let Some(listener) = listener else {
            return false;
        };
        let event = match msg {
            CALLBACK => match lp as u32 & 0xffff {
                NIN_SELECT | KEY_SELECT => Event::Tray("main"),
                WM_CONTEXTMENU => Event::Tray("settings"),
                _ => return true,
            },
            WM_HOTKEY => Event::Shortcut(wp as i32),
            WM_ACTIVATEAPP if wp == 0 => Event::Deactivate,
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => Event::Display,
            _ if msg == listener.restart && msg != 0 => Event::Restart,
            _ => return false,
        };
        if listener.tx.send(event).is_ok() {
            listener.ctx.request_repaint();
        }
        matches!(msg, CALLBACK | WM_HOTKEY)
    });
    if handled {
        0
    } else {
        unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
    }
}

fn parse(binding: &str) -> Option<(u32, u32)> {
    let mut parts = binding.rsplit('+');
    let key = parts.next()?.as_bytes();
    if key.len() != 1 || !key[0].is_ascii_alphanumeric() {
        return None;
    }
    let mut mods = 0;
    for part in parts {
        let flag = match part {
            "Ctrl" => MOD_CONTROL,
            "Alt" => MOD_ALT,
            "Shift" => MOD_SHIFT,
            _ => return None,
        };
        if mods & flag != 0 {
            return None;
        }
        mods |= flag;
    }
    (mods != 0).then_some((mods | MOD_NOREPEAT, u32::from(key[0].to_ascii_uppercase())))
}

pub(super) struct Shell {
    hwnd: HWND,
    instance: HANDLE,
    rx: Receiver<Event>,
    requested: BTreeMap<String, String>,
    registered: BTreeMap<String, (i32, String)>,
    pub tray: bool,
    pub anchor: Option<Pos2>,
}

impl Shell {
    pub fn attach(hwnd: HWND, ctx: &Context) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        // winit owns the HWND. Register and remove the subclass on its UI thread.
        unsafe {
            let instance = CreateMutexW(null(), 0, w!("Local\\RaccoonIsland.Desktop"));
            ensure!(!instance.is_null(), "无法创建应用互斥锁");
            let duplicate = GetLastError() == ERROR_ALREADY_EXISTS;
            if duplicate || SetWindowSubclass(hwnd, Some(receive), CALLBACK as usize, 0) == 0 {
                CloseHandle(instance);
                anyhow::bail!(if duplicate {
                    "小浣熊灵动岛已在运行"
                } else {
                    "无法接收任务栏事件"
                });
            }
            let restart = RegisterWindowMessageW(w!("TaskbarCreated"));
            LISTENER.set(Some(Listener {
                tx,
                ctx: ctx.clone(),
                restart,
            }));
            Ok(Self {
                hwnd,
                instance,
                rx,
                requested: BTreeMap::new(),
                registered: BTreeMap::new(),
                tray: false,
                anchor: None,
            })
        }
    }

    fn icon(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        }
    }

    fn add_icon(&self) -> bool {
        let mut data = self.icon();
        data.uCallbackMessage = CALLBACK;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        let mut tip = [0u16; 128];
        for (slot, ch) in tip
            .iter_mut()
            .zip("小浣熊灵动岛 · 单击展开，右键设置".encode_utf16())
        {
            *slot = ch;
        }
        data.szTip = tip;
        unsafe {
            // Borrow winit's own icon; the window retains ownership.
            for icon in [ICON_SMALL2, ICON_SMALL, ICON_BIG] {
                data.hIcon = SendMessageW(self.hwnd, WM_GETICON, icon as usize, 0) as HICON;
                if !data.hIcon.is_null() {
                    break;
                }
            }
            if data.hIcon.is_null() || Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                return false;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            if Shell_NotifyIconW(NIM_SETVERSION, &data) == 0 {
                Shell_NotifyIconW(NIM_DELETE, &data);
                return false;
            }
        }
        true
    }

    fn icon_position(&self) -> Option<Pos2> {
        let icon = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        };
        let mut r = RECT::default();
        let result = unsafe { Shell_NotifyIconGetRect(&icon, &mut r) };
        (result >= 0 && r.right > r.left && r.bottom > r.top).then(|| {
            pos2(
                (r.left + r.right) as f32 / 2.,
                (r.top + r.bottom) as f32 / 2.,
            )
        })
    }

    fn bindings(&mut self, model: &mut Model) {
        if self.requested == model.prefs.hotkeys {
            return;
        }
        model.hotkey_errors.clear();
        self.registered.retain(|name, (id, _)| {
            let keep = model.prefs.hotkeys.contains_key(name);
            if !keep {
                unsafe {
                    UnregisterHotKey(self.hwnd, *id);
                }
            }
            keep
        });
        for (name, binding) in &model.prefs.hotkeys {
            if self
                .registered
                .get(name)
                .is_some_and(|(_, current)| current == binding)
            {
                continue;
            }
            let Some((mods, key)) = parse(binding) else {
                model
                    .hotkey_errors
                    .insert(name.clone(), "无效快捷键".into());
                continue;
            };
            let id = (1..0xc000).find(|id| !self.registered.values().any(|(used, _)| used == id));
            if let Some(id) = id
                && unsafe { RegisterHotKey(self.hwnd, id, mods, key) } != 0
            {
                if let Some((old, _)) = self.registered.insert(name.clone(), (id, binding.clone()))
                {
                    unsafe {
                        UnregisterHotKey(self.hwnd, old);
                    }
                }
            } else {
                model
                    .hotkey_errors
                    .insert(name.clone(), "快捷键已占用".into());
            }
        }
        self.requested.clone_from(&model.prefs.hotkeys);
    }

    pub fn drain(&mut self, model: &mut Model) -> bool {
        let mut refresh = false;
        while let Ok(event) = self.rx.try_recv() {
            refresh = true;
            let target = match event {
                Event::Deactivate => {
                    model.recording = None;
                    // Clicking the tray first activates Explorer. Let the ensuing
                    // tray action toggle the current panel exactly once.
                    let tray_click = self.tray
                        && super::pointer()
                            .zip(self.icon_position())
                            .is_some_and(|(p, icon)| p.distance(icon) < 32.);
                    let awaiting_permission = model.nav.page == crate::model::Page::Settings
                        && model.notification_available
                        && model.prefs.notifications
                        && !model.listening;
                    if !tray_click
                        && !awaiting_permission
                        && !model.nav.pinned
                        && model.desk.editing.is_none()
                    {
                        model.fold();
                    }
                    continue;
                }
                Event::Restart => {
                    self.tray = false;
                    continue;
                }
                Event::Display => {
                    if self.tray {
                        self.anchor = self.icon_position();
                    }
                    continue;
                }
                Event::Tray(target) => {
                    self.anchor = self.icon_position().or_else(super::pointer);
                    target
                }
                Event::Shortcut(id) => {
                    let Some((name, _)) = self.registered.iter().find(|(_, (key, _))| *key == id)
                    else {
                        continue;
                    };
                    name.as_str()
                }
            };
            model.activate(target);
            if model.nav.open {
                unsafe {
                    SetForegroundWindow(self.hwnd);
                }
            }
        }
        self.bindings(model);
        if self.tray != model.prefs.tray {
            refresh = true;
            if self.tray {
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &self.icon());
                }
                self.tray = false;
                self.anchor = None;
            } else if self.add_icon() {
                self.tray = true;
                self.anchor = self.icon_position();
            } else {
                model.prefs.tray = false;
                model.error = Some("任务栏图标不可用，已恢复悬浮模式".into());
            }
        }
        refresh
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        LISTENER.set(None);
        unsafe {
            RemoveWindowSubclass(self.hwnd, Some(receive), CALLBACK as usize);
            for (id, _) in self.registered.values() {
                UnregisterHotKey(self.hwnd, *id);
            }
            if self.tray {
                Shell_NotifyIconW(NIM_DELETE, &self.icon());
            }
            CloseHandle(self.instance);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_shortcuts() {
        assert_eq!(
            parse("Ctrl+Alt+F"),
            Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 70))
        );
        assert_eq!(
            parse("Ctrl+Shift+8"),
            Some((MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT, 56))
        );
        for invalid in ["", "A", "Ctrl+Ctrl+A", "Win+T", "Alt+F12", "Ctrl+あ"] {
            assert_eq!(parse(invalid), None);
        }
    }
}
