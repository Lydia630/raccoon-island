use super::*;
use anyhow::{Result, ensure};
use windows::{
    Foundation::{EventRegistrationToken, TypedEventHandler},
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::{
        Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
};

// Run only on fresh worker threads. Drop the apartment after its WinRT objects.
pub(crate) fn with_runtime<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let _runtime = Apartment;
    f()
}

pub(super) fn battery() -> Option<Battery> {
    let mut state = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut state) }.ok()?;
    (state.BatteryFlag & 128 == 0 && state.BatteryLifePercent <= 100).then_some(Battery {
        percent: state.BatteryLifePercent,
        discharging: state.ACLineStatus == 0,
    })
}

fn read(session: &Session, cached: Option<&Track>) -> Result<Track> {
    // Timeline events can arrive several times per second. Only retrieve metadata
    // across the process boundary on a media change or a periodic reconciliation.
    let (bus, title, artist) = if let Some(track) = cached {
        (track.bus.clone(), track.title.clone(), track.artist.clone())
    } else {
        let metadata = session.TryGetMediaPropertiesAsync()?.get()?;
        (
            session.SourceAppUserModelId()?.to_string_lossy(),
            clean(&metadata.Title()?.to_string_lossy()),
            clean(&metadata.Artist()?.to_string_lossy()),
        )
    };
    let playback = session.GetPlaybackInfo()?;
    let playing = playback.PlaybackStatus()? == Status::Playing;
    let rate = playback
        .PlaybackRate()
        .and_then(|r| r.Value())
        .unwrap_or(1.);
    let mut base = 0.;
    let mut length = 0.;
    if let Ok(timeline) = session.GetTimelineProperties() {
        length = timeline.EndTime()?.Duration as f64 / 1e7;
        base = timeline.Position()?.Duration as f64 / 1e7;
        // GSMTC timestamps use 100 ns intervals since 1601, not Unix seconds.
        if playing && length > 0. {
            let updated = timeline.LastUpdatedTime()?.UniversalTime;
            let now = chrono::Utc::now().timestamp_micros() * 10 + 116_444_736_000_000_000;
            if updated > 0 && updated <= now {
                base = (base + (now - updated) as f64 / 1e7 * rate).min(length);
            }
        }
    }
    Ok(Track {
        bus,
        title,
        artist,
        playing,
        length,
        base,
        rate,
        at: Instant::now(),
    })
}

fn execute(manager: &Manager, control: Control, current: Option<&Track>) -> Result<()> {
    let player = manager.GetCurrentSession()?;
    ensure!(
        player.SourceAppUserModelId()?.to_string_lossy() == control.bus,
        "播放器已切换"
    );
    let action = match control.command {
        Command::Previous => player.TrySkipPreviousAsync()?,
        Command::PlayPause => player.TryTogglePlayPauseAsync()?,
        Command::Next => player.TrySkipNextAsync()?,
        Command::Seek(delta) => {
            let track = current.ok_or_else(|| anyhow::anyhow!("未连接播放器"))?;
            let target = track.position() + delta as f64 / 1e6;
            player
                .TryChangePlaybackPositionAsync((target.max(0.).min(track.length) * 1e7) as i64)?
        }
    };
    ensure!(action.get()?, "播放器不支持此操作");
    Ok(())
}

// Queue at most one outstanding refresh, even if a player emits a burst of events.
#[derive(Clone)]
struct Refresh {
    tx: SyncSender<MediaRequest>,
    pending: Arc<AtomicBool>,
    metadata_dirty: Arc<AtomicBool>,
}
impl Refresh {
    fn new(tx: SyncSender<MediaRequest>) -> Self {
        Self {
            tx,
            pending: Arc::new(AtomicBool::new(false)),
            metadata_dirty: Arc::new(AtomicBool::new(false)),
        }
    }
    fn notify_media(&self) {
        self.metadata_dirty.store(true, Ordering::Release);
        self.notify();
    }
    fn notify(&self) {
        if !self.pending.swap(true, Ordering::Relaxed)
            && self.tx.try_send(MediaRequest::Changed).is_err()
        {
            self.pending.store(false, Ordering::Relaxed);
        }
    }
}

struct Watch {
    session: Session,
    media: Option<EventRegistrationToken>,
    playback: Option<EventRegistrationToken>,
    timeline: Option<EventRegistrationToken>,
}
impl Watch {
    fn new(session: Session, updates: &Refresh) -> Self {
        let a = updates.clone();
        let b = updates.clone();
        let c = updates.clone();
        Self {
            media: session
                .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    a.notify_media();
                    Ok(())
                }))
                .ok(),
            playback: session
                .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                    b.notify();
                    Ok(())
                }))
                .ok(),
            timeline: session
                .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    c.notify();
                    Ok(())
                }))
                .ok(),
            session,
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(id) = self.media {
            let _ = self.session.RemoveMediaPropertiesChanged(id);
        }
        if let Some(id) = self.playback {
            let _ = self.session.RemovePlaybackInfoChanged(id);
        }
        if let Some(id) = self.timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(id);
        }
    }
}

pub(super) fn watch_music(
    out: Events,
    commands: Receiver<MediaRequest>,
    updates: SyncSender<MediaRequest>,
) -> Result<()> {
    with_runtime(|| {
        let manager = Manager::RequestAsync()?.get()?;
        let updates = Refresh::new(updates);
        let change = updates.clone();
        let token = manager
            .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
                change.notify_media();
                Ok(())
            }))
            .ok();
        let mut watch: Option<Watch> = None;
        let mut previous = None;
        loop {
            let current = manager.GetCurrentSession().ok();
            let changed = current.as_ref() != watch.as_ref().map(|w| &w.session);
            if changed {
                watch = current.map(|player| Watch::new(player, &updates));
            }
            let dirty = updates.metadata_dirty.swap(false, Ordering::Acquire);
            let cached = if dirty || changed {
                None
            } else {
                previous.as_ref()
            };
            let song = watch.as_ref().and_then(|w| read(&w.session, cached).ok());
            if !same_track(previous.as_ref(), song.as_ref()) {
                previous = song.clone();
                out.send(Event::Song(song));
            }
            let subscribed = token.is_some()
                && watch
                    .as_ref()
                    .is_none_or(|w| w.media.is_some() && w.playback.is_some());
            match commands.recv_timeout(Duration::from_secs(if subscribed { 30 } else { 3 })) {
                Ok(MediaRequest::Control(c)) => {
                    updates.metadata_dirty.store(true, Ordering::Release);
                    if let Err(e) = execute(&manager, c, previous.as_ref()) {
                        out.send(Event::Notice(Alert::new(
                            Source::System,
                            "music",
                            "播放器未响应",
                            &clean(&e.to_string()),
                        )));
                    }
                }
                Ok(MediaRequest::Changed) => updates.pending.store(false, Ordering::Relaxed),
                Err(RecvTimeoutError::Timeout) => {
                    updates.metadata_dirty.store(true, Ordering::Release)
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if let Some(token) = token {
            let _ = manager.RemoveCurrentSessionChanged(token);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_burst_preserves_media_invalidation_and_command_capacity() {
        let (tx, rx) = mpsc::sync_channel(2);
        let updates = Refresh::new(tx.clone());
        for _ in 0..10_000 {
            updates.notify();
        }
        assert!(!updates.metadata_dirty.load(Ordering::Acquire));
        updates.notify_media();
        assert!(updates.metadata_dirty.load(Ordering::Acquire));
        assert!(
            tx.try_send(MediaRequest::Control(Control {
                bus: String::new(),
                command: Command::PlayPause,
            }))
            .is_ok()
        );
        assert!(matches!(rx.try_recv(), Ok(MediaRequest::Changed)));
        assert!(matches!(rx.try_recv(), Ok(MediaRequest::Control(_))));
        assert!(rx.try_recv().is_err());
    }
}
