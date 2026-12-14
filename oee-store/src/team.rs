//! Team files and the team channel (docs/TEAM_PLAN.md, T-02).
//!
//! A team lives in one shared folder (for example in Dropbox):
//!
//! ```text
//! <team folder>/
//!   team.json                         name, cycle time and target history, edit window
//!   members/<member-id>/member.json   display name, joined, last day
//!   members/<member-id>/days/YYYY-MM-DD.json   one TeamDaySummary per worked day
//! ```
//!
//! Each member writes only their own `members/<member-id>/` folder, so a sync
//! service never sees two writers on one file. Readers skip any name that
//! isn't one of these (sync "conflicted copy" files, `.DS_Store`, temp files),
//! and a file that can't be read yet (an online-only placeholder) is reported
//! as not here yet, never as an empty day.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use oee_core::{DayInputs, LossMinutes, LostCategory, MemberId, TeamDay, TeamId};
use serde::{Deserialize, Serialize};

use crate::store::{read_json, write_json};

/// Days a published day can still be changed, when a team is created (T-Q8).
pub const DEFAULT_EDIT_WINDOW_DAYS: u32 = 14;

/// A team's cycle time and target from a date on (FR-046a). They change together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSetting {
    pub from: NaiveDate,
    pub cycle_minutes: u32,
    pub base_target: u32,
}

/// `team.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamConfig {
    pub id: TeamId,
    pub name: String,
    /// Oldest first. The first entry is the team's start; a later one with a
    /// future `from` is a pending change.
    pub settings: Vec<TeamSetting>,
    pub edit_window_days: u32,
}

impl TeamConfig {
    pub fn new(id: TeamId, name: impl Into<String>, from: NaiveDate, cycle_minutes: u32, base_target: u32) -> Self {
        Self {
            id,
            name: name.into(),
            settings: vec![TeamSetting { from, cycle_minutes, base_target }],
            edit_window_days: DEFAULT_EDIT_WINDOW_DAYS,
        }
    }

    /// The setting in force on `date`. Before the team's start, its first setting.
    pub fn setting_on(&self, date: NaiveDate) -> TeamSetting {
        self.settings
            .iter()
            .rev()
            .find(|s| s.from <= date)
            .or(self.settings.first())
            .copied()
            .unwrap_or(TeamSetting { from: date, cycle_minutes: oee_core::BLOCK_MINUTES, base_target: 20 })
    }

    pub fn cycle_on(&self, date: NaiveDate) -> u32 {
        self.setting_on(date).cycle_minutes
    }

    /// A setting that starts after `today`, if one is waiting.
    pub fn pending(&self, today: NaiveDate) -> Option<TeamSetting> {
        self.settings.iter().find(|s| s.from > today).copied()
    }

    /// Set the cycle time and target from `from` on. Any later pending change is replaced.
    pub fn set_from(&mut self, from: NaiveDate, cycle_minutes: u32, base_target: u32) {
        self.settings.retain(|s| s.from < from);
        self.settings.push(TeamSetting { from, cycle_minutes, base_target });
    }
}

/// `members/<id>/member.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberInfo {
    pub id: MemberId,
    pub name: String,
    /// First day that counts for the team.
    pub joined: NaiveDate,
    /// Last day that counts for the team, once they leave or move (T-Q5).
    #[serde(default)]
    pub left: Option<NaiveDate>,
}

impl MemberInfo {
    /// In the team on `date`.
    pub fn is_member_on(&self, date: NaiveDate) -> bool {
        self.joined <= date && self.left.map_or(true, |l| date <= l)
    }
}

/// Loss minutes by category, as saved in a summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavedLosses {
    pub system_down: u32,
    pub change_over: u32,
    pub idle: u32,
    pub management: u32,
    pub wait: u32,
}

/// A day's totals, as saved in a summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavedInputs {
    pub day_minutes: u32,
    pub planned_minutes: u32,
    pub losses: SavedLosses,
    pub work_points: u32,
    pub rework_points: u32,
    pub target_points: u32,
}

impl From<DayInputs> for SavedInputs {
    fn from(i: DayInputs) -> Self {
        let l = |c| i.losses.get(c);
        SavedInputs {
            day_minutes: i.day_minutes,
            planned_minutes: i.planned_minutes,
            losses: SavedLosses {
                system_down: l(LostCategory::SystemDown),
                change_over: l(LostCategory::ChangeOver),
                idle: l(LostCategory::Idle),
                management: l(LostCategory::Management),
                wait: l(LostCategory::Wait),
            },
            work_points: i.work_points,
            rework_points: i.rework_points,
            target_points: i.target_points,
        }
    }
}

impl From<SavedInputs> for DayInputs {
    fn from(s: SavedInputs) -> Self {
        let l = s.losses;
        DayInputs {
            day_minutes: s.day_minutes,
            planned_minutes: s.planned_minutes,
            losses: LossMinutes::new(l.system_down, l.change_over, l.idle, l.management, l.wait),
            work_points: s.work_points,
            rework_points: s.rework_points,
            target_points: s.target_points,
            // Set from the summary's cycle time by `with_cycle`.
            work_minutes: 0,
            rework_minutes: 0,
        }
    }
}

/// `members/<id>/days/YYYY-MM-DD.json`: one member's totals for one day.
/// Notes, stop times and block edits are never in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamDaySummary {
    pub team: TeamId,
    pub member: MemberId,
    /// The member's local date (T-Q4).
    pub date: NaiveDate,
    /// IANA name, for example "Europe/London". Empty if unknown.
    #[serde(default)]
    pub time_zone: String,
    pub revision: u32,
    pub cycle_minutes: u32,
    pub rules_version: u32,
    #[serde(default)]
    pub app_version: String,
    pub inputs: SavedInputs,
}

impl TeamDaySummary {
    pub fn to_team_day(&self) -> TeamDay<NaiveDate> {
        TeamDay {
            team: self.team.clone(),
            member: self.member.clone(),
            date: self.date,
            revision: self.revision,
            cycle_minutes: self.cycle_minutes,
            rules_version: self.rules_version,
            inputs: DayInputs::from(self.inputs.clone()).with_cycle(self.cycle_minutes),
        }
    }
}

/// What a fetch found.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Fetched {
    pub summaries: Vec<TeamDaySummary>,
    /// Day files that are there but couldn't be read: not downloaded yet,
    /// half-synced or damaged. Not counted as empty days; try again later.
    pub not_ready: Vec<PathBuf>,
}

impl Fetched {
    /// The summaries as core team days, for `oee_core::TeamAggregate`.
    pub fn team_days(&self) -> Vec<TeamDay<NaiveDate>> {
        self.summaries.iter().map(TeamDaySummary::to_team_day).collect()
    }
}

/// Where a team's files are shared. A folder now (C); a server later (D).
pub trait TeamChannel {
    fn team(&self) -> io::Result<TeamConfig>;
    fn save_team(&self, config: &TeamConfig) -> io::Result<()>;
    fn members(&self) -> io::Result<Vec<MemberInfo>>;
    fn save_member(&self, member: &MemberInfo) -> io::Result<()>;
    fn publish(&self, summary: &TeamDaySummary) -> io::Result<()>;
    /// Take a member's day out of the team (the day was deleted). Returns
    /// whether there was one.
    fn withdraw(&self, member: &MemberId, date: NaiveDate) -> io::Result<bool>;
    /// Every readable summary dated `from..=to`, oldest first.
    fn fetch(&self, from: NaiveDate, to: NaiveDate) -> io::Result<Fetched>;
    /// One member's summary for one date, reading only that file (T-14).
    /// `Ok(None)` when there isn't one; an error when it's there but can't be
    /// read yet (for example still syncing).
    fn fetch_day(&self, member: &MemberId, date: NaiveDate) -> io::Result<Option<TeamDaySummary>>;
    /// Each member's latest published date, from what is there without
    /// reading any day (T-11). Members with nothing published are left out.
    fn last_published(&self) -> io::Result<BTreeMap<MemberId, NaiveDate>>;
}

/// A team in a shared folder (option C).
#[derive(Debug, Clone)]
pub struct FolderChannel {
    root: PathBuf,
}

impl FolderChannel {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Start a team in an empty or new folder. Refuses a folder that already holds a team.
    pub fn create(root: impl Into<PathBuf>, config: &TeamConfig) -> io::Result<Self> {
        let ch = Self::new(root);
        if ch.team_path().exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already holds a team", ch.root.display()),
            ));
        }
        ch.save_team(config)?;
        Ok(ch)
    }

    fn team_path(&self) -> PathBuf {
        self.root.join("team.json")
    }

    fn member_dir(&self, member: &MemberId) -> PathBuf {
        self.root.join("members").join(member.as_str())
    }

    /// Where a member's `member.json` is kept.
    pub fn member_file(&self, member: &MemberId) -> PathBuf {
        self.member_dir(member).join("member.json")
    }

    /// One member's own record, reading only their file (T-29). `Ok(None)`
    /// when there isn't one; an error when it's there but can't be read (still
    /// syncing, or damaged), so it is never mistaken for missing.
    pub fn member(&self, member: &MemberId) -> io::Result<Option<MemberInfo>> {
        let path = self.member_file(member);
        let info: Option<MemberInfo> = read_json(&path)?;
        match info {
            Some(m) if m.id != *member => Err(io::Error::other(format!("{} belongs to {}, not {member}", path.display(), m.id))),
            other => Ok(other),
        }
    }

    fn day_path(&self, member: &MemberId, date: NaiveDate) -> PathBuf {
        self.member_dir(member).join("days").join(format!("{date}.json"))
    }

    /// Member folders whose names are valid member ids.
    fn member_ids(&self) -> io::Result<Vec<MemberId>> {
        let dir = match fs::read_dir(self.root.join("members")) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut ids: Vec<MemberId> = dir
            .flatten()
            .filter(|e| e.file_type().map_or(false, |t| t.is_dir()))
            .filter_map(|e| MemberId::new(e.file_name().into_string().ok()?).ok())
            .collect();
        ids.sort();
        Ok(ids)
    }
}

/// A day file's date, or `None` for any other name.
fn day_file_date(name: &str) -> Option<NaiveDate> {
    let stem = name.strip_suffix(".json")?;
    if stem.len() != 10 {
        return None;
    }
    stem.parse().ok()
}

impl TeamChannel for FolderChannel {
    fn team(&self) -> io::Result<TeamConfig> {
        read_json(&self.team_path())?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no team.json in {}", self.root.display()),
            )
        })
    }

    fn save_team(&self, config: &TeamConfig) -> io::Result<()> {
        write_json(&self.team_path(), config)
    }

    fn members(&self) -> io::Result<Vec<MemberInfo>> {
        Ok(self
            .member_ids()?
            .iter()
            .filter_map(|id| {
                let m = read_json::<MemberInfo>(&self.member_dir(id).join("member.json")).ok().flatten()?;
                // A member.json copied into someone else's folder is ignored.
                (m.id == *id).then_some(m)
            })
            .collect())
    }

    fn save_member(&self, member: &MemberInfo) -> io::Result<()> {
        write_json(&self.member_file(&member.id), member)
    }

    fn publish(&self, summary: &TeamDaySummary) -> io::Result<()> {
        write_json(&self.day_path(&summary.member, summary.date), summary)
    }

    fn withdraw(&self, member: &MemberId, date: NaiveDate) -> io::Result<bool> {
        match fs::remove_file(self.day_path(member, date)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn fetch(&self, from: NaiveDate, to: NaiveDate) -> io::Result<Fetched> {
        let mut out = Fetched::default();
        for id in self.member_ids()? {
            let Ok(dir) = fs::read_dir(self.member_dir(&id).join("days")) else {
                continue;
            };
            for entry in dir.flatten() {
                let Some(date) = entry.file_name().to_str().and_then(day_file_date) else {
                    continue;
                };
                if date < from || date > to {
                    continue;
                }
                let path = entry.path();
                match read_json::<TeamDaySummary>(&path) {
                    // A summary filed under the wrong member or date is ignored.
                    Ok(Some(s)) if s.member == id && s.date == date => out.summaries.push(s),
                    Ok(Some(_)) | Ok(None) => {}
                    Err(_) => out.not_ready.push(path),
                }
            }
        }
        out.summaries.sort_by(|a, b| (a.date, &a.member).cmp(&(b.date, &b.member)));
        out.not_ready.sort();
        Ok(out)
    }

    fn fetch_day(&self, member: &MemberId, date: NaiveDate) -> io::Result<Option<TeamDaySummary>> {
        // A summary filed under the wrong member or date is ignored, as in `fetch`.
        Ok(read_json::<TeamDaySummary>(&self.day_path(member, date))?.filter(|s| &s.member == member && s.date == date))
    }

    fn last_published(&self) -> io::Result<BTreeMap<MemberId, NaiveDate>> {
        let mut out = BTreeMap::new();
        for id in self.member_ids()? {
            let Ok(dir) = fs::read_dir(self.member_dir(&id).join("days")) else {
                continue;
            };
            let last = dir.flatten().filter_map(|e| e.file_name().to_str().and_then(day_file_date)).max();
            if let Some(d) = last {
                out.insert(id, d);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use oee_core::TeamAggregate;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("oee-team-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    fn team_id() -> TeamId {
        TeamId::new("team-a").unwrap()
    }

    fn summary(member: &str, d: u32, work: u32) -> TeamDaySummary {
        TeamDaySummary {
            team: team_id(),
            member: MemberId::new(member).unwrap(),
            date: date(d),
            time_zone: "Europe/London".into(),
            revision: 1,
            cycle_minutes: 20,
            rules_version: 1,
            app_version: "1.1.0".into(),
            inputs: SavedInputs {
                day_minutes: 520,
                planned_minutes: 100,
                losses: SavedLosses { idle: 40, ..Default::default() },
                work_points: work,
                rework_points: 0,
                target_points: 20,
            },
        }
    }

    #[test]
    fn two_data_folders_sharing_one_team_folder_see_each_others_days() {
        let base = temp("share");
        let shared = base.join("Dropbox/team-a");
        // Two people, each with their own data folder.
        let (ana_data, ben_data) = (Store::new(base.join("ana")), Store::new(base.join("ben")));
        let config = TeamConfig::new(team_id(), "Team A", date(4), 20, 20);
        let ana = FolderChannel::create(&shared, &config).unwrap();
        let ben = FolderChannel::new(&shared);
        ana.save_member(&MemberInfo { id: MemberId::new("ana-1").unwrap(), name: "Ana".into(), joined: date(4), left: None }).unwrap();
        ben.save_member(&MemberInfo { id: MemberId::new("ben-1").unwrap(), name: "Ben".into(), joined: date(4), left: None }).unwrap();
        ana.publish(&summary("ana-1", 4, 15)).unwrap();
        ben.publish(&summary("ben-1", 4, 17)).unwrap();
        ben.publish(&summary("ben-1", 5, 12)).unwrap();

        for ch in [&ana, &ben] {
            assert_eq!(ch.team().unwrap(), config);
            assert_eq!(ch.members().unwrap().iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Ana", "Ben"]);
            let got = ch.fetch(date(1), date(31)).unwrap();
            assert_eq!(got.summaries.len(), 3);
            assert!(got.not_ready.is_empty());
            let days = got.team_days();
            let agg = TeamAggregate::new(&team_id(), &days, |d| config.cycle_on(d)).unwrap();
            assert_eq!(agg.pooled(|d| d == date(4)).inputs.work_points, 32);
        }
        // Nothing was written into either person's own data folder.
        assert!(ana_data.is_empty() && ben_data.is_empty());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_folder_that_already_holds_a_team_is_not_created_over() {
        let dir = temp("twice");
        let config = TeamConfig::new(team_id(), "Team A", date(4), 20, 20);
        FolderChannel::create(&dir, &config).unwrap();
        let e = FolderChannel::create(&dir, &config).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_folder_with_no_team_is_an_error() {
        let dir = temp("none");
        assert_eq!(FolderChannel::new(&dir).team().unwrap_err().kind(), io::ErrorKind::NotFound);
        assert!(FolderChannel::new(&dir).fetch(date(1), date(31)).unwrap().summaries.is_empty());
    }

    #[test]
    fn sync_leftovers_are_skipped_and_unreadable_files_are_not_ready() {
        let dir = temp("junk");
        let ch = FolderChannel::create(&dir, &TeamConfig::new(team_id(), "Team A", date(4), 20, 20)).unwrap();
        ch.publish(&summary("ana-1", 4, 15)).unwrap();
        let days = dir.join("members/ana-1/days");
        fs::write(days.join("2027-01-05 (Ben's conflicted copy).json"), b"{}").unwrap();
        fs::write(days.join(".DS_Store"), b"junk").unwrap();
        fs::write(days.join("2027-01-06.json.tmp"), b"{}").unwrap();
        fs::write(days.join("2027-01-07.json"), b"").unwrap(); // placeholder, not downloaded yet
        fs::create_dir_all(dir.join("members/.DS_Store")).unwrap();
        fs::create_dir_all(dir.join("members/Bad Name/days")).unwrap();
        // Filed under the wrong date: ignored.
        let mut moved = summary("ana-1", 8, 10);
        moved.date = date(9);
        write_json(&days.join("2027-01-08.json"), &moved).unwrap();

        let got = ch.fetch(date(1), date(31)).unwrap();
        assert_eq!(got.summaries.iter().map(|s| s.date).collect::<Vec<_>>(), [date(4)]);
        assert_eq!(got.not_ready, [days.join("2027-01-07.json")]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn last_published_comes_from_file_names_without_opening_them() {
        // T-11: the Team tab asks this every few seconds, so no file is read.
        let dir = temp("last");
        let ch = FolderChannel::create(&dir, &TeamConfig::new(team_id(), "Team A", date(4), 20, 20)).unwrap();
        ch.publish(&summary("ana-1", 4, 15)).unwrap();
        ch.publish(&summary("ana-1", 6, 15)).unwrap();
        ch.publish(&summary("ben-1", 5, 15)).unwrap();
        let days = dir.join("members/ana-1/days");
        // Not downloaded yet, so unreadable: it is still there, so it counts.
        fs::write(days.join("2027-01-09.json"), b"").unwrap();
        fs::write(days.join("2027-01-20 (Ben's conflicted copy).json"), b"{}").unwrap();
        fs::create_dir_all(dir.join("members/cai-1")).unwrap();
        let last = ch.last_published().unwrap();
        let get = |m: &str| last.get(&MemberId::new(m).unwrap()).copied();
        assert_eq!((get("ana-1"), get("ben-1"), get("cai-1")), (Some(date(9)), Some(date(5)), None));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fetch_keeps_to_the_dates_asked_for() {
        let dir = temp("range");
        let ch = FolderChannel::create(&dir, &TeamConfig::new(team_id(), "Team A", date(4), 20, 20)).unwrap();
        for d in [4, 5, 11, 12] {
            ch.publish(&summary("ana-1", d, 15)).unwrap();
        }
        let got = ch.fetch(date(5), date(11)).unwrap();
        assert_eq!(got.summaries.iter().map(|s| s.date).collect::<Vec<_>>(), [date(5), date(11)]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_republished_day_replaces_the_file() {
        let dir = temp("republish");
        let ch = FolderChannel::create(&dir, &TeamConfig::new(team_id(), "Team A", date(4), 20, 20)).unwrap();
        ch.publish(&summary("ana-1", 4, 15)).unwrap();
        let mut again = summary("ana-1", 4, 13);
        again.revision = 2;
        ch.publish(&again).unwrap();
        assert_eq!(ch.fetch(date(4), date(4)).unwrap().summaries, [again]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_change_together_from_a_date_and_a_pending_change_is_replaced() {
        let mut c = TeamConfig::new(team_id(), "Team A", date(4), 20, 20);
        c.set_from(date(12), 40, 20);
        c.set_from(date(12), 40, 10);
        assert_eq!(c.settings.len(), 2);
        assert_eq!(c.setting_on(date(11)).cycle_minutes, 20);
        assert_eq!((c.setting_on(date(12)).cycle_minutes, c.setting_on(date(12)).base_target), (40, 10));
        assert_eq!(c.pending(date(11)).map(|s| s.from), Some(date(12)));
        assert_eq!(c.pending(date(12)), None);
        // Before the team started, its first setting.
        assert_eq!(c.cycle_on(date(1)), 20);
    }

    #[test]
    fn summaries_and_team_files_round_trip_with_a_version() {
        let dir = temp("files");
        let config = TeamConfig::new(team_id(), "Team A", date(4), 20, 20);
        let ch = FolderChannel::create(&dir, &config).unwrap();
        let s = summary("ana-1", 4, 15);
        ch.publish(&s).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("members/ana-1/days/2027-01-04.json")).unwrap()).unwrap();
        assert_eq!(doc["version"], crate::store::FORMAT_VERSION);
        assert_eq!(doc["inputs"]["losses"]["idle"], 40);
        assert_eq!(doc["team"], "team-a");
        assert!(doc.get("notes").is_none());
        let core: DayInputs = s.inputs.into();
        assert_eq!(SavedInputs::from(core), s.inputs);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn membership_dates_are_inclusive() {
        let m = MemberInfo { id: MemberId::new("ana-1").unwrap(), name: "Ana".into(), joined: date(4), left: Some(date(8)) };
        assert!(!m.is_member_on(date(3)));
        assert!(m.is_member_on(date(4)) && m.is_member_on(date(8)));
        assert!(!m.is_member_on(date(11)));
    }
}
