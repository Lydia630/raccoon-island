use super::*;
#[cfg(target_os = "linux")]
use anyhow::ensure;
#[cfg(target_os = "linux")]
use std::{
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
#[cfg(target_os = "linux")]
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::*,
    },
    rust_connection::RustConnection,
};

#[cfg(target_os = "linux")]
x11rb::atom_manager! {Names:Atoms{
    CLIPBOARD,TARGETS,UTF8_STRING,
    SECRET:b"x-kde-passwordManagerHint",
    PRIVATE:b"x-kde-onlyReplaceEmpty",
    MIME:b"text/plain;charset=utf-8",
    _RACCOON_ISLAND_TEXT,
}}
#[cfg(target_os = "linux")]
struct Subscription {
    conn: Arc<RustConnection>,
    win: Window,
    texts: mpsc::Receiver<String>,
}
#[cfg(target_os = "linux")]
impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.win);
        let _ = self.conn.flush();
    }
}
#[cfg(target_os = "linux")]
impl Subscription {
    fn new(ctx: eframe::egui::Context) -> Result<Self> {
        let (conn, i) = x11rb::connect(None)?;
        let conn = Arc::new(conn);
        let win = conn.generate_id()?;
        let names = Names::new(conn.as_ref())?.reply()?;
        let root = conn.setup().roots[i].root;
        conn.create_window(
            0,
            win,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
        )?
        .check()?;
        conn.xfixes_query_version(5, 0)?.reply()?;
        conn.xfixes_select_selection_input(
            win,
            names.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?
        .check()?;
        let (tx, texts) = mpsc::sync_channel(8);
        let reader = conn.clone();
        thread::spawn(move || {
            let mut request = None;
            while let Ok(event) = reader.wait_for_event() {
                match event {
                    Event::DestroyNotify(_) => break,
                    Event::XfixesSelectionNotify(e) if e.owner != 0 => {
                        let read = Request {
                            owner: e.owner,
                            stamp: e.timestamp,
                            started: Instant::now(),
                            target: names.TARGETS,
                        };
                        if read.convert(&reader, win, &names).is_ok() {
                            request = Some(read);
                        }
                    }
                    Event::SelectionNotify(e) if let Some(r) = &mut request => {
                        if let Ok(Some(s)) = r.read(&reader, e, &names)
                            && tx.try_send(s).is_ok()
                        {
                            ctx.request_repaint();
                            request = None;
                        }
                    }
                    _ => {}
                }
            }
        });
        Ok(Self { conn, win, texts })
    }
}
#[cfg(target_os = "linux")]
struct Request {
    owner: Window,
    stamp: Timestamp,
    started: Instant,
    target: Atom,
}
#[cfg(target_os = "linux")]
impl Request {
    fn convert(&self, c: &RustConnection, win: Window, a: &Names) -> Result<()> {
        c.convert_selection(
            win,
            a.CLIPBOARD,
            self.target,
            a._RACCOON_ISLAND_TEXT,
            self.stamp,
        )?;
        c.flush()?;
        Ok(())
    }
    fn read(
        &mut self,
        c: &RustConnection,
        e: SelectionNotifyEvent,
        a: &Names,
    ) -> Result<Option<String>> {
        if e.time != self.stamp
            || e.selection != a.CLIPBOARD
            || e.target != self.target
            || e.property != a._RACCOON_ISLAND_TEXT
            || self.started.elapsed() > Duration::from_secs(2)
            || c.get_selection_owner(a.CLIPBOARD)?.reply()?.owner != self.owner
        {
            return Ok(None);
        }
        let prop = c
            .get_property(true, e.requestor, e.property, AtomEnum::ANY, 0, 65536)?
            .reply()?;
        ensure!(prop.bytes_after == 0, "剪贴板内容过长");
        if e.target == a.TARGETS {
            let Some(targets) = prop.value32() else {
                return Ok(None);
            };
            let targets: Vec<_> = targets.collect();
            if targets.contains(&a.SECRET) || targets.contains(&a.PRIVATE) {
                return Ok(None);
            }
            let Some(target) = [a.UTF8_STRING, a.MIME]
                .into_iter()
                .find(|t| targets.contains(t))
            else {
                return Ok(None);
            };
            self.target = target;
            self.convert(c, e.requestor, a)?;
            return Ok(None);
        }
        if prop.type_ != self.target || prop.format != 8 {
            return Ok(None);
        }
        let s = String::from_utf8(prop.value)?;
        Ok((!s.trim().is_empty() && !s.contains('\0')).then_some(s))
    }
}

#[cfg(windows)]
#[path = "clipboard/windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "clipboard/macos.rs"]
mod native;
#[cfg(not(target_os = "linux"))]
use native::Subscription;

#[derive(Default)]
pub struct History {
    sub: Option<Subscription>,
    lines: Vec<(String, bool)>,
}
impl History {
    pub fn len(&self) -> usize {
        self.lines.len()
    }
    pub fn clear(&mut self) {
        self.lines.clear();
    }
    pub fn sync(&mut self, enabled: bool, ctx: &eframe::egui::Context) -> Result<()> {
        if !enabled {
            self.sub = None;
            return Ok(());
        }
        if self.sub.is_none() {
            self.sub = Some(Subscription::new(ctx.clone())?);
        }
        let sub = self.sub.as_ref().unwrap();
        while let Ok(s) = sub.texts.try_recv() {
            if self.lines.iter().any(|(v, p)| *p && *v == s) {
                continue;
            }
            self.lines.retain(|(v, _)| *v != s);
            let pos = self.lines.partition_point(|(_, pin)| *pin);
            self.lines.insert(pos, (s, false));
            self.lines.truncate(30);
        }
        Ok(())
    }
}
pub fn show(c: &Canvas<'_>, m: &mut Model) {
    let enabled = m.desk.book.record_clips;
    if button(
        c,
        if enabled { "停用" } else { "开启记录" },
        [359., 68., 91.],
    ) {
        m.desk.book.record_clips = !enabled;
        m.desk.dirty = true;
        if enabled {
            m.desk.clips.clear();
        }
        return;
    }
    if !enabled {
        empty(c, Clips, "仅记录开启后复制的文字，停用或退出即清空");
        return;
    }
    if button(c, "清空", [172., 68., 66.]) {
        m.desk.clips.clear();
    }
    let len = m.desk.clips.len();
    if len == 0 {
        empty(c, Clips, "等待复制 · 最多保留 30 条，仅本次会话");
    }
    for (j, i) in pager(c, m, len, 4).enumerate() {
        let lines = &mut m.desk.clips.lines;
        let (text, pin) = &lines[i];
        let y = 117. + j as f32 * 52.;
        c.fill([24., y - 23., 426., 46.], 14, c.ink(0.067));
        c.label(
            &text
                .chars()
                .take(100)
                .collect::<String>()
                .replace(['\n', '\r'], " "),
            [40., y, 14., 310.],
            c.theme.text,
        );
        if c.hit([26., y - 21., 330., 42.]) {
            copy(c, text);
            m.desk.status = Some("已复制".into());
            return;
        }
        if c.tool(
            "pin",
            [380., y],
            if *pin { c.theme.accent } else { c.theme.dim },
        ) {
            lines[i].1 = !*pin;
            lines.sort_by_key(|(_, p)| !*p);
            return;
        }
        if c.tool("close", [427., y], c.theme.dim) {
            lines.remove(i);
            return;
        }
    }
}
