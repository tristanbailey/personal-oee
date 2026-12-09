//! Publishing a day's totals to its team (docs/TEAM_PLAN.md, T-04).
//!
//! After a day is saved, [`publish_day`] works out its totals and writes a
//! [`TeamDaySummary`] into the team folder, raising the revision only when the
//! totals change. A day is published only when:
//!
//! - it belongs to a team (`teams.json`): days up to and including the last
//!   day of a membership stay with that team after a move or leave (T-Q12),
//! - it is inside the team's edit window (older days are locked for the team),
//! - its cycle time is the team's on that date.
//!
//! If the team folder can't be read or written, the date goes into an outbox
//! (`outbox.json`) and [`flush_outbox`] tries again later. Publishing never
//! stops the day from being saved.

use std::collections::BTreeSet;
use std::io;

use chrono::NaiveDate;
use oee_core::{Settings, TeamId, Tracker, RULES_VERSION};
use serde::{Deserialize, Serialize};

use crate::membership::Memberships;
use crate::store::{read_json, write_json, Store};
use crate::team::{FolderChannel, SavedInputs, TeamChannel, TeamConfig, TeamDaySummary, TeamSetting};

/// What happened to a day's team day summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Published {
    /// The day doesn't belong to a team.
    NoTeam,
    /// Nothing is saved for the day (a day off): nothing to publish.
    NoDay,
    /// The day was deleted, so its summary was taken out of the team too.
    Withdrawn { team_name: String },
    /// The team already has these totals.
    Unchanged { team_name: String, revision: u32 },
    Published { team_name: String, revision: u32 },
    /// Older than the team's edit window: the team keeps the summary it has.
    Locked { team_name: String, age_days: i64, window_days: u32 },
    /// Scored with a cycle time the team doesn't use on that date.
    WrongCycle { team_name: String, day: u32, team: u32 },
    /// The team folder couldn't be reached; the date is in the outbox.
    Queued { team_name: String, reason: String },
}

impl Published {
    /// One plain sentence for the person.
    pub fn message(&self, date: NaiveDate) -> String {
        match self {
            Published::NoTeam => format!("{date} isn't in a team, so nothing was published."),
            Published::NoDay => format!("Nothing is saved for {date}, so nothing was published."),
            Published::Withdrawn { team_name } => format!("{date} was deleted, so it was taken out of {team_name}'s figures."),
            Published::Unchanged { team_name, .. } => format!("{team_name} already has {date} as it is."),
            Published::Published { team_name, revision } => format!("{date} published to {team_name} (revision {revision})."),
            Published::Locked { team_name, age_days, window_days } => format!(
                "{date} is {age_days} days old, outside {team_name}'s {window_days}-day edit window: saved here, but its summary is locked."
            ),
            Published::WrongCycle { team_name, day, team } => format!(
                "{date} uses {day}-minute blocks but {team_name} uses {team}, so it wasn't published."
            ),
            Published::Queued { team_name, reason } => {
                format!("Couldn't reach {team_name}'s folder ({reason}). {date} will be published when it's back.")
            }
        }
    }

    /// A short code for the CLI.
    pub fn code(&self) -> &'static str {
        match self {
            Published::NoTeam => "no_team",
            Published::NoDay => "no_day",
            Published::Withdrawn { .. } => "withdrawn",
            Published::Unchanged { .. } => "unchanged",
            Published::Published { .. } => "published",
            Published::Locked { .. } => "locked",
            Published::WrongCycle { .. } => "wrong_cycle",
            Published::Queued { .. } => "queued",
        }
    }
}

/// Who is publishing: fixed for a run of the app or CLI.
#[derive(Debug, Clone)]
pub struct Publisher {
    pub app_version: String,
    pub time_zone: String,
    /// The scoring rules days are published under: `oee_core::RULES_VERSION`.
    pub rules_version: u32,
}

impl Publisher {
    pub fn new(app_version: impl Into<String>) -> Self {
        Self { app_version: app_version.into(), time_zone: local_time_zone(), rules_version: RULES_VERSION }
    }
}

/// The machine's IANA time zone, for example "Europe/London": `TZ` if set,
/// else where `/etc/localtime` points. Empty if neither says.
pub fn local_time_zone() -> String {
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':');
        if !tz.is_empty() {
            return tz.to_string();
        }
    }
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| {
            let s = p.to_string_lossy().to_string();
            s.split_once("zoneinfo/").map(|(_, tz)| tz.to_string())
        })
        .unwrap_or_default()
}

/// The settings a day on `date` should start with: the team's cycle time and
/// target when the date belongs to a team, otherwise `local` (which took the
/// team's values on joining). See [`team_settings_for`].
pub fn settings_for(store: &Store, date: NaiveDate, local: Settings) -> Settings {
    team_settings_for(store, date, local).0
}

/// Where [`team_settings_for`] got the cycle time and target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamSettingsSource {
    /// The date isn't in a team: the person's own.
    NoTeam,
    /// Read from the team folder just now.
    Team,
    /// The folder couldn't be read: the team's as last read on this machine (T-13).
    Kept { team_name: String },
    /// The folder couldn't be read and never has been here: the person's own.
    Unread { team_name: String, why: String },
}

impl TeamSettingsSource {
    /// A `(code, message)` to tell the person, when the team folder wasn't read.
    pub fn notice(&self) -> Option<(&'static str, String)> {
        match self {
            TeamSettingsSource::NoTeam | TeamSettingsSource::Team => None,
            TeamSettingsSource::Kept { team_name } => Some((
                "team_settings_kept",
                format!("Couldn't read {team_name}'s folder, so the day uses {team_name}'s cycle time and target as last read on this computer."),
            )),
            TeamSettingsSource::Unread { team_name, why } => Some((
                "team_settings_unread",
                format!(
                    "Couldn't read {team_name}'s folder ({why}), so the day uses your own cycle time and target. If they differ from {team_name}'s, the day won't count for the team."
                ),
            )),
        }
    }
}

/// The settings a day on `date` should start with, and where they came from.
/// When the team folder can't be read (not synced yet, say), the team's
/// settings as last read on this machine (`team_settings.json`) are used, so
/// a change the team made isn't missed (T-13).
pub fn team_settings_for(store: &Store, date: NaiveDate, local: Settings) -> (Settings, TeamSettingsSource) {
    let Ok(ms) = store.load_memberships() else { return (local, TeamSettingsSource::NoTeam) };
    let Some(m) = ms.on(date) else { return (local, TeamSettingsSource::NoTeam) };
    let with = |cfg: &TeamConfig| {
        let s = cfg.setting_on(date);
        Settings { cycle_minutes: s.cycle_minutes, base_target: s.base_target, ..local }
    };
    match FolderChannel::new(&m.folder).team() {
        Ok(cfg) => {
            remember_team_settings(store, &cfg);
            (with(&cfg), TeamSettingsSource::Team)
        }
        Err(e) => match known_team_settings(store).teams.remove(&m.team) {
            Some(settings) if !settings.is_empty() => {
                let cfg = TeamConfig { id: m.team.clone(), name: m.team_name.clone(), settings, edit_window_days: 0 };
                (with(&cfg), TeamSettingsSource::Kept { team_name: m.team_name.clone() })
            }
            _ => (local, TeamSettingsSource::Unread { team_name: m.team_name.clone(), why: e.to_string() }),
        },
    }
}

/// `team_settings.json`: each team's cycle time and target history, as last
/// read from its folder on this machine (T-13).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct KnownTeamSettings {
    #[serde(default)]
    teams: std::collections::BTreeMap<TeamId, Vec<TeamSetting>>,
}

fn known_team_settings_path(store: &Store) -> std::path::PathBuf {
    store.root().join("team_settings.json")
}

fn known_team_settings(store: &Store) -> KnownTeamSettings {
    read_json(&known_team_settings_path(store)).ok().flatten().unwrap_or_default()
}

/// Keep `cfg`'s settings for when its folder can't be read. Written only when
/// they changed; a failure is ignored (the next read tries again).
pub fn remember_team_settings(store: &Store, cfg: &TeamConfig) {
    let mut known = known_team_settings(store);
    if known.teams.get(&cfg.id) != Some(&cfg.settings) {
        known.teams.insert(cfg.id.clone(), cfg.settings.clone());
        let _ = write_json(&known_team_settings_path(store), &known);
    }
}

/// `outbox.json`: dates waiting to be published.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Outbox {
    #[serde(default)]
    dates: BTreeSet<NaiveDate>,
    /// T-07: the rules version days were last republished under; 0 before T-07.
    #[serde(default)]
    rules_version: u32,
}

fn outbox_path(store: &Store) -> std::path::PathBuf {
    store.root().join("outbox.json")
}

fn load_outbox(store: &Store) -> Outbox {
    read_json(&outbox_path(store)).ok().flatten().unwrap_or_default()
}

fn save_outbox(store: &Store, outbox: &Outbox) -> io::Result<()> {
    // Nothing queued and no rules version to remember: no file.
    if *outbox == Outbox::default() {
        match std::fs::remove_file(outbox_path(store)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        write_json(&outbox_path(store), outbox)
    }
}

/// Dates waiting in the outbox.
pub fn queued(store: &Store) -> Vec<NaiveDate> {
    load_outbox(store).dates.into_iter().collect()
}

/// The minute a day's totals are taken at: now for today, the whole day for a past date.
fn minute_for(date: NaiveDate, today: NaiveDate, now: u32) -> u32 {
    crate::clock::Now { date: today, minutes: now }.minute_for(date)
}

/// Publish `date`'s totals to its team if the rules allow. `today` and `now`
/// (minutes since midnight) are the clock; `local` is the person's settings.
pub(crate) fn publish_day(store: &Store, date: NaiveDate, today: NaiveDate, now: u32, local: Settings, who: &Publisher) -> Published {
    let outcome = try_publish(store, date, today, now, local, who);
    let mut outbox = load_outbox(store);
    let changed = if matches!(outcome, Published::Queued { .. }) {
        outbox.dates.insert(date)
    } else {
        outbox.dates.remove(&date)
    };
    if changed {
        // The outbox is a retry list; if it can't be saved the next save tries again.
        let _ = save_outbox(store, &outbox);
    }
    outcome
}

fn try_publish(store: &Store, date: NaiveDate, today: NaiveDate, now: u32, local: Settings, who: &Publisher) -> Published {
    let ms: Memberships = store.load_memberships().unwrap_or_default();
    let Some(m) = ms.on(date) else { return Published::NoTeam };
    // T-Q12: a day is published to the team whose membership covers it, even
    // after a move or leave, until the team's edit window locks it. Days after
    // the last day aren't covered, so they publish nothing (NoTeam above).
    let team_name = m.team_name.clone();
    // An unreadable day file is left alone: never publish or withdraw a guess.
    let Ok(record) = store.load_day(date) else { return Published::NoDay };
    let ch = FolderChannel::new(&m.folder);
    let cfg = match ch.team() {
        Ok(c) => c,
        Err(e) => return Published::Queued { team_name, reason: e.to_string() },
    };
    // T-13: kept for days started while the folder can't be read.
    remember_team_settings(store, &cfg);
    let age_days = (today - date).num_days();
    if age_days > i64::from(cfg.edit_window_days) {
        return Published::Locked { team_name, age_days, window_days: cfg.edit_window_days };
    }
    if record.as_ref().and_then(|r| r.team.as_ref()).is_some_and(|t| *t != m.team) {
        // Recorded for another team when it was started: never published here.
        return Published::NoTeam;
    }
    let Some(record) = record else {
        // Deleted (or never saved): a summary from before is taken back out,
        // as a day with nothing logged is never in team figures.
        return match ch.withdraw(&m.member, date) {
            Ok(true) => Published::Withdrawn { team_name },
            Ok(false) => Published::NoDay,
            Err(e) => Published::Queued { team_name, reason: e.to_string() },
        };
    };
    let team_cycle = cfg.cycle_on(date);
    if record.cycle_minutes != team_cycle {
        return Published::WrongCycle { team_name, day: record.cycle_minutes, team: team_cycle };
    }
    let cycle = record.cycle_minutes;
    // The team's target on that date, not the person's settings now: after a
    // move those hold the new team's target, and a day saved without
    // `scored_with` would be scored with it. A day that has `scored_with`
    // keeps it (`DayRecord::inputs_until`).
    let team_target = cfg.setting_on(date).base_target;
    let scoring = Settings { cycle_minutes: cycle, base_target: team_target, ..local };
    let tracker = Tracker::resume(record, scoring, minute_for(date, today, now));
    let inputs = SavedInputs::from(tracker.inputs_at(minute_for(date, today, now)));
    // T-14: only the person's own file for the date; a teammate's file that
    // hasn't synced yet doesn't hold this day back.
    let existing = match ch.fetch_day(&m.member, date) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return Published::Queued { team_name, reason: "your team file for the day isn't readable yet".into() },
    };
    let mut summary = TeamDaySummary {
        team: m.team.clone(),
        member: m.member.clone(),
        date,
        time_zone: who.time_zone.clone(),
        revision: 1,
        cycle_minutes: cycle,
        rules_version: who.rules_version,
        app_version: who.app_version.clone(),
        inputs,
    };
    if let Some(old) = existing {
        if old.inputs == summary.inputs && old.cycle_minutes == cycle && old.rules_version == who.rules_version {
            return Published::Unchanged { team_name, revision: old.revision };
        }
        summary.revision = old.revision + 1;
    }
    match ch.publish(&summary) {
        Ok(()) => Published::Published { team_name, revision: summary.revision },
        Err(e) => Published::Queued { team_name, reason: e.to_string() },
    }
}

/// Try every date in the outbox again but `skip`. Returns what happened to each.
pub(crate) fn flush_outbox(
    store: &Store,
    today: NaiveDate,
    now: u32,
    local: Settings,
    who: &Publisher,
    skip: Option<NaiveDate>,
) -> Vec<(NaiveDate, Published)> {
    queued(store)
        .into_iter()
        .filter(|d| Some(*d) != skip)
        .map(|d| (d, publish_day(store, d, today, now, local, who)))
        .collect()
}

/// Saved days from the oldest still inside an edit window up to `today`:
/// the widest window among the person's teams, since `publish_day` locks
/// each day by its own team's.
fn recent_days(store: &Store, ms: &Memberships, today: NaiveDate) -> Vec<NaiveDate> {
    let window = ms
        .entries
        .iter()
        .filter_map(|m| FolderChannel::new(&m.folder).team().ok())
        .map(|c| c.edit_window_days)
        .max()
        .unwrap_or(crate::team::DEFAULT_EDIT_WINDOW_DAYS);
    let oldest = today - chrono::Duration::days(i64::from(window));
    store.list_days().into_iter().filter(|d| (oldest..=today).contains(d)).collect()
}

/// T-15: publish every saved day before `today` still inside its edit
/// window, with its whole-day totals. Puts right a day whose summary was
/// left part-way (the app quit or the Mac slept before the day ended); days
/// already up to date come back `Unchanged` and write nothing. Run when the
/// app starts.
pub(crate) fn publish_recent(store: &Store, today: NaiveDate, now: u32, local: Settings, who: &Publisher) -> Vec<(NaiveDate, Published)> {
    let ms: Memberships = store.load_memberships().unwrap_or_default();
    if ms.entries.is_empty() {
        return Vec::new();
    }
    recent_days(store, &ms, today)
        .into_iter()
        .filter(|d| *d < today)
        .map(|d| (d, publish_day(store, d, today, now, local, who)))
        .collect()
}

/// T-07: when the scoring rules have gone up since the last run, republish
/// every saved day still inside its team's edit window, so recent team figures
/// all use the new rules. Older days keep their summaries (the team report
/// notes the mix). Runs once per rules version; returns what it did.
pub(crate) fn republish_for_rules(store: &Store, today: NaiveDate, now: u32, local: Settings, who: &Publisher) -> Vec<(NaiveDate, Published)> {
    if load_outbox(store).rules_version >= who.rules_version {
        return Vec::new();
    }
    let ms: Memberships = store.load_memberships().unwrap_or_default();
    if ms.entries.is_empty() {
        // Not in a team: nothing to republish, and nothing to remember.
        return Vec::new();
    }
    let done: Vec<(NaiveDate, Published)> = recent_days(store, &ms, today)
        .into_iter()
        .map(|d| (d, publish_day(store, d, today, now, local, who)))
        .collect();
    // Days that couldn't be reached sit in the outbox and are retried under
    // the new version, so the version is recorded either way.
    let mut outbox = load_outbox(store);
    outbox.rules_version = who.rules_version;
    let _ = save_outbox(store, &outbox);
    done
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::membership::Membership;
    use crate::team::{MemberInfo, TeamConfig};
    use oee_core::{hm, DayRecord, MemberId, TeamId};
    use std::path::PathBuf;

    pub(crate) struct Setup {
        base: PathBuf,
        pub(crate) store: Store,
        pub(crate) shared: PathBuf,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    pub(crate) fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    pub(crate) fn who() -> Publisher {
        Publisher { app_version: "1.1.3".into(), time_zone: "Europe/London".into(), rules_version: 1 }
    }

    /// Ana in Team A from the 4th, with the team folder at `shared`.
    pub(crate) fn setup(name: &str) -> Setup {
        let base = std::env::temp_dir().join(format!("oee-publish-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let store = Store::new(base.join("ana"));
        let shared = base.join("Dropbox/team-a");
        let team = TeamId::new("team-a").unwrap();
        let ch = FolderChannel::create(&shared, &TeamConfig::new(team.clone(), "Team A", date(4), 20, 20)).unwrap();
        let member = MemberId::new("ana-1").unwrap();
        ch.save_member(&MemberInfo { id: member.clone(), name: "Ana".into(), joined: date(4), left: None }).unwrap();
        let mut ms = Memberships::default();
        ms.join(
            Membership { team, team_name: "Team A".into(), member, name: "Ana".into(), folder: shared.clone(), from: date(4), to: None, replaces: None, settings_before: None },
            date(4),
        )
        .unwrap();
        store.save_memberships(&ms).unwrap();
        Setup { base, store, shared }
    }

    pub(crate) fn worked_day() -> DayRecord {
        let mut r = DayRecord::new(hm(9, 0), hm(17, 40), vec![]);
        r.add_downtime(hm(10, 0), hm(10, 40));
        r
    }

    pub(crate) fn summary_in_team(s: &Setup, d: u32) -> Option<TeamDaySummary> {
        FolderChannel::new(&s.shared).fetch(date(d), date(d)).unwrap().summaries.pop()
    }

    #[test]
    fn a_day_without_scored_with_uses_the_team_target_for_its_date_not_the_settings_now() {
        // After a move, the person's settings hold the new team's target (10).
        // Team A's day from before the move is still scored with A's 20.
        let s = setup("team-target");
        let mut day = worked_day();
        day.scored_with = None;
        s.store.save_day(date(5), &day).unwrap();
        let after_move = Settings { base_target: 10, ..Settings::default() };
        publish_day(&s.store, date(5), date(6), hm(9, 0), after_move, &who());
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.target_points, 20);
    }

    #[test]
    fn a_saved_day_is_published_and_a_change_raises_the_revision() {
        let s = setup("revision");
        s.store.save_day(date(5), &worked_day()).unwrap();
        let p = publish_day(&s.store, date(5), date(6), hm(9, 0), Settings::default(), &who());
        assert_eq!(p, Published::Published { team_name: "Team A".into(), revision: 1 });
        let first = summary_in_team(&s, 5).unwrap();
        assert_eq!((first.inputs.work_points, first.inputs.losses.system_down), (24, 40));
        assert_eq!(first.time_zone, "Europe/London");

        // Saving again with nothing changed publishes nothing new.
        let p = publish_day(&s.store, date(5), date(6), hm(9, 0), Settings::default(), &who());
        assert_eq!(p.code(), "unchanged");

        // Yesterday edited: one more lost block, revision 2.
        let mut r = worked_day();
        r.add_downtime(hm(14, 0), hm(14, 20));
        s.store.save_day(date(5), &r).unwrap();
        let p = publish_day(&s.store, date(5), date(6), hm(9, 0), Settings::default(), &who());
        assert_eq!(p, Published::Published { team_name: "Team A".into(), revision: 2 });
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.work_points, 23);
    }

    #[test]
    fn a_day_outside_the_edit_window_is_locked_and_not_published() {
        let s = setup("locked");
        s.store.save_day(date(5), &worked_day()).unwrap();
        let p = publish_day(&s.store, date(5), date(20), hm(9, 0), Settings::default(), &who());
        assert_eq!(p, Published::Locked { team_name: "Team A".into(), age_days: 15, window_days: 14 });
        assert!(p.message(date(5)).contains("locked"));
        assert_eq!(summary_in_team(&s, 5), None);
        assert_eq!(publish_day(&s.store, date(5), date(19), hm(9, 0), Settings::default(), &who()).code(), "published");
    }

    #[test]
    fn todays_totals_are_taken_so_far() {
        let s = setup("today");
        s.store.save_day(date(5), &DayRecord::new(hm(9, 0), hm(17, 40), vec![])).unwrap();
        publish_day(&s.store, date(5), date(5), hm(10, 0), Settings::default(), &who());
        assert_eq!(summary_in_team(&s, 5).unwrap().inputs.work_points, 3);
    }

    #[test]
    fn after_leaving_days_up_to_the_last_day_still_publish_and_later_days_do_not() {
        let s = setup("left");
        assert_eq!(publish_day(&s.store, date(3), date(5), 0, Settings::default(), &who()), Published::NoTeam);
        assert_eq!(publish_day(&s.store, date(5), date(5), 0, Settings::default(), &who()), Published::NoDay);
        s.store.save_day(date(6), &worked_day()).unwrap();
        s.store.save_day(date(7), &worked_day()).unwrap();
        let mut ms = s.store.load_memberships().unwrap();
        ms.leave(date(7), date(6)).unwrap(); // last day the 6th
        s.store.save_memberships(&ms).unwrap();
        // T-Q12: the last day is still the team's inside the edit window.
        assert_eq!(publish_day(&s.store, date(6), date(8), 0, Settings::default(), &who()).code(), "published");
        assert!(summary_in_team(&s, 6).is_some());
        assert_eq!(publish_day(&s.store, date(7), date(8), 0, Settings::default(), &who()), Published::NoTeam);
        assert_eq!(summary_in_team(&s, 7), None);
    }

    #[test]
    fn a_day_left_part_published_is_put_right_by_publish_recent() {
        let s = setup("recent");
        s.store.save_day(date(5), &worked_day()).unwrap();
        s.store.save_day(date(6), &worked_day()).unwrap();
        // The app quit at 11:00 on the 5th and the 6th was published whole.
        publish_day(&s.store, date(5), date(5), hm(11, 0), Settings::default(), &who());
        publish_day(&s.store, date(6), date(7), 0, Settings::default(), &who());
        let part = summary_in_team(&s, 5).unwrap();
        let done = publish_recent(&s.store, date(7), hm(9, 0), Settings::default(), &who());
        assert_eq!(done.iter().map(|(d, p)| (*d, p.code())).collect::<Vec<_>>(), [(date(5), "published"), (date(6), "unchanged")]);
        let whole = summary_in_team(&s, 5).unwrap();
        assert!(whole.inputs.work_points > part.inputs.work_points);
        assert_eq!(whole.revision, part.revision + 1);
    }

    #[test]
    fn new_rules_republish_the_days_inside_the_edit_window_only() {
        let s = setup("rules");
        for d in [5, 20, 25] {
            s.store.save_day(date(d), &worked_day()).unwrap();
            publish_day(&s.store, date(d), date(d), hm(18, 0), Settings::default(), &who());
        }
        // The first run after updating checks recent days once; under the same
        // rules nothing changes.
        let first = republish_for_rules(&s.store, date(26), hm(9, 0), Settings::default(), &who());
        assert!(first.iter().all(|(_, p)| p.code() == "unchanged"), "{first:?}");
        assert!(republish_for_rules(&s.store, date(26), hm(9, 0), Settings::default(), &who()).is_empty());
        let v2 = Publisher { rules_version: 2, ..who() };
        let done = republish_for_rules(&s.store, date(26), hm(9, 0), Settings::default(), &v2);
        assert_eq!(done.iter().map(|(d, p)| (*d, p.code())).collect::<Vec<_>>(), [(date(20), "published"), (date(25), "published")]);
        assert_eq!(summary_in_team(&s, 20).map(|t| (t.rules_version, t.revision)), Some((2, 2)));
        assert_eq!(summary_in_team(&s, 25).map(|t| t.rules_version), Some(2));
        // The 5th is 21 days back, outside the 14-day window: left alone.
        assert_eq!(summary_in_team(&s, 5).map(|t| (t.rules_version, t.revision)), Some((1, 1)));
        // Once is enough.
        assert!(republish_for_rules(&s.store, date(26), hm(10, 0), Settings::default(), &v2).is_empty());
        // The team report shows the mix.
        let r = crate::team_report::team_report(&FolderChannel::new(&s.shared), date(1), date(31)).unwrap();
        assert!(r.mixed_rules());
    }

    #[test]
    fn a_day_recorded_for_another_team_is_not_published_to_this_one() {
        let s = setup("recorded");
        let mut day = worked_day();
        day.team = Some(TeamId::new("team-b").unwrap());
        s.store.save_day(date(5), &day).unwrap();
        assert_eq!(publish_day(&s.store, date(5), date(5), hm(18, 0), Settings::default(), &who()), Published::NoTeam);
        assert_eq!(summary_in_team(&s, 5), None);
        // Recorded for this team, or not recorded (saved before T-08): published.
        for team in [Some(TeamId::new("team-a").unwrap()), None] {
            day.team = team;
            s.store.save_day(date(5), &day).unwrap();
            assert_eq!(publish_day(&s.store, date(5), date(5), hm(18, 0), Settings::default(), &who()).code(), "published");
            std::fs::remove_file(s.shared.join("members/ana-1/days/2027-01-05.json")).unwrap();
        }
    }

    #[test]
    fn a_teammates_unsynced_file_does_not_hold_the_day_back_but_your_own_does() {
        let s = setup("unsynced");
        s.store.save_day(date(5), &worked_day()).unwrap();
        publish_day(&s.store, date(5), date(5), hm(12, 0), Settings::default(), &who());
        // Ben's file for the same date is half-synced.
        let ben = s.shared.join("members/ben-1/days");
        std::fs::create_dir_all(&ben).unwrap();
        std::fs::write(ben.join("2027-01-05.json"), b"{\"team\": \"team-a\", \"memb").unwrap();
        let p = publish_day(&s.store, date(5), date(5), hm(15, 0), Settings::default(), &who());
        assert_eq!(p, Published::Published { team_name: "Team A".into(), revision: 2 });
        assert!(queued(&s.store).is_empty());
        // Ana's own file unreadable: the day waits in the outbox.
        std::fs::write(s.shared.join("members/ana-1/days/2027-01-05.json"), b"{bad").unwrap();
        let p = publish_day(&s.store, date(5), date(5), hm(16, 0), Settings::default(), &who());
        assert_eq!(p.code(), "queued");
        assert_eq!(queued(&s.store), [date(5)]);
    }

    #[test]
    fn deleting_a_day_takes_its_summary_out_inside_the_edit_window_only() {
        let s = setup("withdraw");
        s.store.save_day(date(5), &worked_day()).unwrap();
        s.store.save_day(date(6), &worked_day()).unwrap();
        publish_day(&s.store, date(5), date(6), hm(9, 0), Settings::default(), &who());
        publish_day(&s.store, date(6), date(6), hm(17, 0), Settings::default(), &who());
        s.store.delete_day(date(5)).unwrap();
        let p = publish_day(&s.store, date(5), date(7), hm(9, 0), Settings::default(), &who());
        assert_eq!(p, Published::Withdrawn { team_name: "Team A".into() });
        assert_eq!(summary_in_team(&s, 5), None);
        assert_eq!(publish_day(&s.store, date(5), date(7), hm(9, 0), Settings::default(), &who()), Published::NoDay);
        // Outside the window the summary stays.
        s.store.delete_day(date(6)).unwrap();
        assert_eq!(publish_day(&s.store, date(6), date(30), hm(9, 0), Settings::default(), &who()).code(), "locked");
        assert!(summary_in_team(&s, 6).is_some());
        // An unreadable day file is never treated as deleted.
        std::fs::write(s.store.root().join("days/2027-01-06.json"), b"{bad").unwrap();
        assert_eq!(publish_day(&s.store, date(6), date(7), hm(9, 0), Settings::default(), &who()), Published::NoDay);
        assert!(summary_in_team(&s, 6).is_some());
    }

    #[test]
    fn a_day_on_the_wrong_cycle_time_is_not_published() {
        let s = setup("cycle");
        let ch = FolderChannel::new(&s.shared);
        let mut cfg = ch.team().unwrap();
        cfg.set_from(date(5), 40, 10);
        ch.save_team(&cfg).unwrap();
        s.store.save_day(date(5), &worked_day()).unwrap();
        let p = publish_day(&s.store, date(5), date(5), hm(12, 0), Settings::default(), &who());
        assert_eq!(p, Published::WrongCycle { team_name: "Team A".into(), day: 20, team: 40 });
    }

    #[test]
    fn an_unreachable_folder_queues_the_day_and_the_outbox_sends_it_later() {
        let s = setup("outbox");
        s.store.save_day(date(5), &worked_day()).unwrap();
        let away = s.base.join("Dropbox-away");
        std::fs::rename(&s.shared, &away).unwrap();
        let p = publish_day(&s.store, date(5), date(5), hm(12, 0), Settings::default(), &who());
        assert_eq!(p.code(), "queued");
        assert_eq!(queued(&s.store), [date(5)]);
        // Still away: stays queued.
        assert_eq!(flush_outbox(&s.store, date(5), hm(12, 5), Settings::default(), &who(), None)[0].1.code(), "queued");
        std::fs::rename(&away, &s.shared).unwrap();
        let done = flush_outbox(&s.store, date(5), hm(12, 10), Settings::default(), &who(), None);
        assert_eq!(done[0].1.code(), "published");
        assert!(queued(&s.store).is_empty());
        assert!(!s.store.root().join("outbox.json").exists());
        assert!(summary_in_team(&s, 5).is_some());
    }

    #[test]
    fn when_the_team_folder_cant_be_read_the_last_team_settings_read_are_used_and_said() {
        // T-13: the team moves to 40-minute blocks from the 12th.
        let s = setup("kept");
        let ch = FolderChannel::new(&s.shared);
        let mut cfg = ch.team().unwrap();
        cfg.set_from(date(12), 40, 10);
        ch.save_team(&cfg).unwrap();
        let local = Settings::default();
        // Read once while the folder is there (the 11th's Start day, or any publish).
        assert_eq!(team_settings_for(&s.store, date(11), local).1, TeamSettingsSource::Team);

        // On the 12th the folder hasn't synced yet.
        let away = s.base.join("Dropbox-away");
        std::fs::rename(&s.shared, &away).unwrap();
        let (got, source) = team_settings_for(&s.store, date(12), local);
        assert_eq!((got.cycle_minutes, got.base_target), (40, 10));
        assert_eq!(source, TeamSettingsSource::Kept { team_name: "Team A".into() });
        let (code, msg) = source.notice().unwrap();
        assert_eq!(code, "team_settings_kept");
        assert!(msg.contains("Team A"), "{msg}");

        // Never read on this machine: the person's own, and it says the day may not count.
        std::fs::remove_file(s.store.root().join("team_settings.json")).unwrap();
        let (got, source) = team_settings_for(&s.store, date(12), local);
        assert_eq!(got, local);
        assert!(matches!(source, TeamSettingsSource::Unread { .. }));
        assert_eq!(source.notice().unwrap().0, "team_settings_unread");

        // Not in a team, or read fine: nothing to say.
        assert_eq!(team_settings_for(&s.store, date(1), local).1.notice(), None);
        std::fs::rename(&away, &s.shared).unwrap();
        assert_eq!(team_settings_for(&s.store, date(12), local).1.notice(), None);
    }

    #[test]
    fn publishing_keeps_the_team_settings_up_to_date() {
        // T-13: the app publishes every minute, so a change made by a teammate is kept
        // even if Start day never ran while the folder was there.
        let s = setup("kept-publish");
        s.store.save_day(date(5), &worked_day()).unwrap();
        let ch = FolderChannel::new(&s.shared);
        let mut cfg = ch.team().unwrap();
        cfg.set_from(date(12), 40, 10);
        ch.save_team(&cfg).unwrap();
        publish_day(&s.store, date(5), date(5), hm(12, 0), Settings::default(), &who());
        std::fs::rename(&s.shared, s.base.join("Dropbox-away")).unwrap();
        assert_eq!(settings_for(&s.store, date(12), Settings::default()).cycle_minutes, 40);
    }

    #[test]
    fn a_day_starts_with_the_teams_cycle_time_and_target_for_its_date() {
        let s = setup("settings");
        let ch = FolderChannel::new(&s.shared);
        let mut cfg = ch.team().unwrap();
        cfg.set_from(date(12), 40, 10);
        ch.save_team(&cfg).unwrap();
        let local = Settings::default();
        assert_eq!(settings_for(&s.store, date(11), local).cycle_minutes, 20);
        let later = settings_for(&s.store, date(12), local);
        assert_eq!((later.cycle_minutes, later.base_target, later.default_start), (40, 10, local.default_start));
        // Not in a team that day: the person's own settings.
        assert_eq!(settings_for(&s.store, date(1), local), local);
    }
}
