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
}

impl fmt::Display for MoveFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MoveFailure::Rule(e) => write!(f, "{e}"),
            MoveFailure::SettingsDontFit(m) => write!(f, "The team's settings don't fit your working day: {m}"),
            MoveFailure::TeamExists(p) => write!(f, "{} already holds a team.", p.display()),
            MoveFailure::Team(what, e) | MoveFailure::Data(what, e) => write!(f, "{what}: {e}"),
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
                    "You'll move from {} to {} from {when}. {stays} with {} and can no longer be changed in its figures.",
                    old.team_name, self.entry.team_name, old.team_name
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
    let ch = FolderChannel::new(&m.folder);
    let mut info = ch
        .members()
        .ok()
        .and_then(|ms| ms.into_iter().find(|i| i.id == m.member))
        .unwrap_or(MemberInfo { id: m.member.clone(), name: m.name.clone(), joined: m.from, left: None });
    info.left = Some(last);
    ch.save_member(&info).map_err(|e| MoveFailure::Team(format!("Couldn't update {}", m.team_name), e))
}

/// Save a planned join. With `create`, the team folder is made first.
pub fn apply_join(store: &Store, plan: &JoinPlan, create: Option<&TeamConfig>) -> Result<(), MoveFailure> {
    let folder = &plan.entry.folder;
    if let Some(cfg) = create {
        FolderChannel::create(folder, cfg).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                MoveFailure::TeamExists(folder.clone())
            } else {
                MoveFailure::Team("Couldn't create the team".into(), e)
            }
        })?;
    }
    if let Some(old) = &plan.ended {
        mark_left(old, old.to.expect("ended"))?;
    }
    FolderChannel::new(folder)
        .save_member(&MemberInfo { id: plan.entry.member.clone(), name: plan.entry.name.clone(), joined: plan.entry.from, left: None })
        .map_err(|e| MoveFailure::Team("Couldn't add you to the team".into(), e))?;
    store.save_memberships(&plan.memberships).map_err(|e| MoveFailure::Data("Couldn't save teams.json".into(), e))?;
    store.save_settings(&plan.settings).map_err(|e| MoveFailure::Data("Couldn't save settings.json".into(), e))
}

/// Leave the current team (today if today hasn't started, else after today).
/// Returns the ended membership. With `save` false nothing is written.
pub fn leave(store: &Store, today: NaiveDate, save: bool) -> Result<Membership, MoveFailure> {
    let mut ms = store.load_memberships().map_err(|e| MoveFailure::Data("Couldn't read teams.json".into(), e))?;
    let ended = ms.leave(effective_date(today, today_started(store, today)), today).map_err(MoveFailure::Rule)?;
    if save {
        mark_left(&ended, ended.to.expect("ended"))?;
        store.save_memberships(&ms).map_err(|e| MoveFailure::Data("Couldn't save teams.json".into(), e))?;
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
        // Never joined: take the member out of the new team's folder.
        let member_dir = dropped.folder.join("members").join(dropped.member.as_str());
        let _ = std::fs::remove_file(member_dir.join("member.json"));
        let _ = std::fs::remove_dir(&member_dir);
        if let Some(back) = &reopened {
            let ch = FolderChannel::new(&back.folder);
            if let Some(mut info) = ch.members().ok().and_then(|ms| ms.into_iter().find(|i| i.id == back.member)) {
                info.left = None;
                ch.save_member(&info).map_err(|e| MoveFailure::Team(format!("Couldn't update {}", back.team_name), e))?;
            }
        }
        store.save_memberships(&ms).map_err(|e| MoveFailure::Data("Couldn't save teams.json".into(), e))?;
        if let Some(s) = &settings {
            store.save_settings(s).map_err(|e| MoveFailure::Data("Couldn't save settings.json".into(), e))?;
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
