//! `data seed`, `data reset` and `check` (docs/CLI_API.md 5.5): known
//! datasets for tests, a clean slate, and a health check.

use std::path::PathBuf;

use clap::Subcommand;
use oee_store::store::Store;
use oee_store::{check, imported, seed};
use serde_json::{json, Value};

use crate::day::{data_err, open};
use crate::output::{CliError, Exit, Reply};
use crate::Context;

#[derive(Subcommand, Debug)]
pub enum DataCommand {
    /// Fill the data folder with a known dataset around --date's week.
    Seed {
        /// empty | week4 | example-week | day-off-week | zero-work-day | over-capacity | uncategorised-day | streak-3
        #[arg(long, value_name = "NAME")]
        scenario: String,
    },
    /// Delete every saved day, the calendar, settings and UI state (needs --yes).
    Reset,
    /// Import days kept before the app, from a spreadsheet CSV (FR-056).
    #[command(subcommand)]
    Import(ImportCommand),
}

#[derive(Subcommand, Debug)]
pub enum ImportCommand {
    /// Import daily totals from a CSV in the spreadsheet totals layout. Imports
    /// nothing if any row is refused, unless --skip-bad.
    Totals {
        /// The CSV file.
        file: PathBuf,
        /// Clear every earlier imported row first.
        #[arg(long)]
        replace: bool,
        /// Import the good rows and list the refused ones.
        #[arg(long)]
        skip_bad: bool,
    },
    /// Delete imported.json (needs --yes). Days logged in the app are untouched.
    Remove,
}

impl DataCommand {
    pub fn name(&self) -> &'static str {
        match self {
            DataCommand::Seed { .. } => "data seed",
            DataCommand::Reset => "data reset",
            DataCommand::Import(ImportCommand::Totals { .. }) => "data import totals",
            DataCommand::Import(ImportCommand::Remove) => "data import remove",
        }
    }
}

pub fn run(ctx: &Context, cmd: &DataCommand) -> Result<Reply, CliError> {
    match cmd {
        DataCommand::Seed { scenario } => seed_data(ctx, scenario),
        DataCommand::Reset => reset(ctx),
        DataCommand::Import(ImportCommand::Totals { file, replace, skip_bad }) => import_totals(ctx, file, *replace, *skip_bad),
        DataCommand::Import(ImportCommand::Remove) => import_remove(ctx),
    }
}

/// `data import totals` (FR-056, D-69).
fn import_totals(ctx: &Context, path: &std::path::Path, replace: bool, skip_bad: bool) -> Result<Reply, CliError> {
    let o = open(ctx, true)?;
    let text = std::fs::read_to_string(path).map_err(|e| {
        CliError::new(Exit::NotFound, "no_file", format!("Couldn't read {}: {e}", path.display()))
    })?;
    let source = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let parsed = imported::parse(&text, &source, &o.settings.core).map_err(|e| {
        CliError::new(Exit::Rule, "bad_import_file", format!("{}: {e}", path.display()))
            .hint("Save the sheet as CSV UTF-8 with the columns of the spreadsheet totals export.")
    })?;
    let note = |n: &imported::RowNote| json!({ "line": n.line, "reason": n.message });
    if !parsed.refused.is_empty() && !skip_bad {
        let shown: Vec<String> = parsed.refused.iter().take(10).map(|n| format!("line {}: {}", n.line, n.message)).collect();
        let more = parsed.refused.len().saturating_sub(10);
        let tail = if more > 0 { format!("; and {more} more") } else { String::new() };
        return Err(CliError::new(
            Exit::Rule,
            "rows_refused",
            format!("{} of {} rows refused, so nothing was imported. {}{tail}", parsed.refused.len(), parsed.rows_read, shown.join("; ")),
        )
        .hint("Fix the rows and import again, or add --skip-bad to import the good rows."));
    }
    let mut file = o.store.load_imported().map_err(|e| data_err("Couldn't read imported.json", e))?;
    let applied = imported::apply(&mut file, &parsed, replace);
    let logged: std::collections::BTreeSet<_> = o.store.list_days().into_iter().collect();
    let shadowed: Vec<String> = parsed.days.iter().filter(|(d, _)| logged.contains(d)).map(|(d, _)| d.to_string()).collect();
    let dates = parsed.days.iter().map(|(d, _)| *d).chain(parsed.days_off.iter().copied());
    let (first, last) = (dates.clone().min(), dates.max());
    if !ctx.dry_run {
        if file.days.is_empty() {
            o.store.remove_imported().map_err(|e| data_err("Couldn't remove imported.json", e))?;
        } else {
            o.store.save_imported(&file).map_err(|e| data_err("Couldn't save imported.json", e))?;
        }
    }
    Ok(json!({
        "file": path.display().to_string(),
        "rows_read": parsed.rows_read,
        "imported": parsed.days.len(),
        "added": applied.added,
        "replaced": applied.replaced,
        "days_off": parsed.days_off.len(),
        "removed": applied.removed,
        "refused": parsed.refused.iter().map(note).collect::<Vec<_>>(),
        "warnings": parsed.warnings.iter().map(note).collect::<Vec<_>>(),
        "logged_in_app": shadowed,
        "first": first.map(|d| d.to_string()),
        "last": last.map(|d| d.to_string()),
        "imported_days_total": file.days.len(),
        "saved": !ctx.dry_run,
    })
    .into())
}

/// `data import remove`: delete imported.json.
fn import_remove(ctx: &Context) -> Result<Reply, CliError> {
    if !ctx.yes {
        return Err(CliError::usage("confirmation_required", "Removing deletes every imported day.")
            .hint("Add --yes to confirm. Days logged in the app are kept."));
    }
    let store = Store::new(ctx.data_folder(true)?);
    let days = store.load_imported().map_err(|e| data_err("Couldn't read imported.json", e))?.days.len();
    let removed = if ctx.dry_run { false } else { store.remove_imported().map_err(|e| data_err("Couldn't remove imported.json", e))? };
    Ok(json!({ "removed": removed, "days": days, "saved": !ctx.dry_run }).into())
}

fn seed_data(ctx: &Context, scenario: &str) -> Result<Reply, CliError> {
    let built = seed::build(scenario, ctx.date).ok_or_else(|| {
        let names: Vec<&str> = seed::SCENARIOS.iter().map(|(n, _)| *n).collect();
        CliError::usage("bad_scenario", format!("Unknown scenario \"{scenario}\"."))
            .hint(format!("Use one of: {}.", names.join(", ")))
    })?;
    let store = Store::new(ctx.data_folder(true)?);
    if !store.is_empty() && !ctx.yes {
        return Err(CliError::new(
            Exit::Rule,
            "data_not_empty",
            format!("{} already holds data, and seeding replaces all of it.", store.root().display()),
        )
        .hint("Add --yes to replace it."));
    }
    let dates: Vec<String> = built.days.iter().map(|(d, _)| d.to_string()).collect();
    if !ctx.dry_run {
        store.clear().map_err(|e| data_err("Couldn't clear the data folder", e))?;
        for (date, record) in &built.days {
            store.save_day(*date, record).map_err(|e| data_err(&format!("Couldn't save {date}"), e))?;
        }
        store
            .save_settings(&Default::default())
            .map_err(|e| data_err("Couldn't save settings.json", e))?;
        if built.calendar != Default::default() {
            store
                .save_calendar(&built.calendar)
                .map_err(|e| data_err("Couldn't save calendar.json", e))?;
        }
    }
    Ok(json!({ "scenario": scenario, "days": dates, "saved": !ctx.dry_run }).into())
}

fn reset(ctx: &Context) -> Result<Reply, CliError> {
    if !ctx.yes {
        return Err(CliError::usage("confirmation_required", "Resetting deletes every saved day, the calendar and the settings.")
            .hint("Add --yes to confirm."));
    }
    let store = Store::new(ctx.data_folder(true)?);
    let removed = if ctx.dry_run { 0 } else { store.clear().map_err(|e| data_err("Couldn't clear the data folder", e))? };
    Ok(json!({ "removed_files": removed, "saved": !ctx.dry_run }).into())
}

/// `check`: read every file and test the invariants. Exit 5 if anything is wrong.
pub fn check(ctx: &Context) -> Result<Reply, CliError> {
    // Open the folder directly: a bad settings or calendar file is a finding, not a reason to stop.
    let store = Store::new(ctx.data_folder(false)?);
    let report = check::run(&store, &Default::default());
    let problems: Vec<Value> = report
        .problems
        .iter()
        .map(|p| json!({ "file": p.file, "code": p.code, "message": p.message }))
        .collect();
    if !problems.is_empty() {
        let list: Vec<String> = report.problems.iter().map(|p| format!("{}: {} ({})", p.file, p.message, p.code)).collect();
        return Err(CliError::new(Exit::Data, "check_failed", format!("{} problem(s): {}", problems.len(), list.join("; ")))
            .hint("Fix or delete the named files."));
    }
    Ok(json!({ "healthy": true, "files_checked": report.files_checked, "days_checked": report.days_checked, "problems": problems }).into())
}
