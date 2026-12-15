//! Personal OEE storage and app-level logic, with no UI.
//!
//! Shared by the desktop app (`oee-app`) and the command-line tool, so both
//! read and write the same files and apply the same rules.
//!
//! - [`store`]: saved days, calendar, settings and UI state under one folder.
//! - [`settings`]: day defaults, the downtime shortcut and the weekly goal.
//! - [`start`]: time parsing and the Not started screen's rules.
//! - [`tabs`]: the screens and which one was open last.
//! - [`lock`]: the lock file the open app holds, so the CLI doesn't write underneath it.
//! - [`calendar`]: adding weekly break and meeting entries, with the form's checks.
//! - [`weekly`]: week, trend and over-capacity figures from saved days.
//! - [`membership`]: which team each date belongs to (`teams.json`).
//! - [`days`]: saving a day and keeping its team up to date; every change to a day goes through it.
//! - [`publish`]: publishing each day's totals to its team, with an outbox for retries.
//! - [`team_report`]: one team's figures for a range of dates, with CSV.
//! - [`team`]: team files in a shared folder, and the team channel.
//! - [`export_range`]: which dates to export, and writing the CSV files.

pub mod calendar;
pub mod check;
pub mod clock;
pub mod days;
pub mod export_range;
pub mod imported;
pub mod location;
pub mod lock;
pub mod membership;
pub mod moves;
pub mod publish;
pub mod ranges;
pub mod seed;
pub mod settings;
pub mod start;
pub mod store;
pub mod tabs;
pub mod team;
pub mod team_report;
pub mod weekly;
