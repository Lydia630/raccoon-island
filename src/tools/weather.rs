use super::*;
use crate::pages::open_path;
use anyhow::{Context, ensure};
use serde::de::DeserializeOwned;
use std::{path::Path, process::Command};

#[derive(Deserialize)]
struct Places {
    results: Option<Vec<Place>>,
}
#[derive(Deserialize)]
struct Place {
    name: String,
    latitude: f64,
    longitude: f64,
}
#[derive(Deserialize, Serialize)]
struct Current {
    temperature_2m: f32,
    apparent_temperature: f32,
    relative_humidity_2m: u8,
    wind_speed_10m: f32,
    weather_code: u8,
}
#[derive(Deserialize, Serialize)]
struct Daily {
    time: [NaiveDate; 7],
    weather_code: [u8; 7],
    temperature_2m_max: [f32; 7],
    temperature_2m_min: [f32; 7],
    precipitation_probability_max: [Option<u8>; 7],
    sunrise: [String; 7],
    sunset: [String; 7],
}
#[derive(Deserialize, Serialize)]
struct Report {
    current: Current,
    daily: Daily,
}
#[derive(Serialize, Deserialize)]
pub struct Forecast {
    query: String,
    name: String,
    updated: i64,
    report: Report,
}

fn fetch<T: DeserializeOwned>(url: &str, fields: &[String]) -> Result<T> {
    let mut cmd = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    cmd.args([
        "-q",
        "-fsS",
        "--max-time",
        "8",
        "--connect-timeout",
        "3",
        "--max-filesize",
        "262144",
        "--proto",
        "=https",
        "-G",
        url,
    ]);
    for field in fields {
        cmd.arg("--data-urlencode").arg(field);
    }
    let out = cmd.output().context("未安装 curl")?;
    ensure!(
        out.status.success() && out.stdout.len() <= 262144,
        "网络不可用，请稍后重试"
    );
    serde_json::from_slice(&out.stdout).context("天气数据不完整")
}
fn forecast(query: String) -> Result<Forecast> {
    let places: Places = fetch(
        "https://geocoding-api.open-meteo.com/v1/search",
        &[
            format!("name={query}"),
            "language=zh".into(),
            "count=1".into(),
        ],
    )?;
    let p = places
        .results
        .and_then(|v| v.into_iter().next())
        .context("找不到该城市")?;
    let report=fetch("https://api.open-meteo.com/v1/forecast",&[
        format!("latitude={}",p.latitude),format!("longitude={}",p.longitude),"timezone=auto".into(),"forecast_days=7".into(),
        "current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code".into(),
        "daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset".into()
    ])?;
    Ok(Forecast {
        query,
        name: p.name,
        report,
        updated: Local::now().timestamp(),
    })
}
pub fn request(desk: &mut Desk, ctx: &eframe::egui::Context, query: String) -> Result<()> {
    ensure!(!desk.forecast.busy(), "请等待当前查询完成");
    desk.forecast.run(ctx, move || forecast(query));
    Ok(())
}
fn condition(code: u8) -> &'static str {
    match code {
        0 => "晴",
        1 => "晴间多云",
        2 => "多云",
        3 => "阴",
        45 | 48 => "雾",
        51..=57 => "小雨",
        61..=67 => "雨",
        71..=77 | 85..=86 => "雪",
        80..=82 => "阵雨",
        95..=99 => "雷雨",
        _ => "未知",
    }
}
fn render(c: &Canvas<'_>, f: &Forecast) {
    let a = &f.report.current;
    let d = &f.report.daily;
    let hhmm = |s: &str| s.get(11..16).unwrap_or("—").to_owned();
    c.label(
        &format!(
            "{}   {:.0}°   {}",
            f.name,
            a.temperature_2m,
            condition(a.weather_code)
        ),
        [25., 111., 20., 245.],
        c.theme.text,
    );
    c.label(
        &format!(
            "日出 {}    日落 {}",
            hhmm(&d.sunrise[0]),
            hhmm(&d.sunset[0])
        ),
        [270., 111., 12., 184.],
        c.theme.dim,
    );
    c.label(
        &format!(
            "体感 {:.0}°    湿度 {}%    风速 {:.1} km/h",
            a.apparent_temperature, a.relative_humidity_2m, a.wind_speed_10m
        ),
        [26., 141., 13., 386.],
        c.theme.dim,
    );
    for i in 0..7 {
        let x = 52. + 61.5 * i as f32;
        c.fill([x - 28., 165., 56., 101.], 13, c.ink(0.073));
        c.centered(
            &d.time[i].format("%m/%d").to_string(),
            [x, 181., 12.],
            c.theme.dim,
        );
        c.centered(condition(d.weather_code[i]), [x, 205., 12.], c.theme.text);
        c.centered(
            &format!(
                "{:.0}/{:.0}°",
                d.temperature_2m_min[i], d.temperature_2m_max[i]
            ),
            [x, 229., 12.],
            c.theme.text,
        );
        if let Some(p) = d.precipitation_probability_max[i] {
            c.centered(&format!("{p}%"), [x, 250., 11.], c.theme.accent);
        }
    }
}
pub fn show(c: &Canvas<'_>, m: &mut Model) {
    if button(c, "选城市", [367., 68., 83.]) {
        editor::start(m, Weather, None, String::new());
        return;
    }
    let d = &mut m.desk;
    if c.hit([341., 271., 109., 26.]) {
        open_path(Path::new("https://open-meteo.com/"));
    }
    c.label("Open-Meteo", [357., 284., 12., 98.], c.theme.accent);
    if let Some(f) = &d.book.weather {
        render(c, f);
        let stale = Local::now().timestamp() - f.updated >= 900;
        if !d.forecast.busy()
            && (button(c, "刷新", [283., 68., 74.]) || (m.now >= d.weather_at && stale))
        {
            let query = f.query.clone();
            d.weather_at = m.now + 120.;
            d.forecast.run(c.paint.ctx(), move || forecast(query));
        }
    } else {
        empty(c, Weather, "选择城市后查询天气，不会自动定位");
    }
    let status = if d.forecast.busy() {
        "正在更新…".into()
    } else if let Some(err) = &d.forecast.error {
        format!("{err} · 未更新")
    } else {
        d.book
            .weather
            .as_ref()
            .and_then(|f| chrono::DateTime::from_timestamp(f.updated, 0))
            .map(|t| {
                t.with_timezone(&Local)
                    .format("更新于 %m/%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default()
    };
    c.label(&status, [26., 284., 12., 303.], c.theme.dim);
}
