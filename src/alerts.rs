use crate::preferences::Plugin;
use chrono::Local;
use std::collections::VecDeque;

#[derive(Clone, PartialEq)]
pub enum Source {
    App,
    Battery,
    Plugin(String),
    Focus,
    Agenda(crate::tools::Kind),
    System,
}

#[derive(Clone)]
pub struct Alert {
    pub source: Source,
    pub icon: String,
    pub title: String,
    pub detail: String,
    pub stamp: String,
    pub notification_id: Option<u32>,
}

impl Alert {
    pub fn new(source: Source, icon: &str, title: &str, detail: &str) -> Self {
        Self {
            source,
            notification_id: None,
            icon: icon.into(),
            title: title.into(),
            detail: detail.into(),
            stamp: Local::now().format("%H:%M").to_string(),
        }
    }
    pub fn reminder(p: &Plugin) -> Self {
        Self::new(Source::Plugin(p.id.clone()), &p.icon, &p.title, &p.message)
    }
    fn priority(&self) -> u8 {
        match self.source {
            Source::Battery => 3,
            Source::Focus | Source::Agenda(_) | Source::Plugin(_) => 2,
            Source::App => 1,
            Source::System => 0,
        }
    }
}

#[derive(Default)]
pub struct Alerts {
    pub history: VecDeque<Alert>,
    pending: VecDeque<Alert>,
    pub unread: bool,
    pub current: Option<Alert>,
    until: f64,
}

impl Alerts {
    pub fn replace(&mut self, id: u32) {
        let matches = |a: &Alert| a.notification_id == Some(id);
        self.history.retain(|a| !matches(a));
        self.pending.retain(|a| !matches(a));
        if self.current.as_ref().is_some_and(matches) {
            self.dismiss();
        }
    }
    pub fn push(&mut self, a: Alert) {
        if a.source != Source::System {
            self.history.push_front(a.clone());
            self.history.truncate(30);
            self.unread = true;
        }
        // Keep every message in history, but coalesce bursts in the transient banner.
        let merge = !matches!(a.source, Source::Agenda(_));
        if merge {
            self.pending.retain(|b| b.source != a.source);
        }
        let interrupt = self
            .current
            .as_ref()
            .is_some_and(|b| b.priority() < a.priority() || merge && b.source == a.source);
        if interrupt
            && let Some(old) = self.current.take()
            && old.priority() == 2
            && old.source != a.source
        {
            self.pending.push_front(old);
        }
        let i = self
            .pending
            .partition_point(|b| b.priority() >= a.priority());
        self.pending.insert(i, a);
        self.pending.truncate(8);
    }
    pub fn advance(&mut self, now: f64, free: bool) -> bool {
        if now >= self.until {
            self.current = None;
        }
        if !free || self.current.is_some() {
            return false;
        }
        self.current = self.pending.pop_front();
        let Some(a) = &self.current else {
            return false;
        };
        self.until = now
            + match a.priority() {
                0 => 1.7,
                1 => 4.0,
                _ => 6.,
            };
        true
    }
    pub fn expiry(&self) -> Option<f64> {
        self.current.as_ref().map(|_| self.until)
    }
    pub fn dismiss(&mut self) {
        self.current = None;
    }
    pub fn remove(&mut self, source: &Source) {
        self.remove_if(|s| s == source);
    }
    #[cfg(any(target_os = "linux", windows))]
    pub fn forget_apps(&mut self) {
        self.remove(&Source::App);
        self.history.retain(|a| a.source != Source::App);
        if self.history.is_empty() {
            self.unread = false;
        }
    }
    pub fn remove_if(&mut self, matches: impl Fn(&Source) -> bool) {
        self.pending.retain(|a| !matches(&a.source));
        if self.current.as_ref().is_some_and(|a| matches(&a.source)) {
            self.dismiss();
        }
    }
    pub fn read(&mut self) {
        self.unread = false;
        self.remove(&Source::App);
    }
    pub fn clear(&mut self) {
        self.read();
        self.pending.clear();
        self.dismiss();
        self.history.clear();
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;

    #[test]
    fn disabling_notifications_clears_banners_queue_and_history_but_keeps_timers() {
        let mut alerts = Alerts::default();
        alerts.push(Alert::new(Source::App, "chat", "sample", "text"));
        assert!(alerts.advance(0., true));
        alerts.forget_apps();
        assert!(alerts.current.is_none() && alerts.history.is_empty() && !alerts.unread);
        alerts.push(Alert::new(Source::Focus, "timer", "focus", ""));
        alerts.push(Alert::new(Source::App, "chat", "queued", ""));
        alerts.forget_apps();
        assert_eq!(alerts.history.len(), 1);
        assert!(alerts.advance(1., true));
        assert!(alerts.current.as_ref().unwrap().source == Source::Focus);
        assert!(!alerts.advance(10., true));
    }
}
