//! The Team tab (docs/TEAM_PLAN.md, T-06): the team's week pooled, today so
//! far, where time was lost, a row per member, and who is in the team. The
//! figures come from `oee_store::team_report`, the same as `office-oee team
//! report`, so the two always agree.

use chrono::{Duration, NaiveDate};
use eframe::egui::{self, RichText};
use oee_core::{Settings, TeamTotals};
use oee_store::store::Store;
use oee_store::team::{FolderChannel, TeamChannel};
use oee_store::team_report::{team_report, TeamReport};

use crate::tiles::{self, pct, Tile};
use crate::week_screen::{self, Bar};

/// One member's row in the week table.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberLine {
    pub name: String,
    pub former: bool,
    pub days: usize,
    pub availability: String,
    pub efficiency: String,
    pub quality: String,
    pub oee: String,
    pub points: String,
}

/// One person in the team, worked this week or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonLine {
    pub name: String,
    /// "Joined 4 Jan", "Former member, last day 8 Jan" or "Joins 12 Jan".
    pub status: String,
    pub last_published: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TeamView {
    pub team_name: String,
    /// "20-minute blocks · target 20 of 26 possible · edit window 14 days".
    pub setting: String,
    /// A cycle time and target change waiting to start, with a warning if it can't be reached.
    pub pending: Option<String>,
    pub subline: String,
    pub tiles: [Tile; 4],
    pub today: Option<String>,
    pub losses: Vec<Bar>,
    pub members: Vec<MemberLine>,
    pub team_row: MemberLine,
    pub people: Vec<PersonLine>,
    /// Plain notes: skipped days, mixed rules, files not synced yet.
    pub notes: Vec<String>,
    /// The person's move to another team, waiting to start.
    pub moving: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TeamState {
    /// Not in a team on the week shown or now.
    NoTeam,
    /// In a team, but its folder can't be read.
    Unreachable { team_name: String, why: String },
    Ready(Box<TeamView>),
}

fn line(name: String, former: bool, t: &TeamTotals) -> MemberLine {
    let m = &t.metrics;
    MemberLine {
        name,
        former,
        days: t.member_days,
        availability: pct(m.availability),
        efficiency: pct(m.efficiency),
        quality: pct(m.quality),
        oee: pct(m.oee),
        points: format!("{}/{}", t.inputs.work_points, t.inputs.target_points),
    }
}

fn subline(t: &TeamTotals) -> String {
    match (t.member_days, t.members) {
        (0, _) => "No team days this week".into(),
        (1, _) => "Pooled from 1 member-day, days off left out".into(),
        (d, 1) => format!("Pooled from {d} days of 1 member, days off left out"),
        (d, m) => format!("Pooled from {d} member-days of {m} members, days off left out"),
    }
}

fn short(d: NaiveDate) -> String {
    d.format("%-d %b").to_string()
}

/// Build the Team tab for the week starting `monday`. `today` and `now` are the clock.
pub fn build(store: &Store, monday: NaiveDate, today: NaiveDate, local: Settings) -> TeamState {
    let Ok(ms) = store.load_memberships() else { return TeamState::NoTeam };
    let sunday = monday + Duration::days(6);
    let Some(m) = ms.on(sunday.min(today)).or_else(|| ms.on(monday)).or_else(|| ms.open()) else {
        return TeamState::NoTeam;
    };
    let ch = FolderChannel::new(&m.folder);
    let report = match team_report(&ch, monday, sunday) {
        Ok(r) => r,
        Err(e) => return TeamState::Unreachable { team_name: m.team_name.clone(), why: e.to_string() },
    };
    let today_report = if (monday..=sunday).contains(&today) { team_report(&ch, today, today).ok() } else { None };
    let infos = ch.members().unwrap_or_default();
    // T-11: from file names only; the tab rebuilds every few seconds.
    let published = ch.last_published().unwrap_or_default();
    TeamState::Ready(Box::new(view(&report, today_report.as_ref(), &infos, &published, today, local, ms.pending(today))))
}

/// Figures the tab shows, and which week and build they came from.
pub struct Loaded {
    pub at: std::time::Instant,
    pub monday: NaiveDate,
    generation: u64,
    pub state: TeamState,
}

/// T-11: builds the Team tab on a background thread, because the team folder
/// may be slow to read (a sync folder fetching a file, a network drive). The
/// window keeps showing the last figures until new ones arrive.
#[derive(Default)]
pub struct TeamLoader {
    shown: Option<Loaded>,
    /// The build in flight: its week, its generation, and where it will send the result.
    job: Option<(NaiveDate, u64, std::sync::mpsc::Receiver<TeamState>)>,
    /// Raised by [`TeamLoader::invalidate`]; figures from an older one are rebuilt.
    generation: u64,
}

impl TeamLoader {
    /// The figures shown are out of date (a join, a move, a leave): rebuild them.
    pub fn invalidate(&mut self) {
        self.generation += 1;
    }

    /// The last figures built, if any.
    pub fn shown(&self) -> Option<&Loaded> {
        self.shown.as_ref()
    }

    /// Take a finished build, and start one when the figures shown are for
    /// another week, invalidated, or older than `max_age`. Never waits.
    /// `data` is the data folder, or `None` when there is none.
    pub fn poll(&mut self, data: Option<&std::path::Path>, monday: NaiveDate, today: NaiveDate, local: Settings, max_age: std::time::Duration) {
        use std::sync::mpsc::TryRecvError;
        if let Some((m, g, rx)) = self.job.take() {
            match rx.try_recv() {
                Ok(state) => self.shown = Some(Loaded { at: std::time::Instant::now(), monday: m, generation: g, state }),
                Err(TryRecvError::Empty) => self.job = Some((m, g, rx)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let fresh = self
            .shown
            .as_ref()
            .is_some_and(|s| s.monday == monday && s.generation == self.generation && s.at.elapsed() < max_age);
        let running = self.job.as_ref().is_some_and(|(m, g, _)| *m == monday && *g == self.generation);
        if fresh || running {
            return;
        }
        let Some(root) = data.map(std::path::Path::to_path_buf) else {
            self.shown = Some(Loaded { at: std::time::Instant::now(), monday, generation: self.generation, state: TeamState::NoTeam });
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // The receiver may be gone (another week was picked): nothing to do then.
            let _ = tx.send(build(&Store::new(root), monday, today, local));
        });
        self.job = Some((monday, self.generation, rx));
    }

    /// Wait for the build in flight and take it (tests only).
    #[cfg(test)]
    pub fn wait(&mut self) {
        if let Some((m, g, rx)) = self.job.take() {
            if let Ok(state) = rx.recv() {
                self.shown = Some(Loaded { at: std::time::Instant::now(), monday: m, generation: g, state });
            }
        }
    }
}

fn view(
    r: &TeamReport,
    today_report: Option<&TeamReport>,
    infos: &[oee_store::team::MemberInfo],
    published: &std::collections::BTreeMap<oee_core::MemberId, NaiveDate>,
    today: NaiveDate,
    local: Settings,
    moving: Option<&oee_store::membership::Membership>,
) -> TeamView {
    let max = |cycle: u32| Settings { cycle_minutes: cycle, ..local }.max_points();
    let now_setting = r.config.setting_on(today);
    let setting = format!(
        "{}-minute blocks · target {} of {} possible · edit window {} days",
        now_setting.cycle_minutes,
        now_setting.base_target,
        max(now_setting.cycle_minutes),
        r.config.edit_window_days
    );
    let pending = r.config.pending(today).map(|p| {
        let most = max(p.cycle_minutes);
        let warn = if p.base_target > most { " ⚠ can't be reached in a normal day" } else { "" };
        format!("From {}: {}-minute blocks, target {} of {most} possible{warn}", short(p.from), p.cycle_minutes, p.base_target)
    });
    let mut notes = Vec::new();
    for k in &r.skipped {
        notes.push(format!("Left out: {} on {}: {}.", k.name, short(k.date), k.reason));
    }
    if r.mixed_rules() {
        let v: Vec<String> = r.rules_versions.iter().map(|v| format!("v{v}")).collect();
        notes.push(format!("This week mixes days scored with rules {}.", v.join(" and ")));
    }
    if r.not_ready > 0 {
        notes.push(format!("{} day file(s) haven't finished syncing; they'll count once they have.", r.not_ready));
    }
    let mut people: Vec<PersonLine> = infos
        .iter()
        .map(|i| {
            let status = match i.left {
                Some(l) if l < today => format!("Former member, last day {}", short(l)),
                Some(l) => format!("Leaving, last day {}", short(l)),
                None if i.joined > today => format!("Joins {}", short(i.joined)),
                None => format!("Joined {}", short(i.joined)),
            };
            let last = published.get(&i.id).copied();
            PersonLine {
                name: i.name.clone(),
                status,
                last_published: last.map_or_else(|| "nothing yet".into(), |d| format!("last day {}", short(d))),
            }
        })
        .collect();
    people.sort_by(|a, b| a.name.cmp(&b.name));
    TeamView {
        team_name: r.config.name.clone(),
        setting,
        pending,
        subline: subline(&r.pooled),
        tiles: tiles::tiles(&r.pooled.inputs, &r.pooled.metrics, true),
        today: today_report.filter(|t| t.pooled.member_days > 0).map(|t| {
            format!("Today so far: OEE {} from {} member(s)", pct(t.pooled.metrics.oee), t.pooled.members)
        }),
        losses: week_screen::loss_bars(&r.pooled.inputs, r.pooled.inputs.rework_points * now_setting.cycle_minutes),
        members: r.members.iter().map(|m| line(m.name.clone(), m.former, &m.totals)).collect(),
        team_row: line(format!("{} (pooled)", r.config.name), false, &r.pooled),
        people,
        notes,
        moving: moving.map(|m| format!("Your move to {} starts {}.", m.team_name, short(m.from))),
    }
}

/// T-08: the team picker's state, kept by the app between frames.
#[derive(Debug, Default)]
pub struct TeamForm {
    /// The open picker: the shared folder and the name to join as.
    pub open: bool,
    pub folder: String,
    pub name: String,
    /// A checked join or move, waiting for the person to confirm the warning.
    pub plan: Option<oee_store::moves::JoinPlan>,
    /// Shown when "Leave team" is pressed, waiting for confirmation.
    pub leave_warning: Option<String>,
    pub error: Option<String>,
}

/// What the person pressed on the Team tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAction {
    Week(NaiveDate),
    /// Read the folder's team and work out the join, to show the warning.
    Check,
    /// Confirm the checked join or move.
    Join,
    CancelMove,
    AskLeave,
    Leave,
    /// Close the picker or a warning without changing anything.
    Dismiss,
}

/// The picker: a waiting move with its cancel button, then the join form,
/// the warning to confirm, and Leave team.
fn picker(ui: &mut egui::Ui, form: &mut TeamForm, moving: Option<&str>, in_team: bool, act: &mut Option<TeamAction>) {
    if let Some(m) = moving {
        ui.horizontal(|ui| {
            ui.label(RichText::new(m).small());
            if ui.small_button("Cancel move").clicked() {
                *act = Some(TeamAction::CancelMove);
            }
        });
    }
    if let Some(e) = &form.error {
        crate::theme::error(ui, e);
    }
    if let Some(plan) = &form.plan {
        ui.label(RichText::new(format!("⚠ {}", plan.warning())).strong());
        ui.horizontal(|ui| {
            let verb = if plan.ended.is_some() { "Move team" } else { "Join team" };
            if ui.button(verb).clicked() {
                *act = Some(TeamAction::Join);
            }
            if ui.button("Cancel").clicked() {
                *act = Some(TeamAction::Dismiss);
            }
        });
        return;
    }
    if let Some(w) = &form.leave_warning {
        ui.label(RichText::new(format!("⚠ {w}")).strong());
        ui.horizontal(|ui| {
            if ui.button("Leave team").clicked() {
                *act = Some(TeamAction::Leave);
            }
            if ui.button("Cancel").clicked() {
                *act = Some(TeamAction::Dismiss);
            }
        });
        return;
    }
    if !form.open {
        ui.horizontal(|ui| {
            if ui.button(if in_team { "Move team…" } else { "Join a team…" }).clicked() {
                form.open = true;
            }
            if in_team && moving.is_none() && ui.button("Leave team…").clicked() {
                *act = Some(TeamAction::AskLeave);
            }
        });
        return;
    }
    egui::Grid::new("team-picker").num_columns(2).show(ui, |ui| {
        ui.label("Team folder");
        ui.add(egui::TextEdit::singleline(&mut form.folder).hint_text("~/Dropbox/Apps/personal-oee/team-a").desired_width(320.0));
        ui.end_row();
        ui.label("Your name");
        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(200.0));
        ui.end_row();
    });
    ui.horizontal(|ui| {
        let ready = !form.folder.trim().is_empty() && !form.name.trim().is_empty();
        if ui.add_enabled(ready, egui::Button::new("Next")).clicked() {
            *act = Some(TeamAction::Check);
        }
        if ui.button("Cancel").clicked() {
            *act = Some(TeamAction::Dismiss);
        }
    });
}

/// Draw the tab.
pub fn show(ui: &mut egui::Ui, state: &TeamState, monday: NaiveDate, form: &mut TeamForm) -> Option<TeamAction> {
    let mut act: Option<TeamAction> = None;
    match state {
        TeamState::NoTeam => {
            ui.heading("Team");
            ui.label("You're not in a team. Join one with its shared folder, for example in Dropbox.");
            ui.add_space(4.0);
            picker(ui, form, None, false, &mut act);
            return act;
        }
        TeamState::Unreachable { team_name, why } => {
            ui.heading(team_name);
            crate::theme::error(ui, &format!("Couldn't read the team folder: {why}"));
            ui.label("Your days are still saved here and will be published when the folder is back.");
            ui.add_space(4.0);
            picker(ui, form, None, true, &mut act);
            return act;
        }
        TeamState::Ready(_) => {}
    }
    let TeamState::Ready(v) = state else { return None };
    ui.horizontal(|ui| {
        ui.heading(&v.team_name);
    });
    ui.label(RichText::new(&v.setting).small());
    if let Some(p) = &v.pending {
        ui.label(RichText::new(p).small());
    }
    picker(ui, form, v.moving.as_deref(), true, &mut act);
    ui.add_space(4.0);
    let mut go: Option<NaiveDate> = None;
    ui.horizontal(|ui| {
        if ui.button("‹").clicked() {
            go = Some(oee_store::weekly::prev_week(monday));
        }
        ui.heading(week_screen::title(monday));
        if ui.button("›").clicked() {
            go = Some(oee_store::weekly::next_week(monday));
        }
    });
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.label(&v.subline);
        ui.add_space(6.0);
        tiles::show(ui, &v.tiles);
        if let Some(t) = &v.today {
            ui.add_space(4.0);
            ui.label(t);
        }
        for n in &v.notes {
            ui.label(RichText::new(n).small());
        }
        ui.add_space(10.0);
        ui.label(RichText::new("Each member").strong());
        egui::Grid::new("team-members").striped(true).num_columns(7).show(ui, |ui| {
            for h in ["Member", "Days", "Avail.", "Eff.", "Qual.", "OEE", "Points"] {
                ui.label(RichText::new(h).small());
            }
            ui.end_row();
            for m in v.members.iter().chain(std::iter::once(&v.team_row)) {
                let name = if m.former { format!("{} (former)", m.name) } else { m.name.clone() };
                let strong = std::ptr::eq(m, &v.team_row);
                for cell in [name, m.days.to_string(), m.availability.clone(), m.efficiency.clone(), m.quality.clone(), m.oee.clone(), m.points.clone()] {
                    ui.label(if strong { RichText::new(cell).strong() } else { RichText::new(cell) });
                }
                ui.end_row();
            }
        });
        ui.add_space(10.0);
        week_screen::show_loss_bars(ui, &v.losses);
        ui.add_space(10.0);
        ui.label(RichText::new("People").strong());
        for p in &v.people {
            ui.label(format!("{} · {} · {}", p.name, p.status, p.last_published));
        }
    });
    go.map(TeamAction::Week).or(act)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::{MemberId, TeamId};
    use oee_store::membership::{Membership, Memberships};
    use oee_store::team::{MemberInfo, SavedInputs, SavedLosses, TeamConfig, TeamDaySummary};

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    fn summary(member: &str, d: u32, idle: u32, points: u32) -> TeamDaySummary {
        TeamDaySummary {
            team: TeamId::new("team-a").unwrap(),
            member: MemberId::new(member).unwrap(),
            date: date(d),
            time_zone: String::new(),
            revision: 1,
            cycle_minutes: 20,
            rules_version: 1,
            app_version: String::new(),
            inputs: SavedInputs {
                day_minutes: 520,
                planned_minutes: 100,
                losses: SavedLosses { idle, ..Default::default() },
                work_points: points,
                rework_points: 0,
                target_points: 20,
            },
        }
    }

    /// Drives the real Team tab with pointer and keyboard events, finding
    /// widgets by their accessibility labels, as a person would.
    struct Screen {
        ctx: egui::Context,
        state: TeamState,
        form: TeamForm,
        time: f64,
        nodes: Vec<egui::accesskit::Node>,
    }

    impl Screen {
        fn new(state: TeamState) -> Self {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut s = Self { ctx, state, form: TeamForm::default(), time: 0.0, nodes: Vec::new() };
            s.frame(Vec::new());
            s
        }

        /// One frame with `events`. Returns what the tab asked the app to do.
        fn frame(&mut self, events: Vec<egui::Event>) -> Option<TeamAction> {
            self.time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(820.0, 560.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let (state, form) = (&self.state, &mut self.form);
            let mut act = None;
            let out = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| act = show(ui, state, date(4), form));
            });
            self.nodes = out.platform_output.accesskit_update.map(|u| u.nodes.into_iter().map(|(_, n)| n).collect()).unwrap_or_default();
            act
        }

        fn find(&self, pick: impl Fn(&egui::accesskit::Node) -> bool) -> &egui::accesskit::Node {
            self.nodes.iter().find(|n| pick(n)).expect("no such widget on screen")
        }

        fn button(&self, label: &str) -> &egui::accesskit::Node {
            self.find(|n| n.role() == egui::accesskit::Role::Button && n.name() == Some(label))
        }

        fn has_button(&self, label: &str) -> bool {
            self.nodes.iter().any(|n| n.role() == egui::accesskit::Role::Button && n.name() == Some(label))
        }

        /// Press and release the mouse on the middle of `node`. Returns any action.
        fn click_node(&mut self, pick: impl Fn(&egui::accesskit::Node) -> bool) -> Option<TeamAction> {
            let b = self.find(pick).bounds().expect("bounds");
            let pos = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let a = self.frame(vec![egui::Event::PointerMoved(pos), press(true)]);
            let b = self.frame(vec![press(false)]);
            let c = self.frame(Vec::new());
            a.or(b).or(c)
        }

        fn click(&mut self, label: &str) -> Option<TeamAction> {
            let label = label.to_string();
            self.click_node(move |n| n.role() == egui::accesskit::Role::Button && n.name() == Some(label.as_str()))
        }

        /// Click into the `nth` text field from the top and type `text`.
        fn type_into(&mut self, nth: usize, text: &str) {
            let mut fields: Vec<_> = self.nodes.iter().filter(|n| n.role() == egui::accesskit::Role::TextInput).filter_map(|n| n.bounds()).collect();
            fields.sort_by(|a, b| a.y0.total_cmp(&b.y0));
            let b = fields[nth];
            self.click_node(move |n| n.role() == egui::accesskit::Role::TextInput && n.bounds() == Some(b));
            self.frame(vec![egui::Event::Text(text.into())]);
            self.frame(Vec::new());
        }
    }

    #[test]
    fn next_on_the_team_picker_can_be_clicked_once_both_fields_are_filled() {
        let mut s = Screen::new(TeamState::NoTeam);
        assert_eq!(s.click("Join a team…"), None);
        assert!(s.form.open, "the picker opened");

        // Nothing typed: Next is shown but disabled, and clicking it does nothing.
        assert!(s.button("Next").is_disabled());
        assert_eq!(s.click("Next"), None);

        // Only the folder: still disabled.
        s.type_into(0, "~/Dropbox/team-a");
        assert_eq!(s.form.folder, "~/Dropbox/team-a");
        assert!(s.button("Next").is_disabled(), "disabled until the name is typed too");

        // Both: Next works and asks the app to check the folder.
        s.type_into(1, "Ana");
        assert_eq!(s.form.name, "Ana");
        assert!(!s.button("Next").is_disabled());
        assert_eq!(s.click("Next"), Some(TeamAction::Check));

        // The app checks the folder and keeps a plan: the warning and Join team show.
        let base = std::env::temp_dir().join(format!("oee-app-picker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let cfg = TeamConfig::new(TeamId::new("team-a").unwrap(), "Team A", date(1), 20, 20);
        FolderChannel::create(base.join("team-a"), &cfg).unwrap();
        let store = Store::new(base.join("data"));
        let settings = oee_store::settings::AppSettings::default();
        s.form.plan = Some(oee_store::moves::plan_join(&store, &settings, &base.join("team-a"), &cfg, "Ana", date(4), 1).unwrap());
        s.frame(Vec::new());
        assert!(!s.has_button("Next"));
        assert_eq!(s.click("Join team"), Some(TeamAction::Join));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn the_loader_builds_off_the_window_thread_and_rebuilds_only_when_needed() {
        // T-11.
        let dir = std::env::temp_dir().join(format!("oee-app-team-loader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let five = std::time::Duration::from_secs(5);
        let mut l = TeamLoader::default();

        // The first poll starts a build and returns without it.
        l.poll(Some(&dir), date(4), date(6), Settings::default(), five);
        assert!(l.job.is_some());
        l.wait();
        assert_eq!(l.shown().map(|s| (&s.state, s.monday)), Some((&TeamState::NoTeam, date(4))));

        // Fresh: nothing new started.
        l.poll(Some(&dir), date(4), date(6), Settings::default(), five);
        assert!(l.job.is_none());

        // Invalidated (a join, say): rebuilt, and the old figures stay shown meanwhile.
        l.invalidate();
        l.poll(Some(&dir), date(4), date(6), Settings::default(), five);
        assert!(l.job.is_some() && l.shown().is_some());
        l.wait();

        // Another week: rebuilt for that week.
        l.poll(Some(&dir), date(11), date(6), Settings::default(), five);
        assert_eq!(l.job.as_ref().map(|(m, _, _)| *m), Some(date(11)));
        l.wait();
        assert_eq!(l.shown().unwrap().monday, date(11));

        // No data folder: no team, straight away.
        let mut none = TeamLoader::default();
        none.poll(None, date(4), date(6), Settings::default(), five);
        assert_eq!(none.shown().map(|s| &s.state), Some(&TeamState::NoTeam));
    }

    #[test]
    fn the_tab_shows_the_same_numbers_as_the_team_report() {
        let base = std::env::temp_dir().join(format!("oee-app-team-screen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let shared = base.join("team-a");
        let team = TeamId::new("team-a").unwrap();
        let mut cfg = TeamConfig::new(team.clone(), "Team A", date(1), 20, 20);
        cfg.set_from(date(8), 40, 20);
        let ch = FolderChannel::create(&shared, &cfg).unwrap();
        for (id, name, left) in [("ana-1", "Ana", None), ("ben-1", "Ben", Some(date(5)))] {
            ch.save_member(&MemberInfo { id: MemberId::new(id).unwrap(), name: name.into(), joined: date(1), left }).unwrap();
        }
        ch.publish(&summary("ana-1", 4, 40, 15)).unwrap();
        ch.publish(&summary("ben-1", 4, 0, 17)).unwrap();
        ch.publish(&summary("ana-1", 6, 20, 16)).unwrap();
        let store = Store::new(base.join("data"));
        let mut ms = Memberships::default();
        ms.join(
            Membership { team, team_name: "Team A".into(), member: MemberId::new("ana-1").unwrap(), name: "Ana".into(), folder: shared.clone(), from: date(1), to: None, replaces: None, settings_before: None },
            date(1),
        )
        .unwrap();
        store.save_memberships(&ms).unwrap();

        let TeamState::Ready(v) = build(&store, date(4), date(6), Settings::default()) else { panic!("no team") };
        let r = team_report(&ch, date(4), date(10)).unwrap();
        assert_eq!(v.tiles[3].value, pct(r.pooled.metrics.oee));
        assert_eq!(v.team_row.oee, pct(r.pooled.metrics.oee));
        assert_eq!(v.team_row.points, "48/60");
        assert_eq!(v.members.len(), 2);
        assert_eq!((v.members[1].name.as_str(), v.members[1].former), ("Ben", true));
        assert_eq!(v.subline, "Pooled from 3 member-days of 2 members, days off left out");
        assert_eq!(v.setting, "20-minute blocks · target 20 of 26 possible · edit window 14 days");
        assert_eq!(v.pending.as_deref(), Some("From 8 Jan: 40-minute blocks, target 20 of 13 possible ⚠ can't be reached in a normal day"));
        assert_eq!(v.today.as_deref().map(|t| t.starts_with("Today so far: OEE")), Some(true));
        assert_eq!(v.people.iter().map(|p| p.status.as_str()).collect::<Vec<_>>(), ["Joined 1 Jan", "Former member, last day 5 Jan"]);
        assert_eq!(v.people[0].last_published, "last day 6 Jan");

        // Not in a team at all.
        assert_eq!(build(&Store::new(base.join("nobody")), date(4), date(6), Settings::default()), TeamState::NoTeam);
        // The folder gone.
        std::fs::rename(&shared, base.join("gone")).unwrap();
        assert!(matches!(build(&store, date(4), date(6), Settings::default()), TeamState::Unreachable { .. }));
        let _ = std::fs::remove_dir_all(base);
    }
}
