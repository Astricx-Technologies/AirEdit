use super::*;
use crate::updates::{self, Outcome, Preferences, Release};

pub(super) struct State {
    pub preferences: Preferences,
    pub(super) request: fn() -> Outcome,
    scheduled: bool,
    running: bool,
    manual: bool,
    available: Option<Release>,
}

impl State {
    pub fn new(preferences: Preferences) -> Self {
        Self {
            preferences,
            request: updates::check,
            scheduled: false,
            running: false,
            manual: false,
            available: None,
        }
    }

    fn start(&mut self, manual: bool, now: i64) -> bool {
        self.manual |= manual;
        if self.running {
            return false;
        }
        self.running = true;
        if self.preferences.automatic {
            self.preferences.last_attempt = Some(now);
        }
        true
    }
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

impl Editor {
    // The primary window owns the schedule. New and --wait windows never
    // duplicate its network requests, and disabled profiles have no timer.
    pub(super) fn schedule_update_check(&mut self) {
        if self.storage.is_none() || self.updater.scheduled {
            return;
        }
        let Some(delay) = self.updater.preferences.delay(now()) else {
            return;
        };
        let sender = self.sender;
        self.updater.scheduled = true;
        let delay = if self.document().private {
            delay.max(3600)
        } else {
            delay.max(60)
        };
        app::add_timeout3(delay as f64, move |_| sender.send(Message::UpdateTick));
    }

    pub(super) fn update_tick(&mut self) {
        self.updater.scheduled = false;
        if self.storage.is_some()
            && !self.document().private
            && self.updater.preferences.delay(now()) == Some(0)
        {
            self.check_updates(false);
        }
        self.schedule_update_check();
    }

    pub(super) fn toggle_updates(&mut self) {
        if self.storage.is_none() {
            self.ui
                .notice("Use the main window to schedule update checks.");
            return;
        }
        let enabled = !self.updater.preferences.automatic;
        self.updater.preferences.automatic = enabled;
        if enabled {
            self.schedule_update_check();
            self.ui
                .notice("Daily checks on astricx.com enabled. Installation is manual.");
        } else {
            self.ui.notice("Daily update checks off");
        }
        self.layout_settings();
        if let Some(page) = &mut self.settings_overlay {
            page.group.redraw();
        }
        self.schedule_checkpoint();
    }

    fn update_feedback(&mut self, text: &'static str) {
        self.preferences.update_status.set(text);
        if let Some(page) = &mut self.settings_overlay {
            page.group.redraw();
        } else {
            self.ui.notice(text);
        }
    }

    pub(super) fn check_updates(&mut self, manual: bool) {
        if manual {
            self.update_feedback(updates::CHECKING);
        }
        if !self.updater.start(manual, now()) {
            return;
        }
        if self.updater.preferences.automatic {
            self.schedule_checkpoint();
        }
        let sender = self.sender;
        let request = self.updater.request;
        if std::thread::Builder::new()
            .name("update-check".into())
            .spawn(move || sender.send(Message::UpdateDone(request())))
            .is_err()
        {
            self.update_done(Outcome::Offline);
        }
    }

    pub(super) fn update_done(&mut self, outcome: Outcome) {
        self.updater.running = false;
        let manual = std::mem::take(&mut self.updater.manual);
        if !manual && !self.updater.preferences.automatic {
            return;
        }
        if manual {
            self.ui.clear_checking_notice();
        }
        match outcome {
            Outcome::Available(release) => {
                self.updater.available = Some(release);
                self.ui.update_available(true);
                self.preferences.update_status.set("");
                if manual {
                    self.update_feedback("");
                    self.review_update();
                }
            }
            other => {
                if matches!(
                    other,
                    Outcome::Current | Outcome::Empty | Outcome::Unsupported
                ) {
                    self.updater.available = None;
                    self.ui.update_available(false);
                }
                if manual {
                    self.update_feedback(other.notice());
                }
            }
        }
    }

    pub(super) fn review_update(&mut self) {
        let Some(release) = &self.updater.available else {
            return;
        };
        let url = match self.ui.update_prompt(&release.version()) {
            Some(1) => release.details(),
            Some(2) => updates::DOWNLOAD.into(),
            _ => {
                self.ui.update_available(false);
                self.updater.available = None;
                return;
            }
        };
        if fltk::utils::open_uri(&url).is_err() {
            self.ui.show_error("Could not open the browser", &url);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_check_joins_running_worker_without_a_second_fetch() {
        let mut state = State::new(Preferences {
            automatic: true,
            last_attempt: None,
        });
        assert!(state.start(false, 400));
        assert!(!state.start(true, 402));
        assert!(state.manual);
        assert_eq!(state.preferences.last_attempt, Some(400));
    }
}
