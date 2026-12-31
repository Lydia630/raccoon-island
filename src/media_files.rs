//! Only parse files explicitly chosen on the shelf. No remote lyrics or executable plugins.
use crate::{
    preferences::{Preferences, Spectrum},
    services::Track,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{fs, io::Read, path::Path};

fn read(path: &Path) -> Result<String> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut opts,
        rustix::fs::OFlags::NONBLOCK.bits() as i32,
    );
    let f = opts.read(true).open(path)?;
    ensure!(f.metadata()?.is_file(), "请选择普通文件");
    let mut text = String::new();
    f.take(1_048_577).read_to_string(&mut text)?;
    ensure!(text.len() <= 1_048_576, "文件超过 1 MB");
    Ok(text)
}
#[derive(Deserialize)]
struct Colors {
    paper: String,
    ink: String,
    accent: String,
}
#[derive(Deserialize)]
struct Style {
    style: Spectrum,
}
#[derive(Deserialize)]
struct Theme {
    colors: Option<Colors>,
    spectrum: Option<Style>,
}
fn rgb(s: &str) -> Result<[u8; 3]> {
    let digits = s.strip_prefix('#').context("颜色请使用 #RRGGBB")?;
    ensure!(
        digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()),
        "颜色无效"
    );
    let [_, r, g, b] = u32::from_str_radix(digits, 16)?.to_be_bytes();
    Ok([r, g, b])
}
pub fn apply(path: &Path, p: &mut Preferences) -> Result<&'static str> {
    let theme: Theme = serde_json::from_str(&read(path)?).context("无法解析样式")?;
    if let Some(c) = theme.colors {
        p.skin_override = Some([rgb(&c.paper)?, rgb(&c.ink)?, rgb(&c.accent)?]);
        return Ok("已应用配色，选择内置皮肤即可恢复");
    }
    if let Some(spectrum) = theme.spectrum {
        p.spectrum = spectrum.style;
        return Ok("已应用音乐律动样式");
    }
    bail!("仅支持岛仔主题配色或音乐律动样式")
}

fn stamp(tag: &str) -> Option<f64> {
    let (minute, second) = tag.split_once(':')?;
    let seconds = second.replace([',', ':'], ".").parse::<f64>().ok()?;
    if !(0.0..60.).contains(&seconds) {
        return None;
    }
    Some(minute.parse::<u32>().ok()? as f64 * 60. + seconds)
}
pub struct Lyrics {
    track: [String; 3],
    lines: Vec<(f64, String)>,
}
impl Lyrics {
    pub fn load(path: &Path, t: &Track) -> Result<Self> {
        let text = read(path)?;
        let mut lines = Vec::new();
        let mut offset = 0.;
        let mut bytes = 0;
        for line in text.trim_start_matches('\u{feff}').lines() {
            let mut s = line.trim();
            let mut times = Vec::new();
            while let Some((tag, tail)) = s.strip_prefix('[').and_then(|s| s.split_once(']')) {
                if let Some(time) = stamp(tag) {
                    times.push(time);
                } else if let Some(raw) = tag.strip_prefix("offset:") {
                    offset = f64::from(raw.parse::<i32>()?.clamp(-60000, 60000)) / 1000.;
                }
                s = tail;
            }
            bytes += times.len() * s.len();
            ensure!(
                bytes <= 2_097_152 && lines.len() + times.len() <= 5000 && s.len() <= 8192,
                "歌词过长"
            );
            lines.extend(times.into_iter().map(|time| (time, s.to_owned())));
        }
        ensure!(!lines.is_empty(), "没有找到带时间戳的歌词");
        for line in &mut lines {
            line.0 = (line.0 - offset).max(0.);
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(Self {
            track: [t.bus.clone(), t.title.clone(), t.artist.clone()],
            lines,
        })
    }
    pub fn matches(&self, t: &Track) -> bool {
        self.track[0] == t.bus && self.track[1] == t.title && self.track[2] == t.artist
    }
    pub fn next_change(&self, position: f64, rate: f64) -> f64 {
        if !rate.is_finite() || rate <= 0. {
            return 0.2;
        }
        let i = self.lines.partition_point(|(t, _)| *t <= position);
        self.lines
            .get(i)
            .map_or(f64::INFINITY, |(t, _)| (t - position) / rate)
    }
    pub fn current(&self, position: f64) -> Option<&str> {
        let i = self
            .lines
            .partition_point(|(t, _)| *t <= position)
            .checked_sub(1)?;
        let s = self.lines[i].1.trim();
        (!s.is_empty()).then_some(s)
    }
}
