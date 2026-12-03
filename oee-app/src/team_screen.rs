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
        (1, _) => "Pooled from 1 member-day, holidays left out".into(),
        (d, 1) => format!("Pooled from {d} days of 1 member, holidays left out"),
        (d, m) => format!("Pooled from {d} member-days of {m} members, holidays left out"),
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
    let published = ch.fetch(NaiveDate::MIN, NaiveDate::MAX).map(|f| f.summaries).unwrap_or_default();
    TeamState::Ready(Box::new(view(&report, today_report.as_ref(), &infos, &published, today, local, ms.pending(today))))
}

fn view(
    r: &TeamReport,
    today_report: Option<&TeamReport>,
    infos: &[oee_store::team::MemberInfo],
    published: &[oee_store::team::TeamDaySummary],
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
            let last = published.iter().filter(|s| s.member == i.id).map(|s| s.date).max();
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
        losses: week_screen::loss_bars(&r.pooled.inputs, now_setting.cycle_minutes),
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

/// The picker: a pending move with its cancel button, then the join form,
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
            if ui.button(if in_team { "Change team…" } else { "Join a team…" }).clicked() {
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
            Membership { team, team_name: "Team A".into(), member: MemberId::new("ana-1").unwrap(), name: "Ana".into(), folder: shared.clone(), from: date(1), to: None, replaces: None },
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
        assert_eq!(v.subline, "Pooled from 3 member-days of 2 members, holidays left out");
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
