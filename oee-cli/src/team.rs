//! `team …` commands (docs/TEAM_PLAN.md, T-03): create, join, leave, cancel a
//! move, status, and change the team's settings.
//!
//! The team's files live in a shared folder; which team each date belongs to
//! is kept in the person's own data folder (`teams.json`). Joining, moving and
//! leaving take effect today if today's day hasn't been started, otherwise the
//! next day (T-Q11).

use std::path::{Path, PathBuf};

use chrono::{Days, NaiveDate};
use clap::Subcommand;
use oee_core::TeamId;
use oee_store::membership::{effective_date, new_member_id, team_id_from_name, Membership, Memberships};
use oee_store::settings::{AppSettings, SettingsForm};
use oee_store::team::{FolderChannel, MemberInfo, TeamChannel, TeamConfig, TeamSetting};
use serde_json::{json, Value};

use crate::day::{data_err, open, Open};
use crate::output::{CliError, Exit, Reply};
use crate::Context;

/// Longest edit window, in days.
pub const MAX_EDIT_WINDOW_DAYS: u32 = 365;

#[derive(Subcommand, Debug)]
pub enum TeamCommand {
    /// Start a team in a shared folder, using your cycle time and target, and join it.
    Create {
        /// The shared folder (for example in Dropbox). Created if missing; must not hold a team.
        #[arg(long, value_name = "PATH")]
        folder: PathBuf,
        /// The team's name, for example "Team A".
        #[arg(long, value_name = "NAME")]
        name: String,
        /// Your name as the team will see it.
        #[arg(long = "as", value_name = "YOUR NAME")]
        as_name: String,
        /// The team's id (lowercase letters, digits, '-'). Default: from the name.
        #[arg(long, value_name = "ID")]
        id: Option<String>,
    },
    /// Join the team in a shared folder. From an existing team, this is a move.
    Join {
        #[arg(long, value_name = "PATH")]
        folder: PathBuf,
        #[arg(long = "as", value_name = "YOUR NAME")]
        as_name: String,
    },
    /// Leave your team. Your published days stay; you're shown as a former member.
    Leave,
    /// Cancel a move that hasn't started yet.
    CancelMove,
    /// Your team, its settings and its members.
    Status,
    /// The team's figures for a week (default) or a day: pooled, per member, per day, and what was skipped.
    Report {
        /// One day (--date) instead of a week.
        #[arg(long)]
        day: bool,
        /// Any date in the week (default: the week of --date).
        #[arg(long, value_name = "DATE")]
        week_of: Option<String>,
        /// Also return the per-member CSV in `csv`.
        #[arg(long)]
        csv: bool,
        /// A team folder to report on instead of your own team's.
        #[arg(long, value_name = "PATH")]
        folder: Option<PathBuf>,
    },
    /// Change the team's cycle time and target (from tomorrow) or edit window (now).
    Set {
        #[arg(long, value_name = "MINUTES")]
        cycle: Option<String>,
        #[arg(long, value_name = "POINTS")]
        target: Option<String>,
        /// Days a published day can still be changed, 1 to 365.
        #[arg(long, value_name = "DAYS")]
        edit_window: Option<u32>,
    },
}

impl TeamCommand {
    pub fn name(&self) -> &'static str {
        match self {
            TeamCommand::Create { .. } => "team create",
            TeamCommand::Join { .. } => "team join",
            TeamCommand::Leave => "team leave",
            TeamCommand::CancelMove => "team cancel-move",
            TeamCommand::Status => "team status",
            TeamCommand::Report { .. } => "team report",
            TeamCommand::Set { .. } => "team set",
        }
    }
}

pub fn run(ctx: &Context, cmd: &TeamCommand) -> Result<Reply, CliError> {
    match cmd {
        TeamCommand::Create { folder, name, as_name, id } => create(ctx, folder, name, as_name, id.as_deref()),
        TeamCommand::Join { folder, as_name } => join(ctx, folder, as_name),
        TeamCommand::Leave => leave(ctx),
        TeamCommand::CancelMove => cancel_move(ctx),
        TeamCommand::Status => status(ctx),
        TeamCommand::Report { day, week_of, csv, folder } => report(ctx, *day, week_of.as_deref(), *csv, folder.as_deref()),
        TeamCommand::Set { cycle, target, edit_window } => set(ctx, cycle.as_deref(), target.as_deref(), *edit_window),
    }
}

fn team_err(what: &str, e: impl std::fmt::Display) -> CliError {
    CliError::new(Exit::Data, "team_unreadable", format!("{what}: {e}"))
        .hint("Check the shared folder is there and has finished syncing.")
}

fn load_memberships(o: &Open) -> Result<Memberships, CliError> {
    o.store.load_memberships().map_err(|e| data_err("Couldn't read teams.json", e))
}

/// Has today's day been started? An unreadable day file counts as started.
fn today_started(ctx: &Context, o: &Open) -> bool {
    !matches!(o.store.load_day(ctx.now.date), Ok(None))
}

fn display_name(raw: &str) -> Result<String, CliError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 40 {
        return Err(CliError::usage("bad_name", "A name must be 1 to 40 characters."));
    }
    Ok(name.to_string())
}

/// Random enough for a member id: the clock, the process and the team, so
/// one person's ids in two teams differ even when made in the same instant.
fn random(ctx: &Context, team: &TeamId) -> u64 {
    let nanos = ctx.system_nanos();
    let fnv = team.as_str().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    nanos ^ (u64::from(std::process::id()) << 16) ^ (nanos >> 17) ^ fnv ^ (fnv >> 16) ^ (fnv >> 32)
}

/// The local settings with the team's cycle time and target, checked like the Settings tab.
fn adopt(settings: &AppSettings, team: TeamSetting) -> Result<AppSettings, CliError> {
    let mut form = SettingsForm::from_settings(settings);
    form.cycle = team.cycle_minutes.to_string();
    form.target = team.base_target.to_string();
    form.parse().map_err(|m| {
        CliError::new(Exit::Rule, "team_settings_dont_fit", format!("The team's settings don't fit your working day: {m}"))
            .hint("Change your start and finish times with `settings set`, then try again.")
    })
}

fn membership_json(m: &Membership) -> Value {
    json!({
        "team": m.team.as_str(),
        "team_name": m.team_name,
        "member": m.member.as_str(),
        "name": m.name,
        "folder": m.folder.display().to_string(),
        "from": m.from.to_string(),
        "to": m.to.map(|d| d.to_string()),
    })
}

fn setting_json(s: &TeamSetting, settings: &AppSettings) -> Value {
    let max = oee_core::Settings { cycle_minutes: s.cycle_minutes, ..settings.core }.max_points();
    json!({
        "from": s.from.to_string(),
        "cycle_minutes": s.cycle_minutes,
        "target": s.base_target,
        "max_points": max,
        "reachable": s.base_target <= max,
    })
}

/// FR-046a: a target above the most points possible is warned about, never refused.
pub(crate) fn target_warning(target: u32, max: u32) -> Option<Value> {
    (target > max).then(|| {
        json!({
            "type": "warning",
            "code": "target_unreachable",
            "message": format!("A target of {target} can't be reached in a normal day: at most {max} blocks fit. Saved anyway."),
        })
    })
}

/// Write `member.json` with a last day, keeping what the team folder already has.
fn mark_left(m: &Membership, last: NaiveDate) -> Result<(), CliError> {
    let ch = FolderChannel::new(&m.folder);
    let mut info = ch
        .members()
        .ok()
        .and_then(|ms| ms.into_iter().find(|i| i.id == m.member))
        .unwrap_or(MemberInfo { id: m.member.clone(), name: m.name.clone(), joined: m.from, left: None });
    info.left = Some(last);
    ch.save_member(&info).map_err(|e| team_err(&format!("Couldn't update {}", m.team_name), e))
}

/// Join `cfg`'s team in `folder`, moving out of any current team. Shared by create and join.
fn join_team(ctx: &Context, o: &Open, folder: &Path, cfg: &TeamConfig, as_name: &str, created: bool) -> Result<Reply, CliError> {
    let name = display_name(as_name)?;
    let mut ms = load_memberships(o)?;
    let from = effective_date(ctx.now.date, today_started(ctx, o));
    let entry = Membership {
        team: cfg.id.clone(),
        team_name: cfg.name.clone(),
        member: new_member_id(&name, random(ctx, &cfg.id)),
        name: name.clone(),
        folder: folder.to_path_buf(),
        from,
        to: None,
    };
    let ended = ms.join(entry.clone(), ctx.now.date).map_err(|e| CliError::new(Exit::Rule, "cant_join", e.to_string()))?;
    let setting = cfg.setting_on(from);
    let new_settings = adopt(&o.settings, setting)?;
    let saved = !ctx.dry_run;
    if saved {
        if created {
            FolderChannel::create(folder, cfg).map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    CliError::new(Exit::Rule, "team_exists", format!("{} already holds a team.", folder.display()))
                        .hint("Use `team join --folder …` to join it.")
                } else {
                    team_err("Couldn't create the team", e)
                }
            })?;
        }
        if let Some(old) = &ended {
            mark_left(old, old.to.expect("ended"))?;
        }
        FolderChannel::new(folder)
            .save_member(&MemberInfo { id: entry.member.clone(), name, joined: from, left: None })
            .map_err(|e| team_err("Couldn't add you to the team", e))?;
        o.store.save_memberships(&ms).map_err(|e| data_err("Couldn't save teams.json", e))?;
        o.store.save_settings(&new_settings).map_err(|e| data_err("Couldn't save settings.json", e))?;
    }
    let mut notices = Vec::new();
    if let Some(w) = target_warning(setting.base_target, new_settings.core.max_points()) {
        notices.push(w);
    }
    Ok(Reply {
        result: json!({
            "membership": membership_json(&entry),
            "from": from.to_string(),
            "today_counts": from == ctx.now.date,
            "moved_from": ended.as_ref().map(|m| json!({ "team": m.team.as_str(), "team_name": m.team_name, "last_day": m.to.map(|d| d.to_string()) })),
            "settings": { "cycle_minutes": new_settings.core.cycle_minutes, "target": new_settings.core.base_target },
            "created": created,
            "saved": saved,
        }),
        notices,
    })
}

fn create(ctx: &Context, folder: &Path, name: &str, as_name: &str, id: Option<&str>) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let team_name = display_name(name)?;
    let id = match id {
        Some(i) => TeamId::new(i).map_err(|e| CliError::usage("bad_id", e.to_string()))?,
        None => team_id_from_name(&team_name)
            .ok_or_else(|| CliError::usage("bad_id", "Couldn't make an id from the name.").hint("Give one with --id, for example --id team-a."))?,
    };
    if folder.join("team.json").exists() {
        return Err(CliError::new(Exit::Rule, "team_exists", format!("{} already holds a team.", folder.display()))
            .hint("Use `team join --folder …` to join it."));
    }
    let from = effective_date(ctx.now.date, today_started(ctx, &o));
    let cfg = TeamConfig::new(id, team_name, from, o.settings.core.cycle_minutes, o.settings.core.base_target);
    join_team(ctx, &o, folder, &cfg, as_name, true)
}

fn join(ctx: &Context, folder: &Path, as_name: &str) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let cfg = FolderChannel::new(folder).team().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CliError::new(Exit::NotFound, "no_team", format!("There is no team in {}.", folder.display()))
                .hint("Check the folder has synced, or start one with `team create`.")
        } else {
            team_err("Couldn't read team.json", e)
        }
    })?;
    join_team(ctx, &o, folder, &cfg, as_name, false)
}

fn leave(ctx: &Context) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let mut ms = load_memberships(&o)?;
    let from = effective_date(ctx.now.date, today_started(ctx, &o));
    let ended = ms.leave(from).map_err(|e| CliError::new(Exit::Rule, "not_in_a_team", e.to_string()))?;
    let last = ended.to.expect("ended");
    let saved = !ctx.dry_run;
    if saved {
        mark_left(&ended, last)?;
        o.store.save_memberships(&ms).map_err(|e| data_err("Couldn't save teams.json", e))?;
    }
    Ok(json!({
        "team": ended.team.as_str(),
        "team_name": ended.team_name,
        "last_day": last.to_string(),
        "today_counts": last >= ctx.now.date,
        "saved": saved,
    })
    .into())
}

fn cancel_move(ctx: &Context) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let mut ms = load_memberships(&o)?;
    let (dropped, reopened) = ms.cancel_pending(ctx.now.date).ok_or_else(|| {
        CliError::new(Exit::NotFound, "no_pending_move", "There is no move waiting to start.")
    })?;
    let saved = !ctx.dry_run;
    if saved {
        // Never joined: take the member out of the new team's folder.
        let member_dir = dropped.folder.join("members").join(dropped.member.as_str());
        let _ = std::fs::remove_file(member_dir.join("member.json"));
        let _ = std::fs::remove_dir(&member_dir);
        if let Some(back) = &reopened {
            let ch = FolderChannel::new(&back.folder);
            if let Some(mut info) = ch.members().ok().and_then(|ms| ms.into_iter().find(|i| i.id == back.member)) {
                info.left = None;
                ch.save_member(&info).map_err(|e| team_err(&format!("Couldn't update {}", back.team_name), e))?;
            }
        }
        o.store.save_memberships(&ms).map_err(|e| data_err("Couldn't save teams.json", e))?;
    }
    Ok(json!({
        "cancelled": membership_json(&dropped),
        "staying_in": reopened.as_ref().map(membership_json),
        "saved": saved,
    })
    .into())
}

fn status(ctx: &Context) -> Result<Reply, CliError> {
    let o = open(ctx, false)?;
    let ms = load_memberships(&o)?;
    let today = ctx.now.date;
    let current = ms.on(ctx.date);
    let pending = ms.pending(today);
    let Some(m) = current.or_else(|| ms.open()).or(pending) else {
        return Ok(json!({ "member_of": null, "pending_move": null, "team": null, "members": [], "not_ready": 0 }).into());
    };
    let ch = FolderChannel::new(&m.folder);
    let cfg = ch.team().map_err(|e| team_err(&format!("Couldn't read {}'s team.json", m.team_name), e))?;
    let infos = ch.members().map_err(|e| team_err("Couldn't read the team's members", e))?;
    let fetched = ch
        .fetch(NaiveDate::MIN, NaiveDate::MAX)
        .map_err(|e| team_err("Couldn't read the team's days", e))?;
    let members: Vec<Value> = infos
        .iter()
        .map(|i| {
            let last = fetched.summaries.iter().filter(|s| s.member == i.id).map(|s| s.date).max();
            json!({
                "id": i.id.as_str(),
                "name": i.name,
                "joined": i.joined.to_string(),
                "left": i.left.map(|d| d.to_string()),
                "former": i.left.is_some_and(|l| l < today),
                "you": i.id == m.member,
                "last_published": last.map(|d| d.to_string()),
            })
        })
        .collect();
    let now_setting = cfg.setting_on(today);
    Ok(json!({
        "member_of": current.map(membership_json),
        "pending_move": pending.map(membership_json),
        "team": {
            "id": cfg.id.as_str(),
            "name": cfg.name,
            "folder": m.folder.display().to_string(),
            "setting": setting_json(&now_setting, &o.settings),
            "pending_setting": cfg.pending(today).map(|s| setting_json(&s, &o.settings)),
            "edit_window_days": cfg.edit_window_days,
        },
        "members": members,
        "not_ready": fetched.not_ready.len(),
    })
    .into())
}

fn set(ctx: &Context, cycle: Option<&str>, target: Option<&str>, edit_window: Option<u32>) -> Result<Reply, CliError> {
    if cycle.is_none() && target.is_none() && edit_window.is_none() {
        return Err(CliError::usage("nothing_to_set", "Give --cycle, --target or --edit-window."));
    }
    let o = open(ctx, true)?;
    let ms = load_memberships(&o)?;
    let m = ms
        .on(ctx.now.date)
        .or_else(|| ms.open())
        .ok_or_else(|| CliError::new(Exit::Rule, "not_in_a_team", "You're not in a team."))?;
    let ch = FolderChannel::new(&m.folder);
    let mut cfg = ch.team().map_err(|e| team_err("Couldn't read team.json", e))?;
    let mut notices = Vec::new();
    let mut changed_from = None;
    if cycle.is_some() || target.is_some() {
        let from = ctx.now.date.checked_add_days(Days::new(1)).unwrap_or(ctx.now.date);
        let base = cfg.setting_on(from);
        let mut form = SettingsForm::from_settings(&o.settings);
        form.cycle = cycle.map_or(base.cycle_minutes.to_string(), str::to_string);
        form.target = target.map_or(base.base_target.to_string(), str::to_string);
        let checked = form.parse().map_err(|msg| CliError::new(Exit::Rule, "bad_setting", msg))?;
        cfg.set_from(from, checked.core.cycle_minutes, checked.core.base_target);
        if let Some(w) = target_warning(checked.core.base_target, checked.core.max_points()) {
            notices.push(w);
        }
        changed_from = Some(from);
    }
    if let Some(days) = edit_window {
        if !(1..=MAX_EDIT_WINDOW_DAYS).contains(&days) {
            return Err(CliError::new(Exit::Rule, "bad_setting", format!("The edit window must be 1 to {MAX_EDIT_WINDOW_DAYS} days.")));
        }
        cfg.edit_window_days = days;
    }
    let saved = !ctx.dry_run;
    if saved {
        ch.save_team(&cfg).map_err(|e| team_err("Couldn't save team.json", e))?;
    }
    let setting = changed_from.map_or_else(|| cfg.setting_on(ctx.now.date), |f| cfg.setting_on(f));
    Ok(Reply {
        result: json!({
            "team": cfg.id.as_str(),
            "setting": setting_json(&setting, &o.settings),
            "edit_window_days": cfg.edit_window_days,
            "saved": saved,
        }),
        notices,
    })
}

fn totals_json(t: &oee_core::TeamTotals) -> Value {
    json!({
        "member_days": t.member_days,
        "members": t.members,
        "metrics": crate::view::metrics_json(&t.metrics),
        "inputs": crate::view::inputs_json(&t.inputs),
    })
}

fn report(ctx: &Context, day: bool, week_of: Option<&str>, csv: bool, folder: Option<&Path>) -> Result<Reply, CliError> {
    let (from, to) = if day {
        if week_of.is_some() {
            return Err(CliError::usage("conflicting_flags", "Give --day or --week-of, not both."));
        }
        (ctx.date, ctx.date)
    } else {
        let date = match week_of {
            Some(t) => crate::day::parse_date(t, "--week-of")?,
            None => ctx.date,
        };
        let monday = oee_store::weekly::week_start(date);
        (monday, monday + chrono::Duration::days(6))
    };
    let folder = match folder {
        Some(f) => f.to_path_buf(),
        None => {
            let o = open(ctx, false)?;
            let ms = load_memberships(&o)?;
            ms.on(from)
                .or_else(|| ms.on(to))
                .or_else(|| ms.open())
                .map(|m| m.folder.clone())
                .ok_or_else(|| {
                    CliError::new(Exit::NotFound, "no_team", "You're not in a team for those dates.")
                        .hint("Join one with `team join`, or name a team folder with --folder.")
                })?
        }
    };
    let ch = FolderChannel::new(&folder);
    let r = oee_store::team_report::team_report(&ch, from, to).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CliError::new(Exit::NotFound, "no_team", format!("There is no team in {}.", folder.display()))
        } else {
            team_err("Couldn't read the team", e)
        }
    })?;
    Ok(json!({
        "team": { "id": r.config.id.as_str(), "name": r.config.name },
        "period": { "kind": if day { "day" } else { "week" }, "from": from.to_string(), "to": to.to_string() },
        "pooled": totals_json(&r.pooled),
        "members": r.members.iter().map(|m| {
            let mut v = totals_json(&m.totals);
            v["member"] = json!(m.id.as_str());
            v["name"] = json!(m.name);
            v["former"] = json!(m.former);
            v
        }).collect::<Vec<_>>(),
        "days": r.days.iter().map(|(d, t)| {
            let mut v = totals_json(t);
            v["date"] = json!(d.to_string());
            v
        }).collect::<Vec<_>>(),
        "skipped": r.skipped.iter().map(|k| json!({
            "member": k.member.as_str(), "name": k.name, "date": k.date.to_string(), "reason": k.reason,
        })).collect::<Vec<_>>(),
        "rules_versions": r.rules_versions,
        "mixed_rules": r.mixed_rules(),
        "not_ready": r.not_ready,
        "csv": if csv { Value::String(r.csv()) } else { Value::Null },
    })
    .into())
}
