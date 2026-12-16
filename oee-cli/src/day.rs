//! `day …` commands: the lifecycle of one day (docs/CLI_API.md 5.1).
//!
//! Each command loads the day, catches the tracker up to `--now`, applies one
//! action, saves (unless `--dry-run`) and prints the new state. No background
//! process: time only moves when `--now` moves.

use chrono::NaiveDate;
use clap::Subcommand;
use oee_core::{day_result, Mode, Notice, Tracker};
use oee_store::days::Days;
use oee_store::publish::{Published, Publisher};
use oee_store::settings::AppSettings;
use oee_store::start::{parse_hhmm, planned_for, validate_start};
use oee_store::store::Store;
use serde_json::{json, Value};

use crate::output::{CliError, Exit, Reply};
use crate::view::{self, hhmm};
use crate::Context;

#[derive(Subcommand, Debug)]
pub enum DayCommand {
    /// Start the day, from the weekly calendar's planned windows.
    Start {
        /// Start time HH:MM, not later than now. Default: now.
        #[arg(long, value_name = "HH:MM")]
        at: Option<String>,
    },
    /// Mode, current block, time left and the metrics so far.
    Status,
    /// Work becomes Downtime, Downtime becomes Work.
    Toggle,
    /// Explicit downtime start or stop; refused if already in that state.
    #[command(subcommand)]
    Downtime(DowntimeCommand),
    /// Move the finish later; reopens an ended day.
    Extend {
        #[arg(long, value_name = "HH:MM")]
        to: String,
    },
    /// Remove the blocks before a time: the day starts there instead.
    Trim {
        #[arg(long, value_name = "HH:MM")]
        from: String,
    },
    /// End the day now.
    End,
    /// Finalise: uncategorised lost blocks become System Down.
    Finish,
    /// The whole record: planned windows, stops, every block, metrics.
    Show,
    /// Saved days with their status and OEE.
    List {
        #[arg(long, value_name = "DATE")]
        from: Option<String>,
        #[arg(long, value_name = "DATE")]
        to: Option<String>,
    },
    /// Remove a saved day (needs --yes).
    Delete,
    /// FR-055d: leave a finished day out of the operating range and forecasts
    /// (illness, travel, setup). It still counts in every score and report.
    LeaveOut {
        #[arg(value_enum)]
        state: OnOff,
    },
}

#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnOff {
    On,
    Off,
}

#[derive(Subcommand, Debug, Clone, Copy)]
pub enum DowntimeCommand {
    Start,
    Stop,
}

impl DayCommand {
    pub fn name(&self) -> &'static str {
        match self {
            DayCommand::Start { .. } => "day start",
            DayCommand::Status => "day status",
            DayCommand::Toggle => "day toggle",
            DayCommand::Downtime(DowntimeCommand::Start) => "day downtime start",
            DayCommand::Downtime(DowntimeCommand::Stop) => "day downtime stop",
            DayCommand::Extend { .. } => "day extend",
            DayCommand::Trim { .. } => "day trim",
            DayCommand::End => "day end",
            DayCommand::Finish => "day finish",
            DayCommand::Show => "day show",
            DayCommand::List { .. } => "day list",
            DayCommand::Delete => "day delete",
            DayCommand::LeaveOut { .. } => "day leave-out",
        }
    }
}

pub fn run(ctx: &Context, cmd: &DayCommand) -> Result<Reply, CliError> {
    match cmd {
        DayCommand::Start { at } => start(ctx, at.as_deref()),
        DayCommand::Status => status(ctx),
        DayCommand::Toggle => toggle(ctx, Want::Either),
        DayCommand::Downtime(DowntimeCommand::Start) => toggle(ctx, Want::Start),
        DayCommand::Downtime(DowntimeCommand::Stop) => toggle(ctx, Want::Stop),
        DayCommand::Extend { to } => extend(ctx, to),
        DayCommand::Trim { from } => trim(ctx, from),
        DayCommand::End => end(ctx),
        DayCommand::Finish => finish(ctx),
        DayCommand::Show => show(ctx),
        DayCommand::List { from, to } => list(ctx, from.as_deref(), to.as_deref()),
        DayCommand::Delete => delete(ctx),
        DayCommand::LeaveOut { state } => leave_out(ctx, *state == OnOff::On),
    }
}

// ---- shared helpers -------------------------------------------------------

pub(crate) struct Open {
    pub(crate) store: Store,
    pub(crate) settings: AppSettings,
    pub(crate) calendar: oee_core::WeeklyCalendar,
}

pub(crate) fn data_err(what: &str, e: impl std::fmt::Display) -> CliError {
    CliError::new(Exit::Data, "data_unreadable", format!("{what}: {e}"))
        .hint("Run `office-oee check` to find the bad file.")
}

pub(crate) fn open(ctx: &Context, writes: bool) -> Result<Open, CliError> {
    let store = Store::new(ctx.data_folder(writes)?);
    let settings = store
        .load_settings()
        .map_err(|e| data_err("Couldn't read settings.json", e))?
        .unwrap_or_default();
    let calendar = store
        .load_calendar()
        .map_err(|e| data_err("Couldn't read calendar.json", e))?
        .unwrap_or_default();
    Ok(Open { store, settings, calendar })
}

/// The minute the engine runs at for `date`: now if it is today, the end of
/// the day for a past date, the start of the day for a future one.
pub(crate) fn now_for(ctx: &Context, date: NaiveDate) -> u32 {
    ctx.now.minute_for(date)
}

fn require_today(ctx: &Context) -> Result<(), CliError> {
    if ctx.date != ctx.now.date {
        return Err(CliError::new(
            Exit::Rule,
            "not_today",
            format!("This command works on the current day, but the day is {} and now is {}.", ctx.date, ctx.now.date),
        )
        .hint("Use `--date` equal to today, or edit past days with the `block` commands."));
    }
    Ok(())
}

pub(crate) fn load_tracker(ctx: &Context, o: &Open) -> Result<(Tracker, Vec<Notice>), CliError> {
    let record = o
        .store
        .load_day(ctx.date)
        .map_err(|e| data_err(&format!("Couldn't read the day {}", ctx.date), e))?
        .ok_or_else(|| {
            CliError::new(Exit::NotFound, "no_day", format!("No day has been started for {}.", ctx.date))
                .hint("Run `office-oee day start`.")
        })?;
    Ok(Tracker::resume_with_notices(record, o.settings.core, now_for(ctx, ctx.date)))
}

/// What a write did: whether the day was written, and what its team made of it.
pub(crate) struct Saved {
    pub(crate) written: bool,
    team: Option<Value>,
}

impl Saved {
    /// `notices` with the team notice, if any, at the end.
    pub(crate) fn with_team(self, mut notices: Vec<Value>) -> Vec<Value> {
        notices.extend(self.team);
        notices
    }
}

fn days(o: &Open) -> Days {
    Days::new(o.store.clone(), Publisher::new(env!("CARGO_PKG_VERSION")))
}

/// T-04: publish the day just written (or deleted) to its team, if any, with
/// what else is owed (T-30), and say what happened to it. Never fails the command.
fn tell_team(ctx: &Context, o: &Open, days: &Days) -> Option<Value> {
    let done = days.publish(ctx.date, ctx.now, o.settings.core);
    let own = &done.first()?.published;
    (*own != Published::NoTeam).then(|| json!({ "type": "team", "code": own.code(), "message": own.message(ctx.date) }))
}

/// Save unless `--dry-run`, then tell the team.
pub(crate) fn save(ctx: &Context, o: &Open, t: &Tracker) -> Result<Saved, CliError> {
    if ctx.dry_run {
        return Ok(Saved { written: false, team: None });
    }
    let days = days(o);
    days.save(ctx.date, &t.record).map_err(|e| data_err(&format!("Couldn't save the day {}", ctx.date), e))?;
    Ok(Saved { written: true, team: tell_team(ctx, o, &days) })
}

pub(crate) fn notices_json(n: &[Notice]) -> Vec<Value> {
    n.iter().map(view::notice_json).collect()
}

/// The start of the block running at `now`, or `None` when the day has ended
/// or `now` is outside it. `day status` reports it and `--block now` uses it.
pub(crate) fn current_block(t: &Tracker, now: u32) -> Option<u32> {
    let r = &t.record;
    if matches!(t.mode(), Mode::Ended) || now < r.start || now >= r.end {
        return None;
    }
    let cycle = r.cycle_minutes.max(1);
    Some(r.start + (now - r.start) / cycle * cycle)
}

/// The state of the day: what `status` prints and every write returns.
pub(crate) fn state_json(ctx: &Context, t: &Tracker) -> Value {
    let now = now_for(ctx, ctx.date);
    let live = t.live_record(now);
    let inputs = t.inputs_at(now);
    let block = match current_block(t, now) {
        None => Value::Null,
        Some(start) => {
            let cycle = live.cycle_minutes;
            json!({
                "number": (start - live.start) / cycle + 1,
                "of": live.slot_count(),
                "start": hhmm(start),
                "end": hhmm(start + cycle),
                "minutes_left": start + cycle - now,
            })
        }
    };
    json!({
        "date": ctx.date.to_string(),
        "mode": view::mode_json(t.mode()),
        "start": hhmm(live.start),
        "end": hhmm(live.end),
        "finalised": live.finalised,
        "block": block,
        "uncategorised_blocks": live.uncategorised().len(),
        "metrics": view::result_json(&day_result(Some(&inputs))),
        "inputs": view::inputs_json(&inputs),
    })
}

pub(crate) fn with_saved(mut state: Value, saved: bool) -> Value {
    state["saved"] = json!(saved);
    state
}

pub(crate) fn parse_time(text: &str, flag: &str) -> Result<u32, CliError> {
    parse_hhmm(text).ok_or_else(|| {
        CliError::usage("bad_time", format!("Couldn't read {flag} \"{text}\". Use HH:MM, for example 17:40."))
    })
}

pub(crate) fn parse_date(text: &str, flag: &str) -> Result<NaiveDate, CliError> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").map_err(|_| {
        CliError::usage("bad_date", format!("Couldn't read {flag} \"{text}\". Use YYYY-MM-DD, for example 2026-11-02."))
    })
}

// ---- commands ---------------------------------------------------------------

fn start(ctx: &Context, at: Option<&str>) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    if ctx.date > ctx.now.date {
        return Err(CliError::new(Exit::Rule, "future_date", "A day can't be started in the future."));
    }
    if o.store
        .load_day(ctx.date)
        .map_err(|e| data_err(&format!("Couldn't read the day {}", ctx.date), e))?
        .is_some()
    {
        return Err(CliError::new(Exit::Rule, "day_exists", format!("A day for {} is already started.", ctx.date))
            .hint("Run `office-oee day status`, or `day delete --yes` to start again."));
    }
    let now = now_for(ctx, ctx.date);
    let start = match at {
        Some(text) if ctx.date == ctx.now.date => validate_start(text, now)
            .map_err(|m| CliError::usage("bad_start", m))?,
        Some(text) => parse_time(text, "--at")?,
        None if ctx.date == ctx.now.date => now,
        None => o.settings.core.default_start,
    };
    let planned = planned_for(&o.calendar, ctx.date);
    // A team day starts with the team's cycle time and target, and records the team (T-08).
    let (mut t, source) = oee_store::moves::start_day(&o.store, ctx.date, start, planned, o.settings.core);
    let notices = t.tick(now);
    let saved = save(ctx, &o, &t)?;
    let mut notices = notices_json(&notices);
    // T-13: the team folder couldn't be read, so say whose settings the day uses.
    if let Some((code, message)) = source.notice() {
        notices.push(json!({ "type": "warning", "code": code, "message": message }));
    }
    Ok(Reply { result: with_saved(state_json(ctx, &t), saved.written), notices: saved.with_team(notices) })
}

fn status(ctx: &Context) -> Result<Reply, CliError> {
    let o = open(ctx, false)?;
    let (t, notices) = load_tracker(ctx, &o)?;
    Ok(Reply { result: state_json(ctx, &t), notices: notices_json(&notices) })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Either,
    Start,
    Stop,
}

fn toggle(ctx: &Context, want: Want) -> Result<Reply, CliError> {
    require_today(ctx)?;
    let o = open(ctx, true)?;
    let (mut t, notices) = load_tracker(ctx, &o)?;
    let refuse = |code: &str, msg: String| Err(CliError::new(Exit::Rule, code, msg));
    match (t.mode(), want) {
        (Mode::Planned { until, .. }, _) => {
            return refuse(
                "in_planned_downtime",
                format!("Planned downtime is running until {}, so the toggle is ignored (FR-036).", hhmm(until)),
            )
        }
        (Mode::Ended, _) => {
            return Err(CliError::new(Exit::Rule, "day_ended", "The day has ended.")
                .hint("Run `office-oee day extend --to HH:MM` to reopen it."))
        }
        (Mode::Downtime { since }, Want::Start) => {
            return refuse("already_in_downtime", format!("A stop has been running since {}.", hhmm(since)))
        }
        (Mode::Work, Want::Stop) => return refuse("not_in_downtime", "No stop is running.".into()),
        _ => {}
    }
    let toggled = t.toggle_downtime_report(ctx.now.minutes);
    let saved = save(ctx, &o, &t)?;
    let stopped = toggled.stopped.map(|s| {
        let message = match s.lost_blocks {
            0 => format!("{} min stop ignored. It counts as Work.", s.minutes),
            1 => format!("{} min stop logged as 1 lost block. Categorise it later.", s.minutes),
            n => format!("{} min stop logged as {n} lost blocks. Categorise them later.", s.minutes),
        };
        json!({ "minutes": s.minutes, "lost_blocks": s.lost_blocks, "message": message })
    });
    let mut state = with_saved(state_json(ctx, &t), saved.written);
    state["stopped"] = stopped.unwrap_or(Value::Null);
    Ok(Reply { result: state, notices: saved.with_team(notices_json(&notices)) })
}

fn extend(ctx: &Context, to: &str) -> Result<Reply, CliError> {
    require_today(ctx)?;
    let end = parse_time(to, "--to")?;
    let o = open(ctx, true)?;
    let (mut t, notices) = load_tracker(ctx, &o)?;
    if end <= t.record.end {
        return Err(CliError::new(
            Exit::Rule,
            "not_later",
            format!("The day already finishes at {}; --to must be later.", hhmm(t.record.end)),
        ));
    }
    t.extend_to(end, ctx.now.minutes);
    let saved = save(ctx, &o, &t)?;
    Ok(Reply { result: with_saved(state_json(ctx, &t), saved.written), notices: saved.with_team(notices_json(&notices)) })
}

fn trim(ctx: &Context, from: &str) -> Result<Reply, CliError> {
    let new_start = parse_time(from, "--from")?;
    let o = open(ctx, true)?;
    let (mut t, notices) = load_tracker(ctx, &o)?;
    if let Err(e) = t.trim_start_to(new_start) {
        let code = match e {
            oee_core::TrimError::NotLater => "not_later",
            oee_core::TrimError::OffGrid => "off_grid",
            oee_core::TrimError::NoBlocksLeft => "no_blocks_left",
        };
        return Err(CliError::new(Exit::Rule, code, format!("{e}.")));
    }
    let saved = save(ctx, &o, &t)?;
    Ok(Reply { result: with_saved(state_json(ctx, &t), saved.written), notices: saved.with_team(notices_json(&notices)) })
}

fn end(ctx: &Context) -> Result<Reply, CliError> {
    require_today(ctx)?;
    let o = open(ctx, true)?;
    let (mut t, mut notices) = load_tracker(ctx, &o)?;
    if t.mode() == Mode::Ended {
        return Err(CliError::new(Exit::Rule, "already_ended", "The day has already ended.")
            .hint("Run `office-oee day extend --to HH:MM` to reopen it."));
    }
    notices.extend(t.end_now(ctx.now.minutes));
    let saved = save(ctx, &o, &t)?;
    Ok(Reply { result: with_saved(state_json(ctx, &t), saved.written), notices: saved.with_team(notices_json(&notices)) })
}

fn finish(ctx: &Context) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let (mut t, notices) = load_tracker(ctx, &o)?;
    let defaulted = t.record.uncategorised().len();
    t.finalise();
    let saved = save(ctx, &o, &t)?;
    let mut state = with_saved(state_json(ctx, &t), saved.written);
    state["defaulted_to_system_down"] = json!(defaulted);
    Ok(Reply { result: state, notices: saved.with_team(notices_json(&notices)) })
}

/// FR-055d: mark or unmark a finished day. Today's day can be marked once it
/// has ended.
fn leave_out(ctx: &Context, on: bool) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let (mut t, notices) = load_tracker(ctx, &o)?;
    if ctx.date >= ctx.now.date && !matches!(t.mode(), Mode::Ended) {
        return Err(CliError::new(Exit::Rule, "day_not_finished", format!("The day {} hasn't finished yet.", ctx.date))
            .hint("Only a finished day can be left out of the range. Run `office-oee day end` first."));
    }
    let changed = t.record.leave_out_of_range != on;
    t.record.leave_out_of_range = on;
    let saved = if changed { save(ctx, &o, &t)? } else { Saved { written: false, team: None } };
    let mut state = with_saved(state_json(ctx, &t), saved.written);
    state["leave_out_of_range"] = json!(on);
    state["changed"] = json!(changed);
    Ok(Reply { result: state, notices: saved.with_team(notices_json(&notices)) })
}

fn show(ctx: &Context) -> Result<Reply, CliError> {
    let o = open(ctx, false)?;
    let (t, notices) = load_tracker(ctx, &o)?;
    let now = now_for(ctx, ctx.date);
    let live = t.live_record(now);
    let blocks = live.blocks();
    let mut state = state_json(ctx, &t);
    state["record"] = view::record_json(&live, &blocks);
    Ok(Reply { result: state, notices: notices_json(&notices) })
}

fn list(ctx: &Context, from: Option<&str>, to: Option<&str>) -> Result<Reply, CliError> {
    let o = open(ctx, false)?;
    let from = from.map(|d| parse_date(d, "--from")).transpose()?;
    let to = to.map(|d| parse_date(d, "--to")).transpose()?;
    let mut days = Vec::new();
    for date in o.store.list_days() {
        if from.is_some_and(|f| date < f) || to.is_some_and(|t| date > t) {
            continue;
        }
        let record = match o.store.load_day(date) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(e) => {
                days.push(json!({ "date": date.to_string(), "error": e.to_string() }));
                continue;
            }
        };
        let t = Tracker::resume(record, o.settings.core, now_for(ctx, date));
        let now = now_for(ctx, date);
        let r = day_result(Some(&t.inputs_at(now)));
        days.push(json!({
            "date": date.to_string(),
            "start": hhmm(t.record.start),
            "end": hhmm(t.record.end),
            "finalised": t.record.finalised,
            "mode": view::mode_json(t.mode())["kind"],
            "status": view::status_name(r.status),
            "oee": view::metrics_json(&r.metrics)["oee"],
            "oee_display": view::metrics_json(&r.metrics)["display"]["oee"],
        }));
    }
    Ok(Reply { result: json!({ "days": days }), notices: vec![] })
}

fn delete(ctx: &Context) -> Result<Reply, CliError> {
    if !ctx.yes {
        return Err(CliError::usage(
            "confirmation_required",
            format!("Deleting the day {} can't be undone.", ctx.date),
        )
        .hint("Add --yes to confirm."));
    }
    let o = open(ctx, true)?;
    let exists = o
        .store
        .load_day(ctx.date)
        .map_err(|e| data_err(&format!("Couldn't read the day {}", ctx.date), e))?
        .is_some();
    if !exists {
        return Err(CliError::new(Exit::NotFound, "no_day", format!("No day has been started for {}.", ctx.date)));
    }
    if ctx.dry_run {
        return Ok(Reply { result: json!({ "date": ctx.date.to_string(), "deleted": false, "saved": false }), notices: vec![] });
    }
    let days = days(&o);
    days.delete(ctx.date).map_err(|e| data_err(&format!("Couldn't delete the day {}", ctx.date), e))?;
    let saved = Saved { written: true, team: tell_team(ctx, &o, &days) };
    Ok(Reply { result: json!({ "date": ctx.date.to_string(), "deleted": true, "saved": true }), notices: saved.with_team(vec![]) })
}
