use super::*;
use anyhow::{Context, ensure};
#[cfg(target_os = "linux")]
use dbus::{
    arg::prop_cast,
    blocking::{Connection, stdintf::org_freedesktop_dbus::ObjectManager},
};
use eframe::egui;
use std::{sync::mpsc, thread, time::Instant};

#[cfg(target_os = "linux")]
use std::{
    io::{BufRead, BufReader},
    process::Command,
    time::Duration,
};

#[cfg(windows)]
#[path = "linux/windows.rs"]
mod native;
#[cfg(target_os = "macos")]
#[path = "linux/macos.rs"]
mod native;
#[cfg(not(target_os = "linux"))]
use native::{bluetooth, volume};

pub struct Job<T> {
    rx: Option<mpsc::Receiver<Result<T>>>,
    pub error: Option<String>,
}
impl<T> Default for Job<T> {
    fn default() -> Self {
        Self {
            rx: None,
            error: None,
        }
    }
}
impl<T: Send + 'static> Job<T> {
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    pub fn run(&mut self, ctx: &egui::Context, f: impl FnOnce() -> Result<T> + Send + 'static) {
        if self.busy() {
            return;
        }
        let (ctx, (tx, rx)) = (ctx.clone(), mpsc::channel());
        self.rx = Some(rx);
        self.error = None;
        thread::spawn(move || {
            if tx.send(f()).is_ok() {
                ctx.request_repaint();
            }
        });
    }
    pub fn take(&mut self) -> Option<T> {
        let reply = self.rx.as_ref()?.try_recv();
        if matches!(reply, Err(mpsc::TryRecvError::Empty)) {
            return None;
        }
        self.rx = None;
        match reply {
            Ok(Ok(payload)) => Some(payload),
            Ok(Err(e)) => {
                self.error = Some(e.to_string());
                None
            }
            Err(_) => {
                self.error = Some("服务已停止".into());
                None
            }
        }
    }
}
#[derive(Default)]
pub struct System {
    pub refresh_at: f64,
    audio: Job<(u32, bool)>,
    volume: Option<(u32, bool)>,
    devices: Job<Vec<(String, Option<u8>)>>,
    connected: Vec<(String, Option<u8>)>,
    stat: Job<Sample>,
    sample: Option<Sample>,
    rates: Option<[f64; 3]>,
}

#[cfg(target_os = "linux")]
fn bluetooth() -> Result<Vec<(String, Option<u8>)>> {
    let conn = Connection::new_system()?;
    let objects = conn
        .with_proxy("org.bluez", "/", Duration::from_secs(2))
        .get_managed_objects()
        .context("未连接蓝牙服务")?;
    let mut connected: Vec<_> = objects
        .values()
        .filter_map(|dev| {
            let props = dev.get("org.bluez.Device1")?;
            if !*prop_cast::<bool>(props, "Connected")? {
                return None;
            }
            let name = prop_cast::<String>(props, "Alias").or_else(|| prop_cast(props, "Name"))?;
            let percent = dev
                .get("org.bluez.Battery1")
                .and_then(|p| prop_cast::<u8>(p, "Percentage"))
                .copied()
                .filter(|n| *n <= 100);
            Some((name.clone(), percent))
        })
        .collect();
    connected.sort();
    Ok(connected)
}
pub fn devices(c: &Canvas<'_>, m: &mut Model) {
    let s = &mut m.desk.system;
    if let Some(devices) = s.devices.take() {
        s.connected = devices;
    }
    if m.now >= s.refresh_at || button(c, "刷新", [367., 68., 83.]) {
        s.devices.run(c.paint.ctx(), bluetooth);
        // macOS system_profiler starts a process and can take several seconds.
        s.refresh_at = m.now + if cfg!(target_os = "macos") { 30. } else { 5. };
    }
    if let Some(err) = &s.devices.error {
        empty(c, Devices, err);
        return;
    }
    let len = s.connected.len();
    if len == 0 {
        empty(
            c,
            Devices,
            if s.devices.busy() {
                "正在查询蓝牙设备"
            } else {
                "没有已连接的蓝牙设备"
            },
        );
        return;
    }
    for (i, n) in pager(c, m, len, 4).enumerate() {
        let (name, battery) = &m.desk.system.connected[n];
        let y = 117. + i as f32 * 52.;
        c.fill([24., y - 23., 426., 46.], 14, c.ink(0.065));
        c.icon("bt", [49., y, 20.], c.theme.accent);
        c.label(name, [70., y, 14., 219.], c.theme.text);
        if let Some(p) = battery {
            c.bar([300., y, 72.], *p as f32 / 100., false);
            c.label(&format!("{p}%"), [390., y, 13., 54.], c.theme.accent);
        } else {
            c.label("电量未知", [363., y, 13., 84.], c.theme.dim);
        }
    }
}

#[cfg(target_os = "linux")]
fn audio_command(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new("timeout")
        .args(["3", program])
        .args(args)
        .env("LC_ALL", "C")
        .output()?;
    ensure!(
        output.status.success(),
        "无法访问音频服务，请检查 {program}"
    );
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(target_os = "linux")]
const PULSE_SINK: &str = "@DEFAULT_SINK@";

#[cfg(target_os = "linux")]
fn pulse_levels() -> Result<(u32, Vec<u32>)> {
    let volume = audio_command("pactl", &["get-sink-volume", PULSE_SINK])?;
    let channels = volume
        .split_whitespace()
        .filter_map(|part| part.strip_suffix('%'))
        .map(str::parse)
        .collect::<Result<Vec<u32>, _>>()?;
    let peak = *channels.iter().max().context("无法读取音量")?;
    Ok((peak, channels))
}

#[cfg(target_os = "linux")]
fn pulse_volume(level: Option<&str>) -> Result<(u32, bool)> {
    match level {
        Some("toggle") => {
            audio_command("pactl", &["set-sink-mute", PULSE_SINK, "toggle"])?;
        }
        Some(value) => {
            // A single percentage in pactl would reset the left/right balance.
            let (peak, channels) = pulse_levels()?;
            let peak = u64::from(peak);
            let target = value
                .strip_suffix('%')
                .context("无效音量")?
                .parse::<u64>()?;
            let levels: Vec<_> = channels
                .iter()
                .map(|&channel| {
                    let scaled = (u64::from(channel) * target + peak / 2)
                        .checked_div(peak)
                        .unwrap_or(target);
                    format!("{scaled}%")
                })
                .collect();
            let mut args = vec!["set-sink-volume", PULSE_SINK];
            args.extend(levels.iter().map(String::as_str));
            audio_command("pactl", &args)?;
        }
        None => {}
    }
    let (percent, _) = pulse_levels()?;
    let mute = audio_command("pactl", &["get-sink-mute", PULSE_SINK])?;
    let muted = match mute.trim() {
        "Mute: yes" => true,
        "Mute: no" => false,
        _ => anyhow::bail!("无法读取静音状态"),
    };
    Ok((percent, muted))
}

#[cfg(target_os = "linux")]
fn volume(level: Option<&str>) -> Result<(u32, bool)> {
    // Linyaps exposes the PulseAudio socket without a direct PipeWire mount.
    if std::env::var_os("LINGLONG_APPID").is_some() {
        return pulse_volume(level);
    }
    const SINK: &str = "@DEFAULT_AUDIO_SINK@";
    if let Some(v) = level {
        let cmd = if v == "toggle" {
            "set-mute"
        } else {
            "set-volume"
        };
        audio_command("wpctl", &[cmd, SINK, v])?;
    }
    let state = audio_command("wpctl", &["get-volume", SINK])?;
    let v = state
        .split_whitespace()
        .nth(1)
        .context("无法读取音量")?
        .parse::<f32>()?;
    Ok(((v * 100.).round() as u32, state.contains("[MUTED]")))
}
pub fn audio(c: &Canvas<'_>, m: &mut Model) {
    let s = &mut m.desk.system;
    if let Some(v) = s.audio.take() {
        s.volume = Some(v);
    }
    if s.audio.error.is_some() {
        s.volume = None;
    }
    if let Some((level, muted)) = s.volume {
        c.icon("volume", [237., 120., 32.], c.theme.accent);
        c.centered(&format!("{level}%"), [237., 168., 34.], c.theme.text);
        c.bar([59., 210., 356.], level as f32 / 100., true);
        if s.audio.busy() {
            c.centered("正在更新…", [237., 255., 14.], c.theme.dim);
            return;
        }
        let mut change = None;
        if c.hit([54., 197., 366., 26.]) {
            let n = ((c.cursor.unwrap().x - c.origin.x - 59.) / 356. * 100.)
                .round()
                .clamp(0., 100.);
            change = Some(format!("{n}%"));
        }
        if button(c, "− 5%", [49., 255., 102.]) {
            change = Some(format!("{}%", level.saturating_sub(5)));
        }
        if button(c, "+ 5%", [323., 255., 102.]) {
            change = Some(format!("{}%", (level + 5).min(100)));
        }
        if button(
            c,
            if muted { "取消静音" } else { "静音" },
            [166., 255., 142.],
        ) {
            change = Some("toggle".to_string());
        }
        if let Some(cmd) = change {
            s.audio.run(c.paint.ctx(), move || volume(Some(&cmd)));
        }
    } else {
        empty(
            c,
            Audio,
            s.audio.error.as_deref().unwrap_or("正在读取系统音量"),
        );
    }
    if m.now >= s.refresh_at {
        s.audio.run(c.paint.ctx(), || volume(None));
        s.refresh_at = m.now + 5.;
    }
}

struct Sample {
    at: Instant,
    total: u64,
    idle: u64,
    memory: f64,
    disk: f64,
    rx: u64,
    tx: u64,
}
impl Sample {
    #[cfg(target_os = "linux")]
    fn read() -> Result<Self> {
        let mut stat = String::new();
        BufReader::with_capacity(256, fs::File::open("/proc/stat")?).read_line(&mut stat)?;
        let cpu: Vec<u64> = stat
            .split_whitespace()
            .skip(1)
            .take(8)
            .map(str::parse)
            .collect::<Result<_, _>>()?;
        ensure!(cpu.len() >= 5, "CPU 计数不完整");
        let mem = fs::read_to_string("/proc/meminfo")?;
        let kb = |key: &str| {
            mem.lines()
                .find(|l| l.starts_with(key))?
                .split_whitespace()
                .nth(1)?
                .parse::<f64>()
                .ok()
        };
        let memory = 1.
            - kb("MemAvailable:").context("内存信息不可用")?
                / kb("MemTotal:").context("内存信息不可用")?;
        let disk = rustix::fs::statvfs("/")?;
        let mut rx = 0;
        let mut tx = 0;
        for (iface, line) in fs::read_to_string("/proc/net/dev")?
            .lines()
            .filter_map(|line| line.split_once(':'))
        {
            if iface.trim() == "lo" {
                continue;
            }
            let mut fields = line.split_whitespace();
            rx += fields.next().context("网卡计数不可用")?.parse::<u64>()?;
            tx += fields.nth(7).context("网卡计数不可用")?.parse::<u64>()?;
        }
        Ok(Self {
            at: Instant::now(),
            total: cpu.iter().sum(),
            idle: cpu[3] + cpu[4],
            memory,
            disk: 1. - disk.f_bavail as f64 / disk.f_blocks.max(1) as f64,
            rx,
            tx,
        })
    }
    fn since(&self, old: &Self) -> [f64; 3] {
        let dt = (self.at - old.at).as_secs_f64().max(0.001) * 1024.;
        let total = self.total.saturating_sub(old.total).max(1);
        let idle = self.idle.saturating_sub(old.idle).min(total);
        [
            1. - idle as f64 / total as f64,
            self.rx.saturating_sub(old.rx) as f64 / dt,
            self.tx.saturating_sub(old.tx) as f64 / dt,
        ]
    }
}
pub fn metrics(c: &Canvas<'_>, m: &mut Model) {
    let s = &mut m.desk.system;
    if let Some(sample) = s.stat.take() {
        s.rates = s.sample.as_ref().map(|prev| sample.since(prev));
        s.sample = Some(sample);
    }
    if m.now >= s.refresh_at {
        s.stat.run(c.paint.ctx(), Sample::read);
        s.refresh_at = m.now + 0.9;
    }
    let Some(sample) = &s.sample else {
        empty(c, Metrics, s.stat.error.as_deref().unwrap_or("正在采样"));
        return;
    };
    let [cpu, rx, tx] = s.rates.unwrap_or_default();
    for (i, (label, v)) in [
        ("CPU", cpu),
        ("内存", sample.memory),
        ("系统盘", sample.disk),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 24. + 144. * i as f32;
        c.fill([x, 97., 138., 104.], 16, c.ink(0.065));
        c.label(label, [x + 14., 119., 13., 110.], c.theme.dim);
        let pct = if i == 0 && s.rates.is_none() {
            "—".into()
        } else {
            format!("{:.1}%", v * 100.)
        };
        c.label(&pct, [x + 14., 153., 24., 116.], c.theme.text);
        c.bar([x + 14., 184., 110.], v as f32, false);
    }
    for (i, (label, v)) in [("下载", rx), ("上传", tx)].into_iter().enumerate() {
        let x = 24. + 216. * i as f32;
        c.fill([x, 213., 210., 73.], 16, c.ink(0.065));
        c.label(label, [x + 15., 232., 13., 70.], c.theme.dim);
        c.label(
            &format!("{v:.1} KiB/s"),
            [x + 15., 261., 19., 175.],
            c.theme.accent,
        );
    }
}
