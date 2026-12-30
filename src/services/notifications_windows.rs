//! Windows foreground listener. Access is requested only from a settings click.
//! Never enumerate Action Center, clear a toast, or persist its contents.
use super::{Alert, Context, Source, clean, native};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::Duration,
};
use windows::{
    Foundation::{IAsyncOperation, TypedEventHandler},
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{
            UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access,
        },
        UserNotification, UserNotificationChangedEventArgs, UserNotificationChangedKind,
    },
    Win32::{
        Foundation::ERROR_INSUFFICIENT_BUFFER, Storage::Packaging::Appx::GetCurrentPackageFullName,
    },
    core::PWSTR,
};

const NO_PACKAGE: &str = "读取应用通知需要安装 MSIX 版";
const UNAVAILABLE: &str = "无法连接 Windows 通知服务，请检查安装包与系统权限";
const DENIED: &str = "通知访问已拒绝，请在 Windows 隐私设置中允许访问";
const CANCELLED: &str = "尚未授权，可重新开启并允许访问";

pub enum Update {
    Status(bool, &'static str),
    Toast(Alert),
}

pub struct Monitor {
    ctx: Context,
    session: Option<Session>,
    failure: Option<&'static str>,
}

// Each enable owns fresh queues. Closing a session discards every outstanding
// toast, including worker replies racing a quick disable/enable cycle.
struct Session {
    updates: Receiver<Update>,
    failure: Receiver<&'static str>,
    wake: SyncSender<Option<u32>>,
    stopped: Arc<AtomicBool>,
    request: Option<IAsyncOperation<Access>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.wake.try_send(None);
        if let Some(request) = self.request.take() {
            let _ = request.Cancel();
        }
    }
}

impl Monitor {
    pub fn available() -> bool {
        let mut len = 0;
        // SAFETY: the size probe writes only to len, not to the null buffer.
        unsafe { GetCurrentPackageFullName(&mut len, PWSTR::null()) == ERROR_INSUFFICIENT_BUFFER }
    }

    pub fn new(ctx: Context, enabled: bool) -> Self {
        let mut this = Self {
            ctx,
            session: None,
            failure: None,
        };
        if enabled {
            this.start(false);
        }
        this
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.session = None;
        self.failure = None;
        if enabled {
            self.start(true);
        }
    }

    fn start(&mut self, interactive: bool) {
        match Session::start(self.ctx.clone(), interactive) {
            Ok(session) => self.session = Some(session),
            Err(reason) => self.failure = Some(reason),
        }
        self.ctx.request_repaint();
    }

    pub fn try_recv(&mut self) -> Option<Update> {
        if let Some(err) = self.failure.take() {
            return Some(Update::Status(false, err));
        }
        let session = self.session.as_mut()?;
        // Revocation takes precedence over any unread messages.
        if let Ok(err) = session.failure.try_recv() {
            self.session = None;
            return Some(Update::Status(false, err));
        }
        let update = session.updates.try_recv().ok()?;
        if matches!(update, Update::Status(true, _)) {
            session.request = None;
        }
        Some(update)
    }
}

fn access(status: Access) -> Result<(), &'static str> {
    match status {
        Access::Allowed => Ok(()),
        Access::Denied => Err(DENIED),
        _ => Err(CANCELLED),
    }
}

impl Session {
    fn start(ctx: Context, interactive: bool) -> Result<Self, &'static str> {
        if !Monitor::available() {
            return Err(NO_PACKAGE);
        }
        // winit initializes the STA on the UI thread. Only initiate the prompt
        // here; all waits and subsequent listener work run in an MTA worker.
        let request = if interactive {
            Some(
                Listener::Current()
                    .and_then(|l| l.RequestAccessAsync())
                    .map_err(|_| UNAVAILABLE)?,
            )
        } else {
            None
        };
        let (prompt, stopped) = (request.clone(), Arc::new(AtomicBool::new(false)));
        let stop = stopped.clone();
        let (tx, updates) = mpsc::sync_channel(31);
        let (failed, failure) = mpsc::sync_channel(1);
        let (wake, ids) = mpsc::sync_channel(32);
        let callback = wake.clone();
        thread::Builder::new()
            .name("toast-listener".into())
            .spawn(move || {
                let outcome = native::with_runtime(|| {
                    if let Some(prompt) = prompt {
                        // Dropping a session cancels the operation. Do not start a
                        // listener if an old prompt completes after it was closed.
                        let status = prompt.get()?;
                        if let Err(reason) = access(status) {
                            return Ok(Err(reason));
                        }
                    }
                    if stop.load(Ordering::Acquire) {
                        return Ok(Ok(()));
                    }
                    let listener = Listener::Current()?;
                    if let Err(reason) = access(listener.GetAccessStatus()?) {
                        return Ok(Err(reason));
                    }
                    let handler =
                        TypedEventHandler::<Listener, UserNotificationChangedEventArgs>::new(
                            move |_, args| {
                                if let Some(args) = args
                                    && args.ChangeKind()? == UserNotificationChangedKind::Added
                                {
                                    // Never block the Windows event dispatcher.
                                    let _ = callback.try_send(Some(args.UserNotificationId()?));
                                }
                                Ok(())
                            },
                        );
                    let Ok(token) = listener.NotificationChanged(&handler) else {
                        return Ok(Err(
                            "Windows 未能注册通知事件，请检查通知访问权限与系统支持",
                        ));
                    };
                    let result = listen(&listener, &ctx, tx, ids, &stop);
                    let _ = listener.RemoveNotificationChanged(token);
                    Ok(result)
                })
                .unwrap_or(Err(UNAVAILABLE));
                if let Err(reason) = outcome
                    && failed.try_send(reason).is_ok()
                {
                    ctx.request_repaint();
                }
            })
            .map_err(|_| "无法启动通知监听线程")?;
        Ok(Self {
            updates,
            failure,
            wake,
            stopped,
            request,
        })
    }
}

fn listen(
    listener: &Listener,
    ctx: &Context,
    tx: SyncSender<Update>,
    ids: Receiver<Option<u32>>,
    stopped: &AtomicBool,
) -> Result<(), &'static str> {
    if tx
        .try_send(Update::Status(
            true,
            "已连接 Windows 通知，仅保留最近 30 条",
        ))
        .is_err()
    {
        return Ok(());
    }
    ctx.request_repaint();
    while !stopped.load(Ordering::Acquire) {
        let id = match ids.recv_timeout(Duration::from_secs(5)) {
            Ok(Some(id)) => Some(id),
            Err(RecvTimeoutError::Timeout) => None,
            _ => break,
        };
        if stopped.load(Ordering::Acquire) {
            break;
        }
        access(listener.GetAccessStatus().map_err(|_| UNAVAILABLE)?)?;
        // A toast may disappear between the event and GetNotification.
        if let Some(id) = id
            && let Ok(item) = listener.GetNotification(id)
            && let Some(alert) = toast(item, id)
            && !stopped.load(Ordering::Acquire)
            && tx.try_send(Update::Toast(alert)).is_ok()
        {
            ctx.request_repaint();
        }
    }
    Ok(())
}

fn toast(item: UserNotification, id: u32) -> Option<Alert> {
    let text = item
        .Notification()
        .ok()?
        .Visual()
        .ok()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric().ok()?)
        .ok()?
        .GetTextElements()
        .ok()?;
    let lines = text
        .into_iter()
        .take(8)
        .filter_map(|v| v.Text().ok().map(|s| clean(&s.to_string_lossy())))
        .filter(|s| !s.is_empty());
    let app = item
        .AppInfo()
        .and_then(|a| a.DisplayInfo())
        .and_then(|d| d.DisplayName())
        .map(|name| clean(&name.to_string_lossy()))
        .unwrap_or_default();
    make_alert(id, app, lines)
}

fn make_alert(id: u32, app: String, mut lines: impl Iterator<Item = String>) -> Option<Alert> {
    let title = lines.next()?;
    let detail = std::iter::once(app)
        .filter(|s| !s.is_empty() && s != &title)
        .chain(lines)
        .collect::<Vec<_>>()
        .join(" · ");
    let mut alert = Alert::new(Source::App, "chat", &title, &clean(&detail));
    alert.notification_id = Some(id);
    Some(alert)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_discards_queued_content_and_stops_worker() {
        let (wake, ids) = mpsc::sync_channel(1);
        let (send, updates) = mpsc::sync_channel(1);
        let (fail, failure) = mpsc::sync_channel(1);
        let stopped = Arc::new(AtomicBool::new(false));
        let mut monitor = Monitor::new(Context::default(), false);
        monitor.session = Some(Session {
            updates,
            failure,
            wake,
            stopped: stopped.clone(),
            request: None,
        });
        assert!(
            send.try_send(Update::Toast(Alert::new(Source::App, "chat", "测试", "")))
                .is_ok()
        );
        fail.try_send(DENIED).unwrap();
        assert!(matches!(
            monitor.try_recv(),
            Some(Update::Status(false, DENIED))
        ));
        assert!(stopped.load(Ordering::Acquire));
        assert_eq!(ids.try_recv().unwrap(), None);
        monitor.set_enabled(false);
        assert!(monitor.try_recv().is_none());
        assert!(send.try_send(Update::Status(true, "")).is_err());
    }

    #[test]
    fn unpackaged_startup_never_opens_a_prompt() {
        if !Monitor::available() {
            let mut monitor = Monitor::new(Context::default(), true);
            assert!(matches!(
                monitor.try_recv(),
                Some(Update::Status(false, NO_PACKAGE))
            ));
            assert!(monitor.session.is_none());
        }
    }

    #[test]
    fn only_explicit_allow_grants_access() {
        assert!(access(Access::Allowed).is_ok());
        assert_eq!(access(Access::Denied), Err(DENIED));
        assert_eq!(access(Access::Unspecified), Err(CANCELLED));
    }

    #[test]
    fn toast_is_bounded_and_keeps_source_and_id() {
        let alert = make_alert(
            7,
            "聊天".into(),
            ["标题".into(), "消息".repeat(300)].into_iter(),
        )
        .unwrap();
        assert_eq!(alert.title, "标题");
        assert!(alert.detail.starts_with("聊天 · 消息"));
        assert_eq!(alert.detail.chars().count(), 320);
        assert_eq!(alert.notification_id, Some(7));
        assert!(alert.source == Source::App);
        assert!(make_alert(1, "应用".into(), std::iter::empty()).is_none());
    }
}
