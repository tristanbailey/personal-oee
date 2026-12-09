//! Joining, moving, leaving and cancelling a move (docs/TEAM_PLAN.md, T-03,
//! T-08), shared by `office-oee team …` and the app's team picker. Each one
//! is planned first (so the CLI can dry-run and the app can show the warning)
//! and then applied.
//!
//! A change takes effect today if today's day hasn't been started, otherwise
//! tomorrow (T-Q11). Past days stay with the team they were in.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use oee_core::TeamId;

use crate::membership::{effective_date, new_member_id, CycleAndTarget, Membership, Memberships, MoveError};
use crate::settings::{AppSettings, SettingsForm};
use crate::store::Store;
use crate::team::{FolderChannel, MemberInfo, TeamChannel, TeamConfig};

#[derive(Debug)]
pub enum MoveFailure {
    /// Not allowed: a move already waiting, or not in a team.
    Rule(MoveError),
    /// The team's cycle time and target don't fit the person's working day.
    SettingsDontFit(String),
    /// The folder already holds a team (create).
    TeamExists(PathBuf),
    /// The shared folder couldn't be read or written.
    Team(String, io::Error),
    /// The person's own data folder couldn't be read or written.
    Data(String, io::Error),
    /// A step failed partway and some earlier changes couldn't be put back
    /// (T-17): the failure, and each file still left changed.
    NotPutBack(Box<MoveFailure>, Vec<String>),
}

impl fmt::Display for MoveFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MoveFailure::Rule(e) => write!(f, "{e}"),
            MoveFailure::SettingsDontFit(m) => write!(f, "The team's settings don't fit your working day: {m}"),
            MoveFailure::TeamExists(p) => write!(f, "{} already holds a team.", p.display()),
            MoveFailure::Team(what, e) | MoveFailure::Data(what, e) => write!(f, "{what}: {e}"),
            MoveFailure::NotPutBack(e, left) => {
                write!(f, "{e}. These couldn't be put back as they were and need putting right: {}", left.join("; "))
            }
        }
    }
}

/// T-17: the files a join, move, leave or cancel changes, as they were before
/// it, so a failure partway puts them all back and teammates never see half a
/// change (a "former" member who still publishes, a member who never joined).
#[derive(Default)]
struct Journal {
    /// (what the file is, its path, its bytes before or `None` if it wasn't there).
    before: Vec<(String, PathBuf, Option<Vec<u8>>)>,
}

impl Journal {
    /// Note `path` as it is now, then run `op` to change it. If either fails,
    /// everything changed so far is put back first.
    fn step(
        &mut self,
        what: impl Into<String>,
        path: PathBuf,
        op: impl FnOnce() -> Result<(), MoveFailure>,
    ) -> Result<(), MoveFailure> {
        let what = what.into();
        let before = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                let msg = format!("Couldn't read {what} ({})", path.display());
                let shared = path.file_name().is_some_and(|n| n == "member.json" || n == "team.json");
                return Err(self.fail(if shared { MoveFailure::Team(msg, e) } else { MoveFailure::Data(msg, e) }));
            }
        };
        self.before.push((what, path, before));
        op().map_err(|e| {
            // Every step writes whole files (temp then rename) or removes one,
            // so the step that failed left its own file as it was.
            self.before.pop();
            self.fail(e)
        })
    }

    /// Put every noted file back, newest first. Returns `e`, with any file that
    /// couldn't be put back listed.
    fn fail(&mut self, e: MoveFailure) -> MoveFailure {
        let left: Vec<String> = self
            .before
            .drain(..)
            .rev()
            .filter_map(|(what, path, before)| restore(&path, before.as_deref()).err().map(|err| format!("{what} ({}): {err}", path.display())))
            .collect();
        if left.is_empty() {
            e
        } else {
            MoveFailure::NotPutBack(Box::new(e), left)
        }
    }
}

/// Put a file back as it was: its old bytes, or gone (with its folder, if
/// that is now empty) when it wasn't there.
fn restore(path: &Path, before: Option<&[u8]>) -> io::Result<()> {
    match before {
        Some(bytes) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, path)
        }
        None => {
            match std::fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            if path.file_name().is_some_and(|n| n == "member.json") {
                // The member's folder, then `members/` if no one else is in it.
                for dir in path.ancestors().skip(1).take(2) {
                    let _ = std::fs::remove_dir(dir);
                }
            }
            Ok(())
        }
    }
}

/// Has today's day been started? An unreadable day file counts as started.
pub fn today_started(store: &Store, today: NaiveDate) -> bool {
    !matches!(store.load_day(today), Ok(None))
}

/// Random enough for a member id: the clock, the process and the team, so
/// one person's ids in two teams differ even when made in the same instant.
pub fn random_for(team: &TeamId, nanos: u64) -> u64 {
    let fnv = team.as_str().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    nanos ^ (u64::from(std::process::id()) << 16) ^ (nanos >> 17) ^ fnv ^ (fnv >> 16) ^ (fnv >> 32)
}

/// The local settings with the team's cycle time and target for `from`, checked like the Settings tab.
pub fn adopt(settings: &AppSettings, cfg: &TeamConfig, from: NaiveDate) -> Result<AppSettings, String> {
    let team = cfg.setting_on(from);
    let mut form = SettingsForm::from_settings(settings);
    form.cycle = team.cycle_minutes.to_string();
    form.target = team.base_target.to_string();
    form.parse()
}

/// A join (or move) worked out but not saved.
#[derive(Debug, Clone)]
pub struct JoinPlan {
    pub memberships: Memberships,
    pub entry: Membership,
    /// The team being left, with its last day.
    pub ended: Option<Membership>,
    /// The person's settings with the team's cycle time and target.
    pub settings: AppSettings,
    pub today: NaiveDate,
}

impl JoinPlan {
    pub fn today_counts(&self) -> bool {
        self.entry.from == self.today
    }

    /// The warning shown before a move (T-08).
    pub fn warning(&self) -> String {
        let when = if self.today_counts() { "today".to_string() } else { format!("tomorrow ({})", self.entry.from.format("%a %-d %b")) };
        match &self.ended {
            Some(old) => {
                let stays = if self.today_counts() { "Earlier days stay" } else { "Today and earlier days stay" };
                format!(
                    "You'll move from {} to {} from {when}. {stays} with {}. You can still change them until its edit window locks them, and {} gets the changes.",
                    old.team_name, self.entry.team_name, old.team_name, old.team_name
                )
            }
            None => format!("You'll join {} from {when}.", self.entry.team_name),
        }
    }
}

/// Work out joining `cfg`'s team in `folder` as `name`, leaving any current team.
pub fn plan_join(
    store: &Store,
    settings: &AppSettings,
    folder: &Path,
    cfg: &TeamConfig,
    name: &str,
    today: NaiveDate,
    nanos: u64,
) -> Result<JoinPlan, MoveFailure> {
    let mut ms = store.load_memberships().map_err(|e| MoveFailure::Data("Couldn't read teams.json".into(), e))?;
    let from = effective_date(today, today_started(store, today));
    let entry = Membership {
        team: cfg.id.clone(),
        team_name: cfg.name.clone(),
        member: new_member_id(name, random_for(&cfg.id, nanos)),
        name: name.to_string(),
        folder: folder.to_path_buf(),
        from,
        to: None,
        replaces: None,
        // Kept only while the join waits for tomorrow: cancelling it puts these back (T-12).
        settings_before: (from > today)
            .then_some(CycleAndTarget { cycle_minutes: settings.core.cycle_minutes, base_target: settings.core.base_target }),
    };
    let ended = ms.join(entry, today).map_err(MoveFailure::Rule)?;
    // As saved, with the membership it replaces (T-09).
    let entry = ms.entries.last().cloned().expect("just joined");
    let settings = adopt(settings, cfg, from).map_err(MoveFailure::SettingsDontFit)?;
    Ok(JoinPlan { memberships: ms, entry, ended, settings, today })
}

/// A join worked out again just before it is saved (T-10).
#[derive(Debug, Clone)]
pub enum Replan {
    /// The same as the plan the person confirmed: save it.
    Same(JoinPlan),
    /// The start date or the team being left changed since then (the day was
    /// started, midnight passed, `teams.json` changed): show this one first.
    Changed(JoinPlan),
}

/// Work out `shown` again from the files as they are now, so a plan confirmed
/// a while ago never saves an old copy of `teams.json` or moves a started day.
pub fn replan(store: &Store, settings: &AppSettings, shown: &JoinPlan, today: NaiveDate, nanos: u64) -> Result<Replan, MoveFailure> {
    let folder = &shown.entry.folder;
    let cfg = FolderChannel::new(folder).team().map_err(|e| MoveFailure::Team("Couldn't read the team".into(), e))?;
    let fresh = plan_join(store, settings, folder, &cfg, &shown.entry.name, today, nanos)?;
    let key = |p: &JoinPlan| (p.entry.from, p.ended.as_ref().map(|m| (m.team.clone(), m.to)));
    Ok(if key(&fresh) == key(shown) { Replan::Same(fresh) } else { Replan::Changed(fresh) })
}

/// Mark a member's last day in their team's folder.
pub fn mark_left(m: &Membership, last: NaiveDate) -> Result<(), MoveFailure> {
    set_left(m, Some(last))
}

/// Write `left` on the member's record in `m`'s team folder (T-29). Fails,
/// writing nothing, when the folder can't be reached or the member's record
/// is there but can't be read: a guess would write over their join date, or
/// make a stray folder where the shared one should be. A record that isn't
/// there at all is made again from the membership.
fn set_left(m: &Membership, left: Option<NaiveDate>) -> Result<(), MoveFailure> {
    let ch = FolderChannel::new(&m.folder);
    ch.team().map_err(|e| MoveFailure::Team(format!("Couldn't reach {}'s folder", m.team_name), e))?;
    let mut info = ch
        .member(&m.member)
        .map_err(|e| MoveFailure::Team(format!("Couldn't read your member.json in {}", m.team_name), e))?
        .unwrap_or(MemberInfo { id: m.member.clone(), name: m.name.clone(), joined: m.from, left: None });
    info.left = left;
    ch.save_member(&info).map_err(|e| MoveFailure::Team(format!("Couldn't update {}", m.team_name), e))
}

fn save_teams_json(store: &Store, ms: &Memberships) -> Result<(), MoveFailure> {
    store.save_memberships(ms).map_err(|e| MoveFailure::Data("Couldn't save teams.json".into(), e))
}

fn save_settings_json(store: &Store, s: &AppSettings) -> Result<(), MoveFailure> {
    store.save_settings(s).map_err(|e| MoveFailure::Data("Couldn't save settings.json".into(), e))
}

/// Save a planned join. With `create`, the team folder is made first.
/// The new team hears of the member before the old team is told they left,
/// and a failure at any step puts back everything done so far (T-17).
pub fn apply_join(store: &Store, plan: &JoinPlan, create: Option<&TeamConfig>) -> Result<(), MoveFailure> {
    let folder = &plan.entry.folder;
    let new_team = FolderChannel::new(folder);
    let mut j = Journal::default();
    if let Some(cfg) = create {
        // The first step, so a failure here has nothing to put back.
        FolderChannel::create(folder, cfg).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                MoveFailure::TeamExists(folder.clone())
            } else {
                MoveFailure::Team("Couldn't create the team".into(), e)
            }
        })?;
        j.before.push(("the new team's team.json".into(), folder.join("team.json"), None));
    }
    let info = MemberInfo { id: plan.entry.member.clone(), name: plan.entry.name.clone(), joined: plan.entry.from, left: None };
    j.step(format!("your member.json in {}", plan.entry.team_name), new_team.member_file(&info.id), || {
        new_team.save_member(&info).map_err(|e| MoveFailure::Team("Couldn't add you to the team".into(), e))
    })?;
    j.step("teams.json", store.root().join("teams.json"), || save_teams_json(store, &plan.memberships))?;
    if let Some(old) = &plan.ended {
        j.step(format!("your member.json in {}", old.team_name), FolderChannel::new(&old.folder).member_file(&old.member), || {
            mark_left(old, old.to.expect("ended"))
        })?;
    }
    j.step("settings.json", store.root().join("settings.json"), || save_settings_json(store, &plan.settings))
}

/// Leave the current team (today if today hasn't started, else after today).
/// Returns the ended membership. With `save` false nothing is written. A
/// failure puts back what was done (T-17).
pub fn leave(store: &Store, today: NaiveDate, save: bool) -> Result<Membership, MoveFailure> {
    let mut ms = store.load_memberships().map_err(|e| MoveFailure::Data("Couldn't read teams.json".into(), e))?;
    let ended = ms.leave(effective_date(today, today_started(store, today)), today).map_err(MoveFailure::Rule)?;
    if save {
        let mut j = Journal::default();
        j.step("teams.json", store.root().join("teams.json"), || save_teams_json(store, &ms))?;
        j.step(format!("your member.json in {}", ended.team_name), FolderChannel::new(&ended.folder).member_file(&ended.member), || {
            mark_left(&ended, ended.to.expect("ended"))
        })?;
    }
    Ok(ended)
}

/// A cancelled move (T-08, T-12).
#[derive(Debug, Clone)]
pub struct Cancelled {
    /// The move that was waiting.
    pub dropped: Membership,
    /// The membership that carries on, if the move had ended one.
    pub reopened: Option<Membership>,
    /// The person's settings afterwards, when they change: the staying team's
    /// cycle time and target, or their own from before the join.
    pub settings: Option<AppSettings>,
}

/// Cancel a move that hasn't started, and put back the cycle time and target
/// the join replaced. `None` when no move is waiting. With `save` false
/// nothing is written.
pub fn cancel_move(store: &Store, today: NaiveDate, save: bool) -> Result<Option<Cancelled>, MoveFailure> {
    let mut ms = store.load_memberships().map_err(|e| MoveFailure::Data("Couldn't read teams.json".into(), e))?;
    let Some((dropped, reopened)) = ms.cancel_pending(today) else { return Ok(None) };
    let current = store
        .load_settings()
        .map_err(|e| MoveFailure::Data("Couldn't read settings.json".into(), e))?
        .unwrap_or_default();
    let settings = settings_after_cancel(&current, &dropped, reopened.as_ref(), today).filter(|s| *s != current);
    if save {
        // T-17: a failure at any step puts back everything done before it.
        let mut j = Journal::default();
        // Never joined: take the member out of the new team's folder.
        let member_file = FolderChannel::new(&dropped.folder).member_file(&dropped.member);
        j.step(format!("your member.json in {}", dropped.team_name), member_file.clone(), || {
            restore(&member_file, None).map_err(|e| MoveFailure::Team(format!("Couldn't take you out of {}", dropped.team_name), e))
        })?;
        if let Some(back) = &reopened {
            // T-29: never skipped. A folder or record that can't be read fails
            // the cancel and puts everything back.
            let file = FolderChannel::new(&back.folder).member_file(&back.member);
            j.step(format!("your member.json in {}", back.team_name), file, || set_left(back, None))?;
        }
        j.step("teams.json", store.root().join("teams.json"), || save_teams_json(store, &ms))?;
        if let Some(s) = &settings {
            j.step("settings.json", store.root().join("settings.json"), || save_settings_json(store, s))?;
        }
    }
    Ok(Some(Cancelled { dropped, reopened, settings }))
}

/// The settings to go back to after cancelling `dropped`: the reopened team's
/// for today if its folder can be read and they fit, else the person's own
/// from before the join. `None` when neither is known (a move saved before T-12).
fn settings_after_cancel(current: &AppSettings, dropped: &Membership, reopened: Option<&Membership>, today: NaiveDate) -> Option<AppSettings> {
    let team = reopened
        .and_then(|m| FolderChannel::new(&m.folder).team().ok())
        .and_then(|cfg| adopt(current, &cfg, today).ok());
    team.or_else(|| {
        dropped.settings_before.map(|b| {
            let mut s = current.clone();
            s.core.cycle_minutes = b.cycle_minutes;
            s.core.base_target = b.base_target;
            s
        })
    })
}

/// Start a day: with the team's cycle time and target and the team recorded
/// on it when `date` belongs to a team (T-04, T-08), else the local settings.
/// Also says where the settings came from, to tell the person when the team
/// folder couldn't be read (T-13).
pub fn start_day(
    store: &Store,
    date: NaiveDate,
    at: u32,
    planned: Vec<oee_core::PlannedWindow>,
    local: oee_core::Settings,
) -> (oee_core::Tracker, crate::publish::TeamSettingsSource) {
    let (settings, source) = crate::publish::team_settings_for(store, date, local);
    let mut t = oee_core::Tracker::start_day(at, planned, settings);
    t.record.team = team_for(store, date);
    (t, source)
}

/// T-08: the team a date belongs to, if any.
pub fn team_for(store: &Store, date: NaiveDate) -> Option<TeamId> {
    store.load_memberships().ok()?.on(date).map(|m| m.team.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    struct Setup {
        base: PathBuf,
        store: Store,
        a: PathBuf,
        b: PathBuf,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            for dir in [&self.a, &self.b] {
                let _ = chmod_tree(dir, 0o755);
            }
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn chmod_tree(dir: &Path, mode: u32) -> io::Result<()> {
        fs::set_permissions(dir, fs::Permissions::from_mode(mode))?;
        for e in fs::read_dir(dir)?.flatten() {
            if e.file_type()?.is_dir() {
                chmod_tree(&e.path(), mode)?;
            }
        }
        Ok(())
    }

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    /// Ana in Team A from the 4th; Team B (40-minute blocks) is there to join.
    fn setup(name: &str) -> Setup {
        let base = std::env::temp_dir().join(format!("oee-moves-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let store = Store::new(base.join("ana"));
        let (a, b) = (base.join("Dropbox/team-a"), base.join("Dropbox/team-b"));
        FolderChannel::create(&a, &TeamConfig::new(TeamId::new("team-a").unwrap(), "Team A", date(4), 20, 20)).unwrap();
        FolderChannel::create(&b, &TeamConfig::new(TeamId::new("team-b").unwrap(), "Team B", date(4), 40, 10)).unwrap();
        let s = Setup { base, store, a, b };
        let cfg = FolderChannel::new(&s.a).team().unwrap();
        let plan = plan_join(&s.store, &AppSettings::default(), &s.a, &cfg, "Ana", date(4), 1).unwrap();
        apply_join(&s.store, &plan, None).unwrap();
        s
    }

    /// Every file under the data folder and both team folders, with its bytes.
    fn snapshot(s: &Setup) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    out.push((p.clone(), Vec::new()));
                    walk(&p, out);
                } else {
                    out.push((p.clone(), fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(&s.base, &mut out);
        out.sort();
        out
    }

    fn ana_in_a(s: &Setup) -> PathBuf {
        let ms = s.store.load_memberships().unwrap();
        FolderChannel::new(&s.a).member_file(&ms.entries[0].member).parent().unwrap().to_path_buf()
    }

    fn plan_b(s: &Setup, today: NaiveDate) -> JoinPlan {
        let cfg = FolderChannel::new(&s.b).team().unwrap();
        let settings = s.store.load_settings().unwrap().unwrap_or_default();
        plan_join(&s.store, &settings, &s.b, &cfg, "Ana", today, 2).unwrap()
    }

    #[test]
    fn a_move_that_cannot_mark_the_old_team_puts_everything_back() {
        let s = setup("old-team");
        let before = snapshot(&s);
        // Team A's folder can't be written: marking Ana as left fails after
        // she was added to Team B and teams.json was saved.
        chmod_tree(&ana_in_a(&s), 0o555).unwrap();
        let err = apply_join(&s.store, &plan_b(&s, date(11)), None).unwrap_err();
        assert!(matches!(err, MoveFailure::Team(..)), "{err}");
        chmod_tree(&ana_in_a(&s), 0o755).unwrap();
        assert_eq!(snapshot(&s), before, "teams.json and both team folders are as they were");
        assert!(FolderChannel::new(&s.b).members().unwrap().is_empty());
    }

    #[test]
    fn a_join_that_cannot_save_settings_puts_both_teams_and_teams_json_back() {
        let s = setup("settings");
        let plan = plan_b(&s, date(11));
        // settings.json can't be replaced: the last step fails.
        let settings = s.store.root().join("settings.json");
        let _ = fs::remove_file(&settings);
        fs::create_dir_all(&settings).unwrap();
        let before = snapshot(&s);
        assert!(apply_join(&s.store, &plan, None).is_err());
        assert_eq!(snapshot(&s), before);
        let a = FolderChannel::new(&s.a).members().unwrap();
        assert_eq!(a[0].left, None, "Team A never sees Ana as former");
    }

    #[test]
    fn a_cancel_that_cannot_reopen_the_old_team_keeps_the_waiting_move() {
        let s = setup("cancel");
        // A day started on the 11th, so the move waits for the 12th.
        s.store.save_day(date(11), &oee_core::DayRecord::new(oee_core::hm(9, 0), oee_core::hm(17, 0), vec![])).unwrap();
        apply_join(&s.store, &plan_b(&s, date(11)), None).unwrap();
        let before = snapshot(&s);
        chmod_tree(&ana_in_a(&s), 0o555).unwrap();
        assert!(cancel_move(&s.store, date(11), true).is_err());
        chmod_tree(&ana_in_a(&s), 0o755).unwrap();
        assert_eq!(snapshot(&s), before, "Ana is still in Team B's folder and teams.json still has the move");
        assert_eq!(FolderChannel::new(&s.b).members().unwrap().len(), 1);
    }

    /// Ana's member.json in Team A, made unreadable (half-synced, or damaged).
    fn spoil_ana_in_a(s: &Setup) -> PathBuf {
        let file = ana_in_a(s).join("member.json");
        fs::write(&file, b"{ half a file").unwrap();
        file
    }

    #[test]
    fn a_move_never_writes_over_an_old_team_member_file_it_cannot_read() {
        let s = setup("move-unreadable");
        let file = spoil_ana_in_a(&s);
        let before = snapshot(&s);
        let err = apply_join(&s.store, &plan_b(&s, date(11)), None).unwrap_err();
        assert!(matches!(err, MoveFailure::Team(..)), "{err}");
        assert_eq!(snapshot(&s), before, "Team B, teams.json and settings are put back");
        assert_eq!(fs::read(&file).unwrap(), b"{ half a file", "Ana's record in Team A is left for the sync to finish");
    }

    #[test]
    fn leaving_while_the_team_folder_is_away_changes_nothing() {
        let s = setup("leave-away");
        let away = s.a.with_extension("away");
        fs::rename(&s.a, &away).unwrap();
        let before = snapshot(&s);
        let err = leave(&s.store, date(11), true).unwrap_err();
        assert!(matches!(err, MoveFailure::Team(..)), "{err}");
        assert_eq!(snapshot(&s), before, "teams.json put back, and no stray Team A folder made");
        fs::rename(&away, &s.a).unwrap();
    }

    #[test]
    fn a_cancel_never_skips_reopening_an_old_team_it_cannot_read() {
        let s = setup("cancel-unreadable");
        s.store.save_day(date(11), &oee_core::DayRecord::new(oee_core::hm(9, 0), oee_core::hm(17, 0), vec![])).unwrap();
        apply_join(&s.store, &plan_b(&s, date(11)), None).unwrap();
        spoil_ana_in_a(&s);
        let before = snapshot(&s);
        let err = cancel_move(&s.store, date(11), true).unwrap_err();
        assert!(matches!(err, MoveFailure::Team(..)), "{err}");
        assert_eq!(snapshot(&s), before, "the move still waits and Team B still has Ana");
    }

    #[test]
    fn a_cancel_puts_back_a_missing_old_team_member_file() {
        let s = setup("cancel-missing");
        s.store.save_day(date(11), &oee_core::DayRecord::new(oee_core::hm(9, 0), oee_core::hm(17, 0), vec![])).unwrap();
        apply_join(&s.store, &plan_b(&s, date(11)), None).unwrap();
        fs::remove_file(ana_in_a(&s).join("member.json")).unwrap();
        cancel_move(&s.store, date(11), true).unwrap();
        let a = FolderChannel::new(&s.a).members().unwrap();
        assert_eq!((a.len(), a[0].left, a[0].joined), (1, None, date(4)), "Ana is back in Team A as a member since the 4th");
    }

    #[test]
    fn a_change_that_cannot_be_put_back_says_which_files_are_left() {
        let s = setup("left-over");
        let dir = s.base.join("locked");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("member.json");
        let mut j = Journal::default();
        j.step("a member.json", file.clone(), || fs::write(&file, b"{}").map_err(|e| MoveFailure::Team("x".into(), e))).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let err = j.fail(MoveFailure::Data("Couldn't save teams.json".into(), io::Error::other("disk full")));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        match &err {
            MoveFailure::NotPutBack(first, left) => {
                assert!(matches!(**first, MoveFailure::Data(..)));
                assert_eq!(left.len(), 1);
                assert!(left[0].starts_with("a member.json"), "{left:?}");
            }
            other => panic!("expected NotPutBack, got {other}"),
        }
        assert!(err.to_string().contains("need putting right"));
    }
}
