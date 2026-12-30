use anyhow::{Context, Result};
use std::{sync::mpsc, thread, time::Duration};
use windows::{
    Win32::{
        Foundation::{HGLOBAL, HWND, LPARAM, WPARAM},
        System::{
            DataExchange::{
                AddClipboardFormatListener, CloseClipboard, GetClipboardData,
                IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
                RemoveClipboardFormatListener,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetMessageW, HWND_MESSAGE, MSG, PostMessageW,
            WM_CLIPBOARDUPDATE, WM_CLOSE,
        },
    },
    core::w,
};

pub(super) struct Subscription {
    window: isize,
    pub(super) texts: mpsc::Receiver<String>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(HWND(self.window as _), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

impl Subscription {
    pub(super) fn new(ctx: eframe::egui::Context) -> Result<Self> {
        let (tx, texts) = mpsc::sync_channel(8);
        let (ready, startup) = mpsc::channel();
        thread::spawn(move || unsafe {
            // The standard STATIC class suffices because we consume posted updates in GetMessage.
            let Ok(window) = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                None,
                Default::default(),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            ) else {
                return;
            };
            let excluded = [
                RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
                RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")),
                RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
            ];
            if !excluded.contains(&0) && AddClipboardFormatListener(window).is_ok() {
                if ready.send(window.0 as isize).is_ok() {
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, window, 0, 0).0 > 0 {
                        match msg.message {
                            WM_CLOSE => break,
                            WM_CLIPBOARDUPDATE => {
                                if let Some(text) = read_text(&excluded)
                                    && tx.try_send(text).is_ok()
                                {
                                    ctx.request_repaint();
                                }
                            }
                            _ => {}
                        }
                    }
                }
                let _ = RemoveClipboardFormatListener(window);
            }
            let _ = DestroyWindow(window);
        });
        let window = startup
            .recv_timeout(Duration::from_secs(2))
            .context("无法监听剪贴板")?;
        Ok(Self { window, texts })
    }
}

fn read_text(excluded: &[u32]) -> Option<String> {
    // Prefer skipping an item over storing data whose history permissions are ambiguous.
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            if excluded
                .iter()
                .any(|&id| IsClipboardFormatAvailable(id).is_ok())
            {
                return None;
            }
            let handle = HGLOBAL(GetClipboardData(CF_UNICODETEXT).ok()?.0);
            let bytes = GlobalSize(handle);
            if !(2..=262_144).contains(&bytes) {
                return None;
            }
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(ptr, bytes / 2);
            let value = units
                .iter()
                .position(|&c| c == 0)
                .and_then(|len| String::from_utf16(&units[..len]).ok());
            let _ = GlobalUnlock(handle);
            value.filter(|s| !s.trim().is_empty())
        })();
        let _ = CloseClipboard();
        text
    }
}
