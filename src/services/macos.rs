use super::*;
use anyhow::{Result, ensure};
use std::process::Command as Process;

pub(super) fn battery() -> Option<Battery> {
    let output = Process::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output()
        .ok()?;
    let info = String::from_utf8_lossy(&output.stdout);
    let line = info.lines().find(|line| line.contains('%'))?;
    let percent = line
        .split_once('%')?
        .0
        .split_whitespace()
        .last()?
        .parse::<u8>()
        .ok()?;
    (percent <= 100).then_some(Battery {
        percent,
        discharging: line.contains("discharging"),
    })
}

// JXA is invoked only after explicit consent in the music page. Never interpolate
// track metadata or user-supplied strings into a script.
fn player(control: Option<Control>) -> Result<Option<Track>> {
    let (target, action) = if let Some(c) = control {
        let target = match c.bus.as_str() {
            "Music" => "Music",
            "Spotify" => "Spotify",
            _ => anyhow::bail!("未知播放器"),
        };
        let action = match c.command {
            Command::Previous => "app.previousTrack()".into(),
            Command::PlayPause => "app.playpause()".into(),
            Command::Next => "app.nextTrack()".into(),
            Command::Seek(delta) => format!(
                "app.playerPosition = Math.max(0, app.playerPosition() + ({}))",
                delta as f64 / 1e6
            ),
        };
        (target, action)
    } else {
        ("", String::new())
    };
    let script = format!(
        r#"
    function run() {{
        let result = null;
        for (const name of ["Music", "Spotify"]) {{
            let app;
            try {{ app = Application(name); }} catch (_) {{ continue; }}
            if (!app.running()) continue;
            if (name === "{target}") {{ {action} }}
            const state = app.playerState();
            if (state === "stopped") continue;
            const item = app.currentTrack();
            const track = {{bus: name, title: item.name(), artist: item.artist(),
                playing: state === "playing", base: app.playerPosition(),
                length: item.duration() / (name === "Spotify" ? 1000 : 1)}};
            if (track.playing) return JSON.stringify(track);
            result = track;
        }}
        return JSON.stringify(result);
    }}"#
    );
    let output = Process::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", &script])
        .output()?;
    ensure!(
        output.status.success(),
        "请在系统设置的「隐私与安全性 → 自动化」中允许访问播放器"
    );
    #[derive(serde::Deserialize)]
    struct Song {
        bus: String,
        title: String,
        artist: String,
        playing: bool,
        length: f64,
        base: f64,
    }
    Ok(
        serde_json::from_slice::<Option<Song>>(&output.stdout)?.map(|s| Track {
            bus: s.bus,
            title: clean(&s.title),
            artist: clean(&s.artist),
            playing: s.playing,
            length: s.length,
            base: s.base,
            rate: 1.,
            at: Instant::now(),
        }),
    )
}

pub(super) fn watch_music(
    out: Events,
    commands: Receiver<MediaRequest>,
    _: SyncSender<MediaRequest>,
) -> Result<()> {
    let mut previous = None;
    loop {
        // No periodic process or wakeups until the user explicitly connects.
        let incoming = if previous.is_some() {
            commands.recv_timeout(Duration::from_secs(4))
        } else {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let command = match incoming {
            Ok(MediaRequest::Control(c)) => Some(c),
            Ok(MediaRequest::Connect) | Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let song = match player(command) {
            Ok(song) => {
                if song.is_none() && previous.is_none() {
                    out.send(Event::Notice(Alert::new(
                        Source::System,
                        "music",
                        "未发现歌曲",
                        "请先在 Music 或 Spotify 中播放歌曲，再连接。",
                    )));
                }
                song
            }
            Err(e) => {
                out.send(Event::Notice(Alert::new(
                    Source::System,
                    "music",
                    "无法连接播放器",
                    &clean(&e.to_string()),
                )));
                None
            }
        };
        if !same_track(previous.as_ref(), song.as_ref()) {
            previous = song.clone();
            out.send(Event::Song(song));
        }
    }
    Ok(())
}
