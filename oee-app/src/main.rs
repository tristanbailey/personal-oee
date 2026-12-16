//! Personal OEE desktop app: window over `oee-core`'s live tracker.

mod andon;
mod bulk;
mod calendar_screen;
mod editor;
mod export_screen;
mod goal_screen;
mod grid;
mod lifecycle;
mod hotkey;
mod mini;
mod notify;
mod past_day;
mod practice;
mod publish_worker;
mod ranges_view;
mod reminder;
mod settings;
mod team_screen;
mod theme;
mod reopen;
mod tray;
mod week_screen;
mod tiles;
mod trends_screen;

use chrono::{Local, NaiveDate, Timelike};
use eframe::egui;
use oee_core::{
    day_result, Mode, Notice, Tracker,
};
use oee_store::clock::Now;
use oee_store::days::{Days, SaveError};
use oee_store::{start, store, tabs};
use settings::ShortcutExt;

fn now_minutes() -> u32 {
    let t = Local::now();
    t.hour() * 60 + t.minute()
}

fn hhmm(m: u32) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

struct App {
    tracker: Option<Tracker>,
    messages: Vec<String>,
    store: Option<store::Store>,
    /// Saving days and publishing them (T-30), on the same folder as `store`.
    days: Option<Days>,
    /// Held while the app is open, so the command-line tool doesn't write underneath it (C-11).
    lock: Option<oee_store::lock::Lock>,
    /// The mini widget (D-57) is showing.
    mini_open: bool,
    /// Why today's file can't be read, while it can't. Nothing is saved over it
    /// and a day can't be started (D-62).
    unreadable: Option<String>,
    /// When today's file was last compared with the screen (C-13).
    last_disk_check: std::time::Instant,
    /// The day being tracked and the JSON last written for it.
    today: NaiveDate,
    last_saved: String,
    /// Text in the start-time field on the Not started screen.
    start_input: Option<String>,
    /// The time typed in "Remove blocks before".
    trim_input: String,
    start_error: Option<String>,
    /// The block editor, when open (D-25).
    editor: Option<editor::Editor>,
    /// Blocks picked on Today for a bulk change (D-54).
    selection: bulk::Selection,
    /// The screen showing, remembered between launches (D-29).
    tab: tabs::Tab,
    last_tab: tabs::Tab,
    /// The weekly Planned Downtime calendar (D-30), saved to `calendar.json`.
    calendar: oee_core::WeeklyCalendar,
    last_calendar: String,
    add_form: calendar_screen::AddForm,
    /// The Monday of the week shown on the Week tab (D-34).
    week_monday: NaiveDate,
    week_cache: Option<WeekCache>,
    /// How many weeks the Week tab's trend chart covers (D-55).
    trend_range: trends_screen::Range,
    /// The CSV export options on the Week tab (D-52).
    export_form: export_screen::ExportForm,
    /// Every saved day, for the over-capacity list. Refreshed every few seconds.
    /// A past day being viewed or edited, shown on the Today tab (D-39).
    past_day: Option<past_day::PastDay>,
    /// The system-wide downtime shortcut, if it could be registered (D-40).
    hotkey: Option<hotkey::Hotkey>,
    /// The menu-bar item (D-41).
    tray: Option<tray::Tray>,
    /// False while the window is hidden in the menu bar (D-43, D-47).
    window_visible: bool,
    /// macOS notifications for the engine's notices (D-42).
    notifier: Option<notify::Notifier>,
    /// Set by the menu-bar Quit, so closing the window really closes (D-43).
    quitting: bool,
    /// The practice-mode fake clock; stays at 0 in release builds (D-45).
    practice: practice::Practice,
    /// Day defaults and the shortcut (D-44), saved to `settings.json`.
    settings: settings::AppSettings,
    settings_form: settings::SettingsForm,
    /// When the last frame ran, to notice the Mac waking from sleep.
    last_frame: chrono::DateTime<Local>,
    all_days_cache: Option<(std::time::Instant, Vec<(NaiveDate, oee_store::weekly::SavedDay)>)>,
    /// D-67: the baseline days for today's tiles and pace line, for the date
    /// they were worked out on. Refreshed every 5 minutes, at a new date and
    /// after a past day is saved (it may have been left out).
    range_cache: Option<(NaiveDate, std::time::Instant, oee_store::ranges::Baseline)>,
    /// T-04: publishes each saved day's totals to its team, on its own
    /// thread so a slow team folder never holds up the window (T-18).
    publishing: publish_worker::PublishWorker,
    /// When today was last published and the outbox retried.
    last_publish: std::time::Instant,
    /// The clock's minute this frame, for publishing from the save helpers.
    now: u32,
    /// Team messages already shown, so they aren't repeated every save
    /// but come back after publishing worked again (T-19).
    team_notices: publish_worker::TeamNotices,
    /// T-06: the Monday of the week on the Team tab, and its figures, refreshed every 5 seconds.
    team_monday: NaiveDate,
    team: team_screen::TeamLoader,
    /// T-08: the team picker.
    team_form: team_screen::TeamForm,
    /// T-15: recent days have been checked for part-published totals this run.
    caught_up: bool,
}

/// A week's records, reloaded when the week changes or every couple of seconds.
struct WeekCache {
    monday: NaiveDate,
    loaded_at: std::time::Instant,
    days: Vec<(NaiveDate, Option<oee_store::weekly::SavedDay>)>,
}

impl App {
    /// Open today's saved record if there is one (D-13, D-14), and register
    /// the system-wide shortcut (D-40).
    fn new(ctx: egui::Context) -> Self {
        let mut app = Self::open(
            store::Store::default_location(),
            Local::now().date_naive(),
            now_minutes(),
        );
        app.lock = app
            .store
            .as_ref()
            .and_then(|s| oee_store::lock::Lock::acquire(s.root()).ok());
        // PERSONAL_OEE_MINI=1 opens the mini widget at launch.
        app.mini_open = std::env::var("PERSONAL_OEE_MINI").is_ok_and(|v| v == "1");
        app.notifier = Some(notify::Notifier::new(ctx.clone()));
        match tray::Tray::new(ctx.clone()) {
            Ok(t) => app.tray = Some(t),
            Err(e) => app.push_message(format!("Couldn't add the menu-bar item: {e}")),
        }
        if let Err(e) = reopen::install(ctx.clone()) {
            app.push_message(format!("Dock-click reopen isn't available: {e}"));
        }
        let shortcut = app.settings.shortcut;
        let registered = shortcut
            .to_hotkey()
            .and_then(|k| hotkey::Hotkey::register(ctx, k));
        match registered {
            Ok(h) => app.hotkey = Some(h),
            Err(e) => app.push_message(format!(
                "Couldn't register the {} shortcut: {e}",
                shortcut.label()
            )),
        }
        app
    }

    /// FR-011: the downtime toggle, from the button, the shortcut or the D key.
    fn toggle_downtime(&mut self, now: u32) {
        let Some(t) = self.tracker.as_mut() else { return };
        if let Some(stop) = t.toggle_downtime_report(now).stopped {
            self.push_message(andon::stop_message(stop));
        }
    }

    fn open(store: Option<store::Store>, today: NaiveDate, now: u32) -> Self {
        let tab = store.as_ref().map(|s| s.load_ui().tab).unwrap_or_default();
        let days = store
            .as_ref()
            .map(|s| Days::new(s.clone(), oee_store::publish::Publisher::new(env!("CARGO_PKG_VERSION"))));
        let publishing = publish_worker::PublishWorker::new(days.clone());
        let mut app = Self {
            tracker: None,
            messages: Vec::new(),
            selection: bulk::Selection::default(),
            store,
            days,
            lock: None,
            mini_open: false,
            unreadable: None,
            last_disk_check: std::time::Instant::now(),
            today,
            last_saved: String::new(),
            start_input: None,
            trim_input: String::new(),
            start_error: None,
            editor: None,
            tab,
            last_tab: tab,
            calendar: Default::default(),
            last_calendar: String::new(),
            add_form: Default::default(),
            week_monday: week_screen::week_start(today),
            week_cache: None,
            export_form: export_screen::ExportForm::default(),
            all_days_cache: None,
            range_cache: None,
            publishing,
            last_publish: std::time::Instant::now(),
            now: 0,
            team_notices: Default::default(),
            team_monday: week_screen::week_start(today),
            team: Default::default(),
            team_form: Default::default(),
            caught_up: false,
            trend_range: trends_screen::Range::Weeks12,
            past_day: None,
            hotkey: None,
            tray: None,
            window_visible: !lifecycle::start_hidden(
                std::env::var(lifecycle::HIDDEN_ENV).ok().as_deref(),
            ),
            notifier: None,
            quitting: false,
            practice: Default::default(),
            settings: Default::default(),
            settings_form: settings::SettingsForm::from_settings(&Default::default()),
            last_frame: Local::now(),
        };
        app.load_settings();
        app.load_calendar();
        app.load_day(now);
        app
    }

    fn load_settings(&mut self) {
        match self.store.as_ref().map(|s| s.load_settings()) {
            Some(Ok(Some(settings))) => self.settings = settings,
            Some(Err(e)) => self
                .messages
                .push(format!("Couldn't read the settings: {e}")),
            _ => {}
        }
        self.settings_form = settings::SettingsForm::from_settings(&self.settings);
    }

    /// D-44: check the form, save it, and re-register the shortcut if it changed.
    fn apply_settings(&mut self) {
        let new = match self.settings_form.parse() {
            Ok(new) => new,
            Err(e) => {
                self.settings_form.error = Some(e);
                self.settings_form.saved = false;
                return;
            }
        };
        if let Some(store) = &self.store {
            if let Err(e) = store.save_settings(&new) {
                self.settings_form.error = Some(format!("Couldn't save the settings: {e}"));
                return;
            }
        }
        if new.shortcut != self.settings.shortcut {
            let result = new
                .shortcut
                .to_hotkey()
                .and_then(|k| match self.hotkey.as_mut() {
                    Some(h) => h.change(k),
                    None => Ok(()),
                });
            if let Err(e) = result {
                // The old shortcut stays; the rest of the settings are saved.
                self.push_message(format!(
                    "Couldn't switch the shortcut to {}: {e}",
                    new.shortcut.label()
                ));
                let kept = settings::AppSettings {
                    shortcut: self.settings.shortcut,
                    ..new
                };
                self.settings = kept;
                if let Some(store) = &self.store {
                    let _ = store.save_settings(&kept);
                }
                self.settings_form = settings::SettingsForm::from_settings(&kept);
                self.settings_form.error =
                    Some(format!("The shortcut {} couldn't be registered, so the old one stays.", new.shortcut.label()));
                return;
            }
        }
        self.settings = new;
        self.settings_form.error = None;
        self.settings_form.saved = true;
    }

    fn load_calendar(&mut self) {
        match self.store.as_ref().map(|s| s.load_calendar()) {
            Some(Ok(Some(calendar))) => self.calendar = calendar,
            Some(Err(e)) => self
                .messages
                .push(format!("Couldn't read the calendar: {e}")),
            _ => {}
        }
        self.last_calendar = serde_json::to_string(&self.calendar).unwrap_or_default();
    }

    /// The saved days for the week being shown, refreshed every 2 seconds.
    /// Dates with no day file show their imported totals, if any (FR-056).
    fn week_days(&mut self) -> &[(NaiveDate, Option<oee_store::weekly::SavedDay>)] {
        let stale = self.week_cache.as_ref().is_none_or(|c| {
            c.monday != self.week_monday || c.loaded_at.elapsed().as_secs() >= 2
        });
        if stale {
            let days = self
                .store
                .as_ref()
                .map(|s| s.load_week_saved(self.week_monday))
                .unwrap_or_default();
            self.week_cache = Some(WeekCache {
                monday: self.week_monday,
                loaded_at: std::time::Instant::now(),
                days,
            });
        }
        &self.week_cache.as_ref().expect("just filled").days
    }

    /// D-67: the baseline days before today (FR-055), cached.
    fn today_baseline(&mut self) -> &oee_store::ranges::Baseline {
        let stale = self
            .range_cache
            .as_ref()
            .is_none_or(|(date, at, _)| *date != self.today || at.elapsed().as_secs() >= 300);
        if stale {
            let all = self.store.as_ref().map(|s| s.load_all_saved()).unwrap_or_default();
            let b = oee_store::ranges::baseline_days(&all, self.today, self.today, &self.settings.core);
            self.range_cache = Some((self.today, std::time::Instant::now(), b));
        }
        &self.range_cache.as_ref().expect("just filled").2
    }

    fn all_days(&mut self) -> &[(NaiveDate, oee_store::weekly::SavedDay)] {
        let stale = self
            .all_days_cache
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed().as_secs() >= 5);
        if stale {
            let days = self.store.as_ref().map(|s| s.load_all_saved()).unwrap_or_default();
            self.all_days_cache = Some((std::time::Instant::now(), days));
        }
        &self.all_days_cache.as_ref().expect("just filled").1
    }

    /// D-39: open a date in the Today layout. Today itself just shows Today.
    fn open_day(&mut self, date: NaiveDate) {
        self.tab = tabs::Tab::Today;
        if date == self.today {
            self.past_day = None;
            return;
        }
        let record = match self.store.as_ref().map(|s| s.load_day(date)) {
            Some(Ok(record)) => record,
            Some(Err(e)) => {
                self.push_message(format!("Couldn't read that day: {e}"));
                None
            }
            None => None,
        };
        // FR-056: a date with no day file shows its imported totals, if any.
        let imported = match (&record, self.store.as_ref()) {
            (None, Some(s)) => s.load_imported().ok().and_then(|f| f.get(date).cloned()),
            _ => None,
        };
        let mut day = past_day::PastDay::new(date, record);
        day.imported = imported;
        self.past_day = Some(day);
    }

    /// Save edits made to the past day being viewed.
    fn save_past_day_if_changed(&mut self) {
        let (Some(days), Some(pd)) = (&self.days, self.past_day.as_mut()) else {
            return;
        };
        let Some(json) = pd.pending_save() else { return };
        let Some(record) = &pd.record else { return };
        match days.save(pd.date, record) {
            Ok(()) => {
                pd.last_saved = json;
                let date = pd.date;
                // D-67: it may have been left out of the range, or changed.
                self.range_cache = None;
                self.publish(date);
            }
            Err(SaveError::Unreadable(e)) => {
                // The edit stays unsaved and is retried; say so once.
                let msg = format!("Couldn't read that day, so the app won't save over it: {e}");
                if self.messages.last() != Some(&msg) {
                    self.push_message(msg);
                }
            }
            Err(SaveError::Write(e)) => {
                let msg = format!("Couldn't save: {e}");
                self.push_message(msg);
            }
        }
    }

    /// T-04: publish `date` to its team. T-18: handed to the publishing
    /// thread; the result is picked up by [`App::take_published`].
    fn publish(&mut self, date: NaiveDate) {
        self.publishing.send(publish_worker::Job::Day { date, now: self.publish_clock(), local: self.settings.core });
    }

    /// The clock publishing goes by: the date now, and this frame's minute.
    fn publish_clock(&self) -> Now {
        Now { date: Local::now().date_naive(), minutes: self.now }
    }

    /// Results from the publishing thread. Says so only when the summary
    /// wasn't updated, once until publishing works again (T-19).
    fn take_published(&mut self) {
        for done in self.publishing.take() {
            if let Some(msg) = self.team_notices.note(&done) {
                self.push_message(msg);
            }
        }
    }

    /// Wait for the publishing thread and take its results (tests only).
    #[cfg(test)]
    fn finish_publishing(&mut self) {
        self.publishing.wait();
        self.take_published();
    }

    /// T-08: carry out what was pressed on the Team tab.
    fn team_action(&mut self, action: team_screen::TeamAction) {
        use oee_store::moves;
        use oee_store::team::TeamChannel as _;
        use team_screen::TeamAction;
        let today = Local::now().date_naive();
        let form = &mut self.team_form;
        form.error = None;
        let Some(store) = &self.store else { return };
        match action {
            TeamAction::Week(m) => self.team_monday = m,
            TeamAction::Dismiss => {
                form.open = false;
                form.plan = None;
                form.leave_warning = None;
            }
            TeamAction::Check => {
                let folder = expand_home(form.folder.trim());
                let name = form.name.trim().to_string();
                let cfg = match oee_store::team::FolderChannel::new(&folder).team() {
                    Ok(c) => c,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        form.error = Some(format!("There is no team in {}. Check it has synced.", folder.display()));
                        return;
                    }
                    Err(e) => {
                        form.error = Some(format!("Couldn't read the team: {e}"));
                        return;
                    }
                };
                if name.is_empty() || name.chars().count() > 40 {
                    form.error = Some("Your name must be 1 to 40 characters.".into());
                    return;
                }
                match moves::plan_join(store, &self.settings, &folder, &cfg, &name, today, nanos_now()) {
                    Ok(plan) => form.plan = Some(plan),
                    Err(e) => form.error = Some(e.to_string()),
                }
            }
            TeamAction::Join => {
                let Some(shown) = form.plan.take() else { return };
                // T-10: work it out again now; if anything changed, show that first.
                let plan = match moves::replan(store, &self.settings, &shown, today, nanos_now()) {
                    Ok(moves::Replan::Same(plan)) => plan,
                    Ok(moves::Replan::Changed(plan)) => {
                        form.error = Some("Something changed since you pressed Next. Check the warning again.".into());
                        form.plan = Some(plan);
                        return;
                    }
                    Err(e) => {
                        form.error = Some(e.to_string());
                        return;
                    }
                };
                match moves::apply_join(store, &plan, None) {
                    Ok(()) => {
                        form.open = false;
                        let from = plan.entry.from.format("%a %-d %b");
                        let msg = match &plan.ended {
                            Some(old) => format!("Moving from {} to {} from {from}.", old.team_name, plan.entry.team_name),
                            None => format!("Joined {} from {from}.", plan.entry.team_name),
                        };
                        self.push_message(msg);
                        // The team's cycle time and target are now the person's.
                        self.load_settings();
                    }
                    Err(e) => form.error = Some(e.to_string()),
                }
            }
            TeamAction::CancelMove => match moves::cancel_move(store, today, true) {
                Ok(Some(c)) => {
                    self.push_message(format!("Move to {} cancelled.", c.dropped.team_name));
                    // T-12: cancel_move put back the staying team's (or the person's own) settings.
                    self.load_settings();
                }
                Ok(None) => {}
                Err(e) => form.error = Some(e.to_string()),
            },
            TeamAction::AskLeave => match moves::leave(store, today, false) {
                Ok(m) => {
                    let when = if m.to.is_some_and(|l| l < today) { "today" } else { "tomorrow" };
                    form.leave_warning = Some(format!(
                        "You'll leave {} from {when}. Your days so far stay in its figures, and you'll be shown as a former member.",
                        m.team_name
                    ));
                }
                Err(e) => form.error = Some(e.to_string()),
            },
            TeamAction::Leave => {
                form.leave_warning = None;
                match moves::leave(store, today, true) {
                    Ok(m) => self.push_message(format!("You've left {}.", m.team_name)),
                    Err(e) => self.team_form.error = Some(e.to_string()),
                }
            }
        }
        self.team.invalidate();
    }

    /// T-11: built on a background thread, so a slow team folder never holds up the window.
    fn refresh_team(&mut self) {
        let data = self.store.as_ref().map(|s| s.root());
        let five = std::time::Duration::from_secs(5);
        self.team.poll(data, self.team_monday, Local::now().date_naive(), self.settings.core, five);
    }

    /// Once a minute: today's totals so far, and anything waiting in the outbox.
    /// T-18: all of it runs on the publishing thread.
    fn publish_periodically(&mut self) {
        use publish_worker::Job;
        self.take_published();
        let (now, local) = (self.publish_clock(), self.settings.core);
        if !self.caught_up {
            // T-15: once per run, put right recent days left part-published.
            self.caught_up = true;
            self.publishing.send(Job::Recent { now, local });
        }
        if self.last_publish.elapsed() < std::time::Duration::from_secs(60) {
            return;
        }
        self.last_publish = std::time::Instant::now();
        // Today's totals so far, then recent days under new scoring rules
        // (once per version, T-07) and the outbox; with no day running, just those.
        if self.tracker.is_some() && self.unreadable.is_none() {
            self.publish(self.today);
        } else {
            self.publishing.send(Job::Minute { now, local });
        }
    }

    /// Write the calendar if it changed since the last write.
    fn save_calendar_if_changed(&mut self) {
        let Some(store) = &self.store else { return };
        let Ok(json) = serde_json::to_string(&self.calendar) else {
            return;
        };
        if json == self.last_calendar {
            return;
        }
        match store.save_calendar(&self.calendar) {
            Ok(()) => self.last_calendar = json,
            Err(e) => self.messages.push(format!("Couldn't save the calendar: {e}")),
        }
    }

    /// Resume `self.today` from disk, or leave the Not started screen.
    fn load_day(&mut self, now: u32) {
        self.tracker = None;
        self.last_saved.clear();
        self.unreadable = None;
        match self.store.as_ref().map(|s| s.load_day(self.today)) {
            Some(Ok(Some(record))) => {
                self.last_saved = serde_json::to_string(&record).unwrap_or_default();
                self.tracker = Some(Tracker::resume(record, self.settings.core, now));
            }
            Some(Err(e)) => self.mark_unreadable(e.to_string()),
            _ => {}
        }
    }

    /// D-62: remember that today's file is bad, saying so once.
    fn mark_unreadable(&mut self, why: String) {
        if self.unreadable.is_none() {
            self.push_message(format!(
                "Couldn't read today's saved day, so the app won't save over it: {why}"
            ));
        }
        self.unreadable = Some(why);
    }

    /// C-13: if today's file was changed by something else (the command-line
    /// tool with `--force`) and the app has no unsaved change of its own, show
    /// the file's version. Returns whether it reloaded.
    fn reload_if_changed_on_disk(&mut self, now: u32) -> bool {
        let Some(store) = &self.store else { return false };
        let disk = match store.load_day(self.today) {
            Ok(disk) => disk,
            Err(e) => {
                self.mark_unreadable(e.to_string());
                return false;
            }
        };
        // Readable again, or moved aside.
        self.unreadable = None;
        let Some(disk) = disk else { return false };
        let Ok(disk_json) = serde_json::to_string(&disk) else { return false };
        if disk_json == self.last_saved {
            return false;
        }
        if let Some(t) = &self.tracker {
            if serde_json::to_string(&t.record).ok().as_deref() != Some(self.last_saved.as_str()) {
                return false;
            }
        }
        self.last_saved = disk_json;
        self.tracker = Some(Tracker::resume(disk, self.settings.core, now));
        self.push_message("Today was changed outside the app. Reloaded it.".into());
        true
    }

    /// D-14: a new date starts a new record automatically. The old day is
    /// saved first.
    fn roll_over_if_new_day(&mut self, date: NaiveDate, now: u32) {
        if date == self.today {
            return;
        }
        self.save_if_changed();
        // T-15: the day just ended, with its whole-day totals, even if
        // nothing changed since the last save.
        if self.tracker.is_some() && self.unreadable.is_none() {
            let ended = self.today;
            self.publish(ended);
        }
        self.today = date;
        self.start_input = None;
        self.load_day(now);
    }

    /// Write the day if anything changed since the last write.
    fn save_if_changed(&mut self) {
        let (Some(days), Some(t)) = (&self.days, &self.tracker) else {
            return;
        };
        let Ok(json) = serde_json::to_string(&t.record) else {
            return;
        };
        if json == self.last_saved {
            return;
        }
        match days.save(self.today, &t.record) {
            Ok(()) => {
                self.last_saved = json;
                self.publish(self.today);
            }
            // D-62: never replace a file the app can't read.
            Err(SaveError::Unreadable(e)) => self.mark_unreadable(e.to_string()),
            Err(SaveError::Write(e)) => self.messages.push(format!("Couldn't save: {e}")),
        }
    }

    /// D-52: write the days and blocks CSV for the chosen range into a folder
    /// the user picks. D-60: or the spreadsheet totals file.
    fn export_csv(&mut self, kind: export_screen::ExportKind, now: u32) {
        self.export_form.error = None;
        let saved = self.store.as_ref().map(|s| s.load_all_saved()).unwrap_or_default();
        let dates: Vec<NaiveDate> = saved.iter().map(|(d, _)| *d).collect();
        let (from, to) = match export_screen::resolve(&self.export_form, self.week_monday, &dates) {
            Ok(range) => range,
            Err(e) => {
                self.export_form.error = Some(e);
                return;
            }
        };
        let days = export_screen::build_days(from, to, &saved, self.today, now);
        let core = self.settings.core;
        let Some(dir) = rfd::FileDialog::new()
            .set_title("Choose a folder for the CSV files")
            .pick_folder()
        else {
            return; // cancelled
        };
        let name = |p: &std::path::Path| {
            p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        };
        if kind == export_screen::ExportKind::Totals {
            let csv = oee_core::export::totals_csv(&days, &core);
            match export_screen::write_totals(&dir, from, to, &csv) {
                Ok(p) => self.push_message(format!("Saved {} to {}.", name(&p), dir.display())),
                Err(e) => self.export_form.error = Some(format!("Couldn't save the file: {e}")),
            }
            return;
        }
        let days_csv = oee_core::export::days_csv(&days, &core);
        let blocks_csv = oee_core::export::blocks_csv(&days, &core);
        match export_screen::write_files(&dir, from, to, &days_csv, &blocks_csv) {
            Ok((d, b)) => {
                self.push_message(format!(
                    "Saved {} and {} to {}.",
                    name(&d),
                    name(&b),
                    dir.display()
                ));
            }
            Err(e) => self.export_form.error = Some(format!("Couldn't save the files: {e}")),
        }
    }

    fn push_message(&mut self, message: String) {
        self.messages.push(message);
        let extra = self.messages.len().saturating_sub(5);
        self.messages.drain(..extra);
    }

    fn note(&mut self, notices: Vec<Notice>) {
        for n in notices {
            if let Some(notifier) = &self.notifier {
                notifier.send(&n);
            }
            self.push_message(match n {
                Notice::PlannedStarted { label, .. } => format!("Planned downtime started: {label}"),
                Notice::PlannedEnded => "Planned downtime ended, back to Work".into(),
                Notice::CategoriseReminder { blocks } => {
                    format!("{blocks} lost block(s) need a category")
                }
                Notice::DayEnded => "Day ended".into(),
            });
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.lock = None;
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let now = self.practice.apply(now_minutes());
        self.now = now;
        let core = self.settings.core;

        // D-43: closing the window hides it; the app keeps running in the menu bar.
        if lifecycle::hide_instead_of_closing(
            ctx.input(|i| i.viewport().close_requested()),
            self.quitting,
        ) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.window_visible = false;
        }
        // After a sleep, the tick below catches the day up straight away.
        let wall = Local::now();
        if lifecycle::woke_from_sleep(self.last_frame, wall) {
            self.push_message(format!("Back from sleep. Caught up to {}.", hhmm(now)));
        }
        self.last_frame = wall;
        self.roll_over_if_new_day(Local::now().date_naive(), now);
        if self.last_disk_check.elapsed() >= std::time::Duration::from_secs(1) {
            self.last_disk_check = std::time::Instant::now();
            self.reload_if_changed_on_disk(now);
        }

        if let Some(t) = self.tracker.as_mut() {
            let notices = t.tick(now);
            self.note(notices);
        }
        self.publish_periodically();

        // D-40: the system-wide shortcut works on any tab; D works in the window.
        let shortcut = self.hotkey.as_ref().is_some_and(|h| h.take_pressed());
        let d_key = hotkey::d_key_toggles(
            ctx.input(|i| i.key_pressed(egui::Key::D)),
            ctx.input(|i| i.modifiers.any()),
            ctx.wants_keyboard_input(),
            self.editor.is_some()
                || self.past_day.is_some()
                || self.tab != tabs::Tab::Today,
        );
        let menu = self
            .tray
            .as_ref()
            .map(|t| t.take_actions())
            .unwrap_or_default();
        if shortcut || d_key || menu.toggle {
            self.toggle_downtime(now);
        }
        // D-72: Home goes back to this week on the Week and Team tabs.
        let home = week_screen::home_key_goes(
            ctx.input(|i| i.key_pressed(egui::Key::Home)),
            ctx.input(|i| i.modifiers.any()),
            ctx.wants_keyboard_input(),
            matches!(self.tab, tabs::Tab::Week | tabs::Tab::Team) && self.past_day.is_none(),
        );
        if home {
            let this_week = week_screen::week_start(self.today);
            match self.tab {
                tabs::Tab::Team => self.team_monday = this_week,
                _ => self.week_monday = this_week,
            }
        }
        let clicked = self.notifier.as_ref().is_some_and(|n| n.take_open());
        let dock = reopen::should_show(reopen::take_requested(), self.window_visible);
        // The View menu and Settings… show a screen, with the window forward.
        if let Some(tab) = menu.show_tab {
            self.tab = tab;
            if tab == tabs::Tab::Today {
                self.past_day = None;
            }
        }
        if menu.mini {
            self.mini_open = !self.mini_open;
        }
        if menu.open || menu.show_tab.is_some() || clicked || dock {
            self.window_visible = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let errors = self
            .notifier
            .as_ref()
            .map(|n| n.take_errors())
            .unwrap_or_default();
        for e in errors {
            self.push_message(e);
        }
        if menu.quit {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let tray_state = tray::tray_state(self.tracker.as_ref(), now);
        if let Some(tray) = self.tray.as_mut() {
            tray.update(tray_state);
            tray.set_mini_open(self.mini_open);
        }

        if self.mini_open {
            let view = mini::view(self.tracker.as_ref(), now);
            let mut act = None;
            let mut closed = false;
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("mini_widget"),
                egui::ViewportBuilder::default()
                    .with_title("Personal OEE mini")
                    .with_inner_size(mini::SIZE)
                    .with_always_on_top()
                    .with_decorations(false)
                    .with_resizable(false),
                |mini_ctx, _| {
                    act = mini::show(mini_ctx, &view);
                    closed = mini_ctx.input(|i| i.viewport().close_requested());
                },
            );
            if closed {
                self.mini_open = false;
            }
            match act {
                Some(mini::Action::Toggle) => match self.tracker.as_ref().map(|t| andon::toggle_button(t.mode(), andon::extend_minutes(t)).action) {
                    Some(Some(andon::ToggleAction::ToggleDowntime)) => self.toggle_downtime(now),
                    Some(Some(andon::ToggleAction::Extend)) => {
                        if let Some(t) = self.tracker.as_mut() {
                            t.extend_one_block(now);
                        }
                    }
                    _ => {}
                },
                Some(mini::Action::Rework) => {
                    if let Some(t) = self.tracker.as_mut() {
                        mini::toggle_rework(t, now);
                    }
                }
                Some(mini::Action::Categorise(c)) => {
                    if let Some(t) = self.tracker.as_mut() {
                        mini::categorise_waiting(t, c);
                    }
                }
                Some(mini::Action::OpenMain) => {
                    self.window_visible = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Some(mini::Action::Close) => self.mini_open = false,
                None => {}
            }
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Personal OEE");
                ui.label(hhmm(now));
                ui.separator();
                for tab in tabs::Tab::ALL {
                    if ui.selectable_label(self.tab == tab, tab.label()).clicked() {
                        self.tab = tab;
                        if tab == tabs::Tab::Today {
                            // Clicking Today always returns to today (D-39).
                            self.past_day = None;
                        }
                    }
                }
                if ui
                    .selectable_label(self.mini_open, "Mini widget")
                    .on_hover_text("A small always-on-top window with the countdown, Stop work and Rework")
                    .clicked()
                {
                    self.mini_open = !self.mini_open;
                }
                // D-45: practice buttons, debug builds only.
                #[cfg(debug_assertions)]
                practice::show(ui, &mut self.practice, now);
            });
        });
        if self.tab != self.last_tab {
            self.last_tab = self.tab;
            if let Some(store) = &self.store {
                let _ = store.save_ui(&tabs::UiState { tab: self.tab });
            }
        }

        if self.tab != tabs::Tab::Today {
            let goal = self.settings.goal.active();
            let (week_view, review, trend, streak, projection, band) = if self.tab == tabs::Tab::Week {
                let (today, now_min) = (self.today, now);
                let today_record = self.tracker.as_ref().map(|t| t.record.clone());
                let days = self.week_days().to_vec();
                let mut view = week_screen::WeekView::build(&days, today, now_min, &core);
                let range = self.trend_range;
                let monday = self.week_monday;
                let all = self.all_days();
                let review = week_screen::over_capacity_rows(all, today, now_min, &core);
                let trend = trends_screen::series(all, today, now_min, &core, range);
                // The streak looks back over every saved week, not just the chart's range.
                let streak = goal.map_or(0, |g| oee_store::weekly::streak(all, today, now_min, &core, g));
                // D-67: unusual days, this week's projection and the weekly band.
                let unusual = ranges_view::unusual_days(&days, all, today, &core);
                week_screen::mark_unusual(&mut view, &unusual);
                let baseline = oee_store::ranges::baseline_days(all, today, today, &core);
                let projection = ranges_view::projection(&days, monday, today_record.as_ref(), today, now_min, &baseline, &core);
                let band = ranges_view::oee_band(all, today, &core);
                (Some(view), review, trend, streak, projection, band)
            } else {
                (None, Vec::new(), Vec::new(), 0, None, None)
            };
            let today = self.today;
            let monday = self.week_monday;
            let mut go_to = None;
            let mut open_date = None;
            let mut save_settings = false;
            let mut export_now = None;
            let mut team_go = None;
            if self.tab == tabs::Tab::Team {
                self.refresh_team();
            }
            egui::CentralPanel::default().show(ctx, |ui| match self.tab {
                tabs::Tab::Week => {
                    let working = week_view.as_ref().map_or(0, |v| v.working_days);
                    go_to = week_screen::show_nav(ui, monday, week_screen::week_start(today), working);
                    export_now = export_screen::show(ui, &mut self.export_form);
                    if let Some(v) = &week_view {
                        egui::ScrollArea::vertical().show(ui, |ui| {
                            ui.add_space(6.0);
                            tiles::show(ui, &v.tiles);
                            if let Some(g) = goal {
                                ui.add_space(6.0);
                                let line = goal_screen::line(g, v.oee, v.working_days, monday, today, streak);
                                goal_screen::show(ui, &line);
                            }
                            // D-67, FR-055b: beside the goal status, and never changing it.
                            if let Some(p) = &projection {
                                ui.add_space(4.0);
                                ui.label(egui::RichText::new(p).strong());
                            }
                            ui.add_space(10.0);
                            open_date = week_screen::show_table(ui, v).or(open_date);
                            ui.add_space(10.0);
                            week_screen::show_loss_bars(ui, &v.losses);
                            ui.add_space(10.0);
                            trends_screen::show(ui, &mut self.trend_range, &trend, today, goal, band);
                            ui.add_space(10.0);
                            open_date = week_screen::show_review(ui, &review).or(open_date);
                            ui.add_space(10.0);
                            week_screen::show_waterfall(ui, v.waterfall.as_ref());
                        });
                    }
                }
                tabs::Tab::Calendar => calendar_screen::show(
                    ui,
                    &mut self.calendar,
                    &mut self.add_form,
                    core.default_start,
                    core.cycle_minutes,
                ),
                tabs::Tab::Settings => save_settings = settings::show(ui, &mut self.settings_form),
                tabs::Tab::Team => {
                    match self.team.shown() {
                        // The figures shown, with the week they are for, until the new ones arrive.
                        Some(l) => {
                            team_go = team_screen::show(ui, &l.state, l.monday, week_screen::week_start(today), &mut self.team_form)
                        }
                        None => {
                            ui.heading("Team");
                            ui.label("Reading the team folder…");
                        }
                    }
                }
                _ => {}
            });
            if save_settings {
                self.apply_settings();
                theme::apply(ctx, self.settings.theme);
            }
            if let Some(kind) = export_now {
                self.export_csv(kind, now);
            }
            if let Some(m) = go_to {
                self.week_monday = m;
            }
            if let Some(action) = team_go {
                self.team_action(action);
            }
            if let Some(date) = open_date {
                self.open_day(date);
            }
            self.save_if_changed();
            self.save_calendar_if_changed();
            return;
        }

        if let Some(day) = self.past_day.as_mut() {
            let mut back = false;
            egui::CentralPanel::default().show(ctx, |ui| {
                back = past_day::show(ctx, ui, day, &core);
            });
            if back {
                self.past_day = None;
            }
            self.save_past_day_if_changed();
            self.save_if_changed();
            self.save_calendar_if_changed();
            return;
        }

        egui::SidePanel::left("andon")
            .resizable(false)
            .show(ctx, |ui| {
                andon::stack_light(ui, andon::lamps(self.tracker.as_ref().map(|t| t.mode())));
            });

        let mut pressed = None;
        egui::TopBottomPanel::top("status").show(ctx, |ui| {
            let word = andon::status_word(self.tracker.as_ref());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(word).size(44.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(hhmm(now)).size(32.0).monospace());
                });
            });
            ui.label(andon::sub_line(self.tracker.as_ref(), now));
            ui.add_space(4.0);
            if let Some(t) = &self.tracker {
                pressed = andon::big_toggle(ui, andon::toggle_button(t.mode(), andon::extend_minutes(t)));
            }
            ui.add_space(4.0);
        });

        match pressed {
            Some(andon::ToggleAction::ToggleDowntime) => self.toggle_downtime(now),
            Some(andon::ToggleAction::Extend) => {
                if let Some(t) = self.tracker.as_mut() {
                    t.extend_one_block(now);
                }
            }
            None => {}
        }

        if self.tracker.is_some() {
            let core = self.settings.core;
            let baseline = self.today_baseline().clone();
            let t = self.tracker.as_ref().expect("checked");
            let inputs = t.inputs_at(now);
            let result = day_result(Some(&inputs));
            let ended = t.mode() == Mode::Ended;
            // D-67: each tile's normal range, and the pace while the day runs.
            let tiles = ranges_view::with_ranges(tiles::tiles(&inputs, &result.metrics, ended), ranges_view::tile_ranges(&baseline, &inputs, ended));
            let pace = ranges_view::pace(&t.record, now, ended, &baseline, &core);
            let banners = tiles::banners(&result, ended);
            egui::TopBottomPanel::top("tiles").show(ctx, |ui| {
                ui.add_space(4.0);
                tiles::show(ui, &tiles);
                if let Some(p) = &pace {
                    ui.add_space(2.0);
                    ui.label(egui::RichText::new(p).strong());
                }
                for b in &banners {
                    ui.add_space(4.0);
                    tiles::show_banner(ui, b);
                }
                ui.add_space(4.0);
            });
        }

        egui::SidePanel::right("messages").min_width(200.0).show(ctx, |ui| {
            ui.heading("Messages");
            for msg in &self.messages {
                ui.label(msg);
            }
        });

        let mut day_end_notices = Vec::new();
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(t) = self.tracker.as_mut() else {
                // D-62: starting now would replace the file that can't be read.
                if let Some(why) = &self.unreadable {
                    ui.heading("Today's file can't be read");
                    theme::error(ui, why);
                    if let Some(store) = &self.store {
                        let file = store.root().join("days").join(format!("{}.json", self.today));
                        ui.label(format!("File: {}", file.display()));
                    }
                    ui.label("Repair it, or move it somewhere else to start the day again. This screen updates by itself. If a newer version saved it, update the app.");
                    return;
                }
                // D-19: the Not started screen. D-04: today's planned windows come
                // from the weekly calendar.
                let planned = start::planned_for(&self.calendar, self.today);
                // Follow the clock until the user types; never cache "now".
                let mut input = self.start_input.clone().unwrap_or_else(|| hhmm(now));
                ui.heading("Start your day");
                ui.horizontal(|ui| {
                    ui.label("Start time");
                    let edit = ui.add(egui::TextEdit::singleline(&mut input).desired_width(60.0));
                    if edit.changed() {
                        self.start_input = Some(input.clone());
                    }
                    ui.label(format!("(now {})", hhmm(now)));
                });
                for line in start::planned_lines(&planned) {
                    ui.label(line);
                }
                if let Some(e) = &self.start_error {
                    theme::error(ui, e);
                }
                if ui.button("Start day").clicked() {
                    match start::validate_start(&input, now) {
                        Ok(at) => {
                            // A team day starts with the team's cycle time and target, and records the team (T-08).
                            let (t, said) = match &self.store {
                                Some(s) => {
                                    let (t, source) = oee_store::moves::start_day(s, self.today, at, planned, core);
                                    // T-13: say when the team folder couldn't be read.
                                    (t, source.notice().map(|(_, msg)| msg))
                                }
                                None => (Tracker::start_day(at, planned, core), None),
                            };
                            self.tracker = Some(t);
                            if let Some(msg) = said {
                                self.push_message(msg);
                            }
                            self.start_input = None;
                            self.start_error = None;
                        }
                        Err(e) => self.start_error = Some(e),
                    }
                }
                return;
            };
            let live = t.live_record(now);
            let grid_rows = grid::rows(&live, now, t.mode());
            let mut clicked = None;
            let mut action = None;
            let mut extend = false;
            let mut trim = false;
            let mut end_now = false;
            let ended = t.mode() == Mode::Ended;
            if let Some(banner) = reminder::categorise_banner(t) {
                if reminder::show(ui, &banner) {
                    t.finalise();
                }
                ui.add_space(4.0);
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.strong(grid::header(&live));
                grid::show_legend(ui);
                action = bulk::show(ui, &self.selection, &t.record);
                ui.add_space(4.0);
                clicked = grid::show(ui, &grid_rows, self.selection.starts());
                ui.add_space(8.0);
                // D-27: end-of-day controls.
                ui.horizontal(|ui| {
                    let more = andon::extend_minutes(t);
                    extend = ui
                        .add_enabled(more > 0, egui::Button::new(andon::extend_label(more)))
                        .clicked();
                    if !ended {
                        end_now = ui.button("End day now").clicked();
                    }
                });
                // Remove blocks at the start of the day (e.g. a day started too early).
                ui.horizontal(|ui| {
                    ui.label("Remove blocks before");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.trim_input)
                            .hint_text("09:00")
                            .desired_width(60.0),
                    );
                    trim = ui.button("Remove").clicked();
                });
            });
            if extend {
                t.extend_one_block(now);
            }
            if trim {
                match start::parse_hhmm(&self.trim_input) {
                    None => self.messages.push("Enter the time as HH:MM, for example 09:00.".into()),
                    Some(at) => match t.trim_start_to(at) {
                        Ok(()) => {
                            self.messages.push(format!("Removed the blocks before {}.", hhmm(at)));
                            self.trim_input.clear();
                        }
                        Err(e) => self.messages.push(format!("Couldn't remove blocks: {e}.")),
                    },
                }
            }
            if end_now {
                day_end_notices = t.end_now(now);
            }
            match action {
                Some(bulk::Action::Apply(change)) => {
                    self.selection.apply(&mut t.record, change);
                }
                Some(bulk::Action::Clear) => self.selection.clear(),
                None => {}
            }
            if let Some(c) = clicked {
                let selectable =
                    editor::Editor::selectable(&t.record, &live, c.start, now, t.mode());
                if self.selection.route(c, selectable) {
                    self.editor =
                        editor::Editor::open(&t.record, &live, c.start, now, t.mode());
                }
            }
        });

        self.note(day_end_notices);

        if let Some(mut ed) = self.editor.take() {
            match editor::show(ctx, &mut ed) {
                editor::Outcome::Open => self.editor = Some(ed),
                editor::Outcome::Cancel => {}
                editor::Outcome::Save => {
                    let saved = match (&ed.kind, self.tracker.as_mut()) {
                        (editor::Kind::Running, _) | (_, None) => Ok(()),
                        (_, Some(t)) => ed.save(&mut t.record),
                    };
                    if let Err(e) = saved {
                        ed.error = Some(e);
                        self.editor = Some(ed);
                    }
                }
            }
        }

        self.save_if_changed();
        self.save_calendar_if_changed();
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820.0, 560.0])
            // An empty icon tells eframe to leave the Dock icon alone, so the
            // bundle's AppIcon stays instead of eframe's default "e" logo.
            .with_icon(egui::IconData::default())
            .with_visible(!lifecycle::start_hidden(
                std::env::var(lifecycle::HIDDEN_ENV).ok().as_deref(),
            )),
        ..Default::default()
    };
    eframe::run_native(
        "Personal OEE",
        options,
        Box::new(|cc| {
            let app = App::new(cc.egui_ctx.clone());
            theme::apply(&cc.egui_ctx, app.settings.theme);
            Ok(Box::new(app))
        }),
    )
}

/// The system clock in nanoseconds, for member ids that only need to differ.
fn nanos_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}

/// A typed folder path may start with `~`.
fn expand_home(path: &str) -> std::path::PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::PathBuf::from(home).join(rest),
        _ => std::path::PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::{hm, Settings};

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, d).unwrap()
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oee-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// T-04: a data folder whose person is in Team A from `from`, with the
    /// team folder beside it. Returns (data folder, team folder).
    fn in_a_team(name: &str, from: NaiveDate) -> (std::path::PathBuf, std::path::PathBuf) {
        use oee_core::{MemberId, TeamId};
        use oee_store::membership::{Membership, Memberships};
        use oee_store::team::{FolderChannel, TeamChannel, TeamConfig};
        let base = temp_dir(name);
        let (data, shared) = (base.join("data"), base.join("team-a"));
        let team = TeamId::new("team-a").unwrap();
        FolderChannel::create(&shared, &TeamConfig::new(team.clone(), "Team A", from, 20, 20)).unwrap();
        let mut ms = Memberships::default();
        let member = MemberId::new("ana-1").unwrap();
        ms.join(Membership { team, team_name: "Team A".into(), member, name: "Ana".into(), folder: shared.clone(), from, to: None, replaces: None, settings_before: None }, from)
            .unwrap();
        store::Store::new(&data).save_memberships(&ms).unwrap();
        let _ = FolderChannel::new(&shared).team().unwrap();
        (data, shared)
    }

    /// A second team, Team B on 40-minute blocks, beside Team A.
    fn team_b(data: &std::path::Path) -> std::path::PathBuf {
        use oee_core::TeamId;
        use oee_store::team::{FolderChannel, TeamConfig};
        let b = data.parent().unwrap().join("team-b");
        let from = Local::now().date_naive() - chrono::Duration::days(30);
        FolderChannel::create(&b, &TeamConfig::new(TeamId::new("team-b").unwrap(), "Team B", from, 40, 10)).unwrap();
        b
    }

    #[test]
    fn moving_team_after_starting_today_waits_for_tomorrow_and_can_be_cancelled() {
        use team_screen::TeamAction;
        let today = Local::now().date_naive();
        let (data, _) = in_a_team("move-picker", today - chrono::Duration::days(30));
        let b = team_b(&data);
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(15, 0));
        app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));
        app.save_if_changed();

        app.team_form.folder = b.display().to_string();
        app.team_form.name = "Ana".into();
        app.team_action(TeamAction::Check);
        let warning = app.team_form.plan.as_ref().expect("a plan").warning();
        assert!(warning.contains("from Team A to Team B from tomorrow"), "{warning}");
        assert!(warning.contains("Today and earlier days stay with Team A"), "{warning}");
        // T-Q12: the old team's days can still be edited inside its edit window.
        assert!(warning.contains("You can still change them until its edit window locks them"), "{warning}");
        assert!(!warning.contains("no longer"), "{warning}");
        // Nothing changes until the warning is confirmed.
        assert!(store::Store::new(&data).load_memberships().unwrap().pending(today).is_none());

        app.team_action(TeamAction::Join);
        let ms = store::Store::new(&data).load_memberships().unwrap();
        assert_eq!(ms.on(today).map(|m| m.team_name.as_str()), Some("Team A"));
        assert_eq!(ms.pending(today).map(|m| m.team_name.as_str()), Some("Team B"));
        assert_eq!(app.settings.core.cycle_minutes, 40);

        app.team_action(TeamAction::CancelMove);
        let ms = store::Store::new(&data).load_memberships().unwrap();
        assert!(ms.pending(today).is_none());
        assert_eq!(ms.open().map(|m| m.team_name.as_str()), Some("Team A"));
        assert_eq!(app.settings.core.cycle_minutes, 20);

        app.team_action(TeamAction::AskLeave);
        assert!(app.team_form.leave_warning.as_deref().is_some_and(|w| w.contains("leave Team A from tomorrow")));
        app.team_action(TeamAction::Leave);
        assert!(store::Store::new(&data).load_memberships().unwrap().open().is_none());
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn starting_the_day_between_next_and_join_moves_the_join_to_tomorrow_and_shows_it_first() {
        // T-10: the plan from Next said "from today"; the day is started before Join.
        use team_screen::TeamAction;
        let today = Local::now().date_naive();
        let (data, _) = in_a_team("stale-plan", today - chrono::Duration::days(30));
        let b = team_b(&data);
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(8, 0));
        app.team_form.folder = b.display().to_string();
        app.team_form.name = "Ana".into();
        app.team_action(TeamAction::Check);
        assert!(app.team_form.plan.as_ref().unwrap().today_counts());

        app.tracker = Some(oee_store::moves::start_day(&store::Store::new(&data), today, hm(9, 0), vec![], app.settings.core).0);
        app.save_if_changed();

        // Join doesn't save: it shows the new warning instead.
        app.team_action(TeamAction::Join);
        let s = store::Store::new(&data);
        assert!(s.load_memberships().unwrap().pending(today).is_none(), "nothing saved yet");
        assert_eq!(oee_store::moves::team_for(&s, today).map(|t| t.to_string()), Some("team-a".into()));
        let plan = app.team_form.plan.as_ref().expect("the new plan, to confirm");
        assert!(!plan.today_counts());
        assert!(plan.warning().contains("from tomorrow"), "{}", plan.warning());
        assert!(app.team_form.error.as_deref().is_some_and(|e| e.contains("changed")));

        // Confirming that one saves it, from tomorrow; today stays with Team A.
        app.team_action(TeamAction::Join);
        let ms = s.load_memberships().unwrap();
        assert_eq!(ms.on(today).map(|m| m.team_name.as_str()), Some("Team A"));
        assert_eq!(ms.pending(today).map(|m| m.team_name.as_str()), Some("Team B"));
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_change_to_teams_json_between_next_and_join_is_kept() {
        // T-10: the person leaves Team A (the CLI, say) while the move warning is showing.
        use team_screen::TeamAction;
        let today = Local::now().date_naive();
        let (data, _) = in_a_team("stale-teams-json", today - chrono::Duration::days(30));
        let b = team_b(&data);
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(8, 0));
        app.team_form.folder = b.display().to_string();
        app.team_form.name = "Ana".into();
        app.team_action(TeamAction::Check);
        assert!(app.team_form.plan.as_ref().unwrap().ended.is_some(), "a move from Team A");

        let s = store::Store::new(&data);
        oee_store::moves::leave(&s, today, true).unwrap();
        app.team_action(TeamAction::Join);
        // The leave is still there, and the warning is now a plain join.
        let plan = app.team_form.plan.as_ref().expect("the new plan, to confirm");
        assert!(plan.ended.is_none());
        assert!(s.load_memberships().unwrap().open().is_none());

        app.team_action(TeamAction::Join);
        let ms = s.load_memberships().unwrap();
        assert_eq!(ms.on(today).map(|m| m.team_name.as_str()), Some("Team B"));
        let a = ms.entries.iter().find(|m| m.team_name == "Team A").unwrap();
        assert_eq!(a.to, Some(today - chrono::Duration::days(1)), "the leave's last day is kept");
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn moving_team_before_starting_today_counts_today_for_the_new_team() {
        use team_screen::TeamAction;
        let today = Local::now().date_naive();
        let (data, _) = in_a_team("move-early-picker", today - chrono::Duration::days(30));
        let b = team_b(&data);
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(8, 0));
        app.team_form.folder = b.display().to_string();
        app.team_form.name = "Ana".into();
        app.team_action(TeamAction::Check);
        assert!(app.team_form.plan.as_ref().unwrap().warning().contains("from today"));
        app.team_action(TeamAction::Join);
        let s = store::Store::new(&data);
        assert_eq!(oee_store::moves::team_for(&s, today).map(|t| t.to_string()), Some("team-b".into()));
        let (t, _) = oee_store::moves::start_day(&s, today, hm(9, 0), vec![], app.settings.core);
        assert_eq!((t.record.team.map(|t| t.to_string()), t.record.cycle_minutes), (Some("team-b".into()), 40));

        // A folder with no team says so.
        app.team_form.folder = data.parent().unwrap().join("nowhere").display().to_string();
        app.team_action(TeamAction::Check);
        assert!(app.team_form.error.as_deref().is_some_and(|e| e.starts_with("There is no team")));
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_new_date_publishes_the_day_before_whole() {
        let today = Local::now().date_naive();
        let yesterday = today - chrono::Duration::days(1);
        let (data, shared) = in_a_team("rollover-publish", today - chrono::Duration::days(30));
        let mut app = App::open(Some(store::Store::new(&data)), yesterday, hm(10, 0));
        app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));
        app.save_if_changed();
        app.finish_publishing();
        // Its summary left at 10:00, as if published during the day.
        let days = Days::new(store::Store::new(&data), oee_store::publish::Publisher::new("test"));
        days.publish(yesterday, Now { date: yesterday, minutes: hm(10, 0) }, Settings::default());
        let file = shared.join("members/ana-1/days").join(format!("{yesterday}.json"));
        let points = |f: &std::path::Path| -> u64 {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
            v["inputs"]["work_points"].as_u64().unwrap()
        };
        let part = points(&file);

        app.roll_over_if_new_day(today, hm(8, 0));
        app.finish_publishing();
        assert!(points(&file) > part, "still {part} points");
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn a_day_the_outbox_publishes_lets_the_folder_message_come_back() {
        // No day running (a Saturday, say): only a past day is published.
        let today = Local::now().date_naive();
        let friday = today - chrono::Duration::days(1);
        let (data, shared) = in_a_team("outbox-message", today - chrono::Duration::days(30));
        store::Store::new(&data).save_day(friday, &oee_core::DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(10, 0));
        let away = shared.with_extension("away");
        let reach = |app: &App| app.messages.iter().filter(|m| m.starts_with("Couldn't reach Team A's folder")).count();

        // The folder is away: editing Friday says so, and Friday waits in the outbox.
        std::fs::rename(&shared, &away).unwrap();
        app.publish(friday);
        app.finish_publishing();
        assert_eq!(reach(&app), 1, "{:?}", app.messages);

        // It's back: the once-a-minute work publishes Friday from the outbox.
        std::fs::rename(&away, &shared).unwrap();
        app.publishing.send(publish_worker::Job::Minute { now: Now { date: today, minutes: hm(10, 1) }, local: app.settings.core });
        app.finish_publishing();
        assert!(shared.join("members/ana-1/days").join(format!("{friday}.json")).exists());

        // Away again, and Friday is edited again: said again.
        std::fs::rename(&shared, &away).unwrap();
        app.publish(friday);
        app.finish_publishing();
        assert_eq!(reach(&app), 2, "{:?}", app.messages);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn saving_today_publishes_it_to_the_team() {
        let today = Local::now().date_naive();
        let (data, shared) = in_a_team("publish-today", today - chrono::Duration::days(30));
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(10, 0));
        app.now = hm(10, 0);
        app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));
        app.save_if_changed();
        app.finish_publishing();
        let file = shared.join("members/ana-1/days").join(format!("{today}.json"));
        assert!(file.exists(), "no summary at {}", file.display());
        assert!(app.messages.iter().all(|m| !m.contains("Team A")), "{:?}", app.messages);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn editing_a_day_older_than_the_edit_window_says_its_summary_is_locked() {
        let today = Local::now().date_naive();
        let old = today - chrono::Duration::days(20);
        let (data, shared) = in_a_team("publish-locked", old - chrono::Duration::days(1));
        let s = store::Store::new(&data);
        s.save_day(old, &oee_core::DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(10, 0));
        app.open_day(old);
        let pd = app.past_day.as_mut().unwrap();
        pd.record.as_mut().unwrap().add_downtime(hm(10, 0), hm(10, 40));
        app.save_past_day_if_changed();
        app.finish_publishing();
        assert!(app.messages.iter().any(|m| m.ends_with("saved here, but its summary is locked.")), "{:?}", app.messages);
        assert!(!shared.join("members/ana-1/days").join(format!("{old}.json")).exists());
        // Saying it once is enough.
        let count = app.messages.len();
        app.publish(old);
        app.finish_publishing();
        assert_eq!(app.messages.len(), count);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn editing_a_past_day_publishes_the_edit_to_the_team() {
        let today = Local::now().date_naive();
        let past = today - chrono::Duration::days(3);
        let (data, shared) = in_a_team("publish-past", past - chrono::Duration::days(1));
        store::Store::new(&data).save_day(past, &oee_core::DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
        let mut app = App::open(Some(store::Store::new(&data)), today, hm(10, 0));
        app.open_day(past);
        let pd = app.past_day.as_mut().unwrap();
        pd.record.as_mut().unwrap().add_downtime(hm(10, 0), hm(10, 40));
        app.save_past_day_if_changed();
        app.finish_publishing();
        let file = shared.join("members/ana-1/days").join(format!("{past}.json"));
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        // The whole day, less the two lost blocks.
        assert_eq!(v["inputs"]["work_points"], 24);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    #[test]
    fn opens_on_not_started_when_nothing_is_saved() {
        let dir = temp_dir("fresh");
        let app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert!(app.tracker.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_date_saves_yesterday_and_starts_fresh() {
        let dir = temp_dir("roll");
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));

        app.roll_over_if_new_day(date(30), hm(8, 50));
        assert_eq!(app.today, date(30));
        assert!(app.tracker.is_none());
        let saved = store::Store::new(&dir).load_day(date(29)).unwrap();
        assert!(saved.is_some());

        // Coming back to the old date's file later reopens it.
        app.roll_over_if_new_day(date(29), hm(10, 0));
        assert!(app.tracker.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_day_does_not_keep_a_start_time_typed_or_defaulted_earlier() {
        // Bug: the Not started screen fills its Start time box with "now" once
        // (`start_input.get_or_insert_with`) and never refreshes it. If the app
        // renders that screen at 01:00 (a dark wake, or a rollover while the
        // window is open), the box keeps "01:00" until the morning, and Start
        // day then begins the day at 01:00 instead of the real time.
        let dir = temp_dir("stale-start");
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));
        app.start_input = Some("01:00".into());

        app.roll_over_if_new_day(date(30), hm(1, 0));

        assert!(app.start_input.is_none(), "stale start time survived the new day");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_made_on_disk_is_picked_up_unless_the_app_has_its_own() {
        let dir = temp_dir("reload");
        let store = store::Store::new(&dir);
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert!(app.tracker.is_none());
        assert!(!app.reload_if_changed_on_disk(hm(9, 0)));

        // Another program starts the day.
        let record = oee_core::DayRecord::new(hm(9, 0), hm(17, 40), vec![]);
        store.save_day(date(29), &record).unwrap();
        assert!(app.reload_if_changed_on_disk(hm(9, 0)));
        assert!(app.tracker.is_some());
        assert!(!app.reload_if_changed_on_disk(hm(9, 0)), "nothing changed since");

        // Another program edits a block; the app shows it.
        let mut edited = record.clone();
        edited.set_note(hm(9, 0), Some("from the CLI".into())).unwrap();
        store.save_day(date(29), &edited).unwrap();
        assert!(app.reload_if_changed_on_disk(hm(9, 0)));
        assert_eq!(app.tracker.as_ref().unwrap().record, edited);

        // The app has an unsaved change of its own: the file does not win.
        app.tracker.as_mut().unwrap().record.set_note(hm(9, 20), Some("mine".into())).unwrap();
        let mut theirs = edited.clone();
        theirs.set_note(hm(9, 40), Some("theirs".into())).unwrap();
        store.save_day(date(29), &theirs).unwrap();
        assert!(!app.reload_if_changed_on_disk(hm(9, 0)));
        assert_eq!(app.tracker.as_ref().unwrap().record.blocks()[1].note.as_deref(), Some("mine"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_day_is_never_saved_over() {
        // A damaged file, and one written by a newer version.
        for (name, bad) in [("damaged", "{ nope"), ("newer", r#"{ "version": 999 }"#)] {
            let dir = temp_dir(name);
            std::fs::create_dir_all(dir.join("days")).unwrap();
            let file = dir.join("days/2026-10-29.json");
            std::fs::write(&file, bad).unwrap();
            let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));

            // What pressing Start day does, then the end-of-frame save.
            app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));
            app.save_if_changed();
            app.save_if_changed();

            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad, "{name}");
            let warnings = app.messages.iter().filter(|m| m.contains("won't save over it")).count();
            assert_eq!(warnings, 1, "{name}: told once, not every frame: {:?}", app.messages);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn start_day_is_blocked_until_the_bad_file_is_fixed_or_moved() {
        let dir = temp_dir("blocked");
        std::fs::create_dir_all(dir.join("days")).unwrap();
        let file = dir.join("days/2026-10-29.json");
        std::fs::write(&file, "{ nope").unwrap();
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert!(app.unreadable.is_some());

        // Moved aside: starting is allowed again.
        std::fs::remove_file(&file).unwrap();
        app.reload_if_changed_on_disk(hm(9, 0));
        assert!(app.unreadable.is_none() && app.tracker.is_none());

        // Damaged while the Start screen is showing: blocked again.
        std::fs::write(&file, "{ nope").unwrap();
        app.reload_if_changed_on_disk(hm(9, 0));
        assert!(app.unreadable.is_some());

        // Repaired: the day loads.
        let record = oee_core::DayRecord::new(hm(9, 0), hm(17, 40), vec![]);
        store::Store::new(&dir).save_day(date(29), &record).unwrap();
        assert!(app.reload_if_changed_on_disk(hm(9, 0)));
        assert!(app.unreadable.is_none() && app.tracker.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_day_is_not_blocked_by_yesterdays_bad_file() {
        let dir = temp_dir("next");
        std::fs::create_dir_all(dir.join("days")).unwrap();
        std::fs::write(dir.join("days/2026-10-29.json"), "{ nope").unwrap();
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.roll_over_if_new_day(date(30), hm(8, 0));
        assert!(app.unreadable.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_past_day_that_turns_unreadable_is_not_saved_over() {
        let dir = temp_dir("past-bad");
        let store = store::Store::new(&dir);
        let record = oee_core::DayRecord::new(hm(9, 0), hm(17, 40), vec![]);
        store.save_day(date(28), &record).unwrap();
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.open_day(date(28));
        let file = dir.join("days/2026-10-28.json");
        std::fs::write(&file, "{ nope").unwrap();

        let open = app.past_day.as_mut().unwrap().record.as_mut().unwrap();
        open.set_note(hm(9, 0), Some("edit".into())).unwrap();
        app.save_past_day_if_changed();
        app.save_past_day_if_changed();

        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ nope");
        assert_eq!(app.messages.iter().filter(|m| m.contains("won't save over it")).count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_last_tab_is_remembered() {
        let dir = temp_dir("tab");
        let store = store::Store::new(&dir);
        store.save_ui(&tabs::UiState { tab: tabs::Tab::Calendar }).unwrap();
        let app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert_eq!(app.tab, tabs::Tab::Calendar);
        let _ = std::fs::remove_dir_all(dir);
        let app = App::open(None, date(29), hm(9, 0));
        assert_eq!(app.tab, tabs::Tab::Today);
    }

    #[test]
    fn the_calendar_loads_at_launch_and_saves_when_changed() {
        use oee_core::{PlannedKind, PlannedWindow, Weekday};
        let dir = temp_dir("cal");
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert_eq!(app.calendar, Default::default());

        let lunch = PlannedWindow::new(hm(12, 0), hm(13, 0), PlannedKind::Break, "Lunch");
        let id = app.calendar.add(Weekday::Thu, lunch.clone());
        app.save_calendar_if_changed();

        let mut again = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert_eq!(again.calendar.windows_for(Weekday::Thu), vec![lunch]);
        again.calendar.remove(id);
        again.save_calendar_if_changed();
        let third = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert!(third.calendar.windows_for(Weekday::Thu).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saved_settings_apply_to_new_days_and_survive_a_restart() {
        let dir = temp_dir("settings");
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.settings_form.target = "25".into();
        app.settings_form.end = "17:00".into();
        app.apply_settings();
        assert_eq!(app.settings_form.error, None);
        assert!(app.settings_form.saved);
        assert_eq!(app.settings.core.base_target, 25);

        let again = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        assert_eq!(again.settings.core.base_target, 25);
        assert_eq!(again.settings.core.default_end, hm(17, 0));
        assert_eq!(again.settings_form.target, "25");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_settings_change_and_save_nothing() {
        let dir = temp_dir("badsettings");
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.settings_form.target = "0".into();
        app.apply_settings();
        assert!(app.settings_form.error.as_deref().unwrap().contains("daily target"));
        assert!(!app.settings_form.saved);
        assert_eq!(app.settings, Default::default());
        assert_eq!(store::Store::new(&dir).load_settings().unwrap(), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn same_date_changes_nothing() {
        let dir = temp_dir("same");
        let mut app = App::open(Some(store::Store::new(&dir)), date(29), hm(9, 0));
        app.tracker = Some(Tracker::start_day(hm(9, 0), vec![], Settings::default()));
        app.roll_over_if_new_day(date(29), hm(9, 5));
        assert!(app.tracker.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
