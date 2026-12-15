//! FR-056, D-69: daily totals imported from a spreadsheet, kept in
//! `imported.json` apart from the day files.
//!
//! An imported day has totals only, no blocks. It is scored with the same
//! formulas as any day, through `DayInputs`, so no new maths is needed. A day
//! logged in the app always wins over an imported row for the same date.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use oee_core::{DayInputs, Settings, MAX_CYCLE_MINUTES, MIN_CYCLE_MINUTES};
use serde::{Deserialize, Serialize};

use crate::team::{SavedInputs, SavedLosses};

/// One imported day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedDay {
    pub inputs: SavedInputs,
    pub cycle_minutes: u32,
    /// True when the target was worked out from the day's length (FR-056),
    /// false when the file gave it.
    #[serde(default)]
    pub target_worked_out: bool,
    /// Where the row came from, for example `export-oee.csv:12`.
    #[serde(default)]
    pub source: String,
}

impl ImportedDay {
    /// The day's totals for scoring.
    pub fn inputs(&self) -> DayInputs {
        DayInputs::from(self.inputs).with_cycle(self.cycle_minutes)
    }

    /// What is wrong with the totals, if anything. Used on import and by `check`.
    pub fn problems(&self) -> Vec<String> {
        let i = &self.inputs;
        let l = &i.losses;
        let lost = l.system_down + l.change_over + l.idle + l.management + l.wait;
        let mut out = Vec::new();
        if !(MIN_CYCLE_MINUTES..=MAX_CYCLE_MINUTES).contains(&self.cycle_minutes) {
            out.push(format!(
                "cycle time {} is outside {MIN_CYCLE_MINUTES} to {MAX_CYCLE_MINUTES}",
                self.cycle_minutes
            ));
        }
        if i.planned_minutes + lost > i.day_minutes {
            out.push(format!(
                "planned {} plus lost {} minutes is more than the day's {} minutes",
                i.planned_minutes, lost, i.day_minutes
            ));
        }
        if i.rework_points > i.work_points {
            out.push(format!(
                "Rework points {} are more than Work points {}",
                i.rework_points, i.work_points
            ));
        }
        out
    }
}

/// `imported.json`: every imported day by date.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedFile {
    #[serde(default)]
    pub days: BTreeMap<NaiveDate, ImportedDay>,
}

impl ImportedFile {
    pub fn get(&self, date: NaiveDate) -> Option<&ImportedDay> {
        self.days.get(&date)
    }
}

/// A row refused, or a warning about one: the line in the file and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowNote {
    pub line: usize,
    pub message: String,
}

/// What reading a CSV found. Nothing is saved yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Data rows read, not counting the header or blank rows.
    pub rows_read: usize,
    /// Worked and zero-work days, in file order.
    pub days: Vec<(NaiveDate, ImportedDay)>,
    /// Rows with 0 day minutes: days off.
    pub days_off: Vec<NaiveDate>,
    pub refused: Vec<RowNote>,
    pub warnings: Vec<RowNote>,
}

/// What applying a parsed file to `imported.json` changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    /// Dates that had no imported row before.
    pub added: usize,
    /// Dates whose earlier imported row was replaced.
    pub replaced: usize,
    /// Earlier imported rows taken away because the file now says day off.
    pub removed: usize,
}

/// The columns, found by header name (case, spaces and punctuation ignored).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Col {
    Date,
    Shift,
    Planned,
    SystemDown,
    ChangeOver,
    Idle,
    Manage,
    Wait,
    Points,
    Rework,
    Cycle,
    Target,
    TotalDowntime,
}

const COLUMNS: &[(Col, &[&str], bool)] = &[
    (Col::Date, &["date", "startdate"], true),
    (Col::Shift, &["totalshift"], true),
    (Col::Planned, &["plannednonproductive"], true),
    (Col::SystemDown, &["systemdown"], true),
    (Col::ChangeOver, &["changeover"], true),
    (Col::Idle, &["idle"], true),
    (Col::Manage, &["manage", "management"], true),
    (Col::Wait, &["wait"], true),
    (Col::Points, &["totalpoints"], true),
    (Col::Rework, &["reworkpoints"], true),
    (Col::Cycle, &["cycletime", "cycle"], true),
    (Col::Target, &["target"], false),
    (Col::TotalDowntime, &["totaldowntime"], false),
];

fn label(col: Col) -> &'static str {
    match col {
        Col::Date => "Date",
        Col::Shift => "Total shift",
        Col::Planned => "Planned Non-Productive",
        Col::SystemDown => "System down",
        Col::ChangeOver => "Change over",
        Col::Idle => "Idle",
        Col::Manage => "Manage",
        Col::Wait => "Wait",
        Col::Points => "Total points",
        Col::Rework => "Rework points",
        Col::Cycle => "Cycle time",
        Col::Target => "Target",
        Col::TotalDowntime => "Total downtime",
    }
}

fn normalise(header: &str) -> String {
    header.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// Read a CSV of daily totals (FR-056). `source` names the file in each
/// day's `source`. Whole-file problems (no header, a missing or doubled
/// column) are an `Err`; row problems are listed in `refused`.
pub fn parse(text: &str, source: &str, settings: &Settings) -> Result<Parsed, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut records = records(text).into_iter();
    let (_, header) = records.next().ok_or("The file is empty.")?;
    let mut index: BTreeMap<usize, Col> = BTreeMap::new();
    let mut found: Vec<Col> = Vec::new();
    for (i, h) in header.iter().enumerate() {
        let n = normalise(h);
        if let Some((col, _, _)) = COLUMNS.iter().find(|(_, names, _)| names.contains(&n.as_str())) {
            if found.contains(col) {
                return Err(format!("The column \"{}\" appears twice.", label(*col)));
            }
            found.push(*col);
            index.insert(i, *col);
        }
    }
    let missing: Vec<&str> = COLUMNS
        .iter()
        .filter(|(col, _, required)| *required && !found.contains(col))
        .map(|(col, _, _)| label(*col))
        .collect();
    if !missing.is_empty() {
        return Err(format!("Missing column(s): {}.", missing.join(", ")));
    }

    let mut out = Parsed::default();
    let mut seen: BTreeMap<NaiveDate, usize> = BTreeMap::new();
    for (line, cells) in records {
        if cells.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        out.rows_read += 1;
        let cell = |col: Col| -> &str {
            index
                .iter()
                .find(|(_, c)| **c == col)
                .and_then(|(i, _)| cells.get(*i))
                .map_or("", |s| s.trim())
        };
        let mut why: Vec<String> = Vec::new();
        let date = match parse_date(cell(Col::Date)) {
            Ok(d) => Some(d),
            Err(e) => {
                why.push(e);
                None
            }
        };
        let mut num = |col: Col| -> u32 {
            match parse_number(cell(col)) {
                Ok(n) => n,
                Err(()) => {
                    why.push(format!("{}: \"{}\" isn't a whole number from 0 up", label(col), cell(col)));
                    0
                }
            }
        };
        let shift = num(Col::Shift);
        let planned = num(Col::Planned);
        let losses = SavedLosses {
            system_down: num(Col::SystemDown),
            change_over: num(Col::ChangeOver),
            idle: num(Col::Idle),
            management: num(Col::Manage),
            wait: num(Col::Wait),
        };
        let points = num(Col::Points);
        let rework = num(Col::Rework);
        let cycle = num(Col::Cycle);
        let target = (!cell(Col::Target).is_empty()).then(|| num(Col::Target));
        let total_downtime = (!cell(Col::TotalDowntime).is_empty()).then(|| num(Col::TotalDowntime));
        let lost = losses.system_down + losses.change_over + losses.idle + losses.management + losses.wait;
        if let Some(t) = total_downtime {
            if t != lost {
                why.push(format!("Total downtime {t} doesn't match the five loss columns, which add up to {lost}"));
            }
        }
        if let Some(d) = date {
            if let Some(first) = seen.get(&d) {
                why.push(format!("{d} is already on line {first}"));
            } else {
                seen.insert(d, line);
            }
        }

        // FR-056: a row with 0 day minutes is a day off, and must hold nothing else.
        if shift == 0 {
            if planned + lost + points + rework > 0 {
                why.push("0 day minutes, but planned or lost minutes or points are filled in".into());
            }
            match (date, why.is_empty()) {
                (Some(d), true) => out.days_off.push(d),
                _ => out.refused.push(RowNote { line, message: why.join("; ") }),
            }
            continue;
        }

        let target_worked_out = target.is_none();
        let day = ImportedDay {
            inputs: SavedInputs {
                day_minutes: shift,
                planned_minutes: planned,
                losses,
                work_points: points,
                rework_points: rework,
                target_points: target.unwrap_or_else(|| worked_out_target(settings, shift, cycle)),
            },
            cycle_minutes: cycle,
            target_worked_out,
            source: format!("{source}:{line}"),
        };
        why.extend(day.problems());
        match (date, why.is_empty()) {
            (Some(d), true) => {
                let i = day.inputs();
                if i.work_minutes > i.run_minutes() {
                    out.warnings.push(RowNote {
                        line,
                        message: format!(
                            "{d}: {} points × {cycle} min is more than the {} minutes that ran, so it is over capacity",
                            points,
                            i.run_minutes()
                        ),
                    });
                }
                out.days.push((d, day));
            }
            _ => out.refused.push(RowNote { line, message: why.join("; ") }),
        }
    }
    Ok(out)
}

/// FR-056: the base target, plus or minus 1 per whole cycle time the day is
/// longer or shorter than the default day (FR-047, FR-047a).
pub fn worked_out_target(settings: &Settings, day_minutes: u32, cycle: u32) -> u32 {
    let cycle = cycle.max(1);
    let normal = settings.default_end.saturating_sub(settings.default_start);
    if day_minutes >= normal {
        settings.base_target + (day_minutes - normal) / cycle
    } else {
        settings.base_target.saturating_sub((normal - day_minutes) / cycle)
    }
}

/// Put a parsed file's rows into `file`. With `replace_all`, earlier imported
/// rows are cleared first. A day-off row takes away an earlier imported row
/// for its date, so a corrected sheet can turn a day into a day off.
pub fn apply(file: &mut ImportedFile, parsed: &Parsed, replace_all: bool) -> Applied {
    let mut applied = Applied::default();
    if replace_all {
        file.days.clear();
    }
    for (date, day) in &parsed.days {
        if file.days.insert(*date, day.clone()).is_some() {
            applied.replaced += 1;
        } else {
            applied.added += 1;
        }
    }
    for date in &parsed.days_off {
        if file.days.remove(date).is_some() {
            applied.removed += 1;
        }
    }
    applied
}

fn parse_number(text: &str) -> Result<u32, ()> {
    // A blank cell counts as 0, as Excel leaves empty cells blank.
    if text.is_empty() {
        return Ok(0);
    }
    text.parse::<u32>().map_err(|_| ())
}

fn parse_date(text: &str) -> Result<NaiveDate, String> {
    if let Ok(d) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return Ok(d);
    }
    if let Ok(d) = NaiveDate::parse_from_str(text, "%d/%m/%Y") {
        return Ok(d);
    }
    if text.is_empty() {
        return Err("Date is empty".into());
    }
    if text.chars().any(|c| c.is_ascii_alphabetic()) && !text.chars().any(|c| c == '/' || c == '-') {
        return Err(format!(
            "Date \"{text}\" has no year; use a full date such as 2025-08-18 or 18/08/2025"
        ));
    }
    Err(format!("Date \"{text}\" isn't a date; use 2025-08-18 or 18/08/2025"))
}

/// Split CSV text into records (RFC 4180: quoted fields may hold commas,
/// doubled quotes and line breaks). Each record carries the line it starts on.
fn records(text: &str) -> Vec<(usize, Vec<String>)> {
    let mut out = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut line = 1;
    let mut start = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                fields.push(std::mem::take(&mut field));
                out.push((start, std::mem::take(&mut fields)));
                line += 1;
                start = line;
            }
            '\n' => {
                field.push(c);
                line += 1;
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !fields.is_empty() {
        fields.push(field);
        out.push((start, fields));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oee_core::{day_result, DayStatus};

    const HEADER: &str = "Date,Week num,Total downtime,Total shift,Planned Non-Productive,System down,Change over,Idle,Manage,Wait,Total points,Rework points,Cycle,Availability ,Efficiency ,Quality,OEE";

    fn csv(rows: &[&str]) -> String {
        let mut s = String::from(HEADER);
        for r in rows {
            s.push_str("\r\n");
            s.push_str(r);
        }
        s
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn pct(x: f64) -> String {
        format!("{:.2}%", x * 100.0)
    }

    #[test]
    fn the_owners_layout_reads_and_scores_as_the_sheet_does() {
        // The sheet's own figure columns, worked out with its formulas, match the app's.
        let text = csv(&[
            "02/09/2024,36,50,510,140,0,20,0,0,30,13,0,20,86.49%,81.25%,100.00%,70.27%",
            "12/09/2024,37,40,510,80,0,10,20,10,0,11,1,20,90.70%,53.85%,95.45%,46.62%",
            "04/09/2024,36,120,510,140,0,40,40,20,20,13,0,20,67.57%,104.00%,100.00%,70.27%",
        ]);
        let p = parse(&text, "sheet.csv", &Settings::default()).unwrap();
        assert_eq!((p.rows_read, p.days.len(), p.refused.len()), (3, 3, 0));
        for ((date, day), sheet) in p.days.iter().zip([
            ["86.49%", "81.25%", "100.00%", "70.27%"],
            ["90.70%", "53.85%", "95.45%", "46.62%"],
            ["67.57%", "104.00%", "100.00%", "70.27%"],
        ]) {
            let m = day_result(Some(&day.inputs())).metrics;
            assert_eq!([pct(m.availability), pct(m.efficiency), pct(m.quality), pct(m.oee)], sheet, "{date}");
        }
        // 13 points in 12.5 blocks of run time: over capacity, warned, still imported.
        assert_eq!(p.warnings.len(), 1);
        assert_eq!(p.warnings[0].line, 4);
        assert_eq!(p.days[0].1.source, "sheet.csv:2");
        // No Target column: 510 minutes is 10 short of the 520-minute day, less
        // than a block, so the target stays 20.
        assert_eq!((p.days[0].1.inputs.target_points, p.days[0].1.target_worked_out), (20, true));
    }

    #[test]
    fn a_bom_shuffled_columns_extra_columns_quotes_and_both_date_styles() {
        let text = "\u{feff}Notes,Cycle time,Date,Total points,Rework points,Total shift,Planned Non-Productive,Wait,Manage,Idle,Change over,System down,Target\n\
                    \"late, tired\",20,2025-03-03,15,0,520,60,0,0,0,0,0,18\n\
                    ,20,04/03/2025,14,2,520,60,0,0,0,0,40,\n";
        let p = parse(text, "x.csv", &Settings::default()).unwrap();
        assert_eq!(p.refused, vec![]);
        assert_eq!(p.days.iter().map(|(d, _)| *d).collect::<Vec<_>>(), vec![d(2025, 3, 3), d(2025, 3, 4)]);
        assert_eq!((p.days[0].1.inputs.target_points, p.days[0].1.target_worked_out), (18, false));
        assert_eq!(p.days[1].1.inputs.losses.system_down, 40);
    }

    #[test]
    fn each_refusal_names_its_line_and_reason() {
        let text = csv(&[
            "Aug 18,34,40,510,100,0,40,0,0,0,13,0,20,,,,",
            "32/13/2025,1,0,510,80,0,0,0,0,0,10,0,20,,,,",
            "05/09/2024,36,x,510,80,0,0,0,0,0,10,0,20,,,,",
            "06/09/2024,36,50,510,80,0,20,0,0,0,10,0,20,,,,",
            "09/09/2024,37,0,510,500,0,0,0,0,40,10,0,20,,,,",
            "10/09/2024,37,0,510,80,0,0,0,0,0,3,4,20,,,,",
            "11/09/2024,37,0,510,80,0,0,0,0,0,10,0,3,,,,",
            "11/09/2024,37,0,510,80,0,0,0,0,0,10,0,20,,,,",
            "22/04/2026,17,0,0,110,0,0,0,0,0,9,0,0,,,,",
        ]);
        let p = parse(&text, "x.csv", &Settings::default()).unwrap();
        let lines: Vec<usize> = p.refused.iter().map(|r| r.line).collect();
        assert_eq!(lines, vec![2, 3, 4, 5, 6, 7, 8, 9, 10]);
        let says = |line: usize, text: &str| {
            let r = p.refused.iter().find(|r| r.line == line).unwrap();
            assert!(r.message.contains(text), "line {line}: {}", r.message);
        };
        says(2, "has no year");
        says(3, "isn't a date");
        says(4, "isn't a whole number");
        says(5, "doesn't match the five loss columns");
        says(6, "is more than the day's 510 minutes");
        says(7, "Rework points 4 are more than Work points 3");
        says(8, "cycle time 3 is outside 5 to 100");
        says(9, "is already on line 8");
        says(10, "0 day minutes");
        assert!(p.days.is_empty());
    }

    #[test]
    fn zeros_are_a_day_off_and_minutes_without_points_a_zero_work_day() {
        let text = csv(&[
            "16/10/2024,42,0,0,0,0,0,0,0,0,0,0,0,,,,",
            "29/12/2025,1,0,210,80,0,0,0,0,0,0,0,20,,,,",
        ]);
        let p = parse(&text, "x.csv", &Settings::default()).unwrap();
        assert_eq!(p.days_off, vec![d(2024, 10, 16)]);
        assert_eq!(p.days.len(), 1);
        assert_eq!(day_result(Some(&p.days[0].1.inputs())).status, DayStatus::ZeroWork);
    }

    #[test]
    fn a_missing_column_or_an_empty_file_is_refused_whole() {
        assert!(parse("", "x.csv", &Settings::default()).unwrap_err().contains("empty"));
        let e = parse("Date,Total shift\n2025-01-01,510\n", "x.csv", &Settings::default()).unwrap_err();
        assert!(e.contains("Missing column(s): Planned Non-Productive"), "{e}");
        let e = parse(&format!("{HEADER},Cycle time\n"), "x.csv", &Settings::default()).unwrap_err();
        assert!(e.contains("appears twice"), "{e}");
    }

    #[test]
    fn the_worked_out_target_follows_the_days_length() {
        let s = Settings::default();
        // 520 is the default day.
        assert_eq!(worked_out_target(&s, 520, 20), 20);
        assert_eq!(worked_out_target(&s, 580, 20), 23);
        assert_eq!(worked_out_target(&s, 450, 20), 17);
        // The same as the app's rule for a day that starts on time and finishes late.
        assert_eq!(worked_out_target(&s, 580, 20), s.target_points(s.default_start, s.default_end + 60));
    }

    #[test]
    fn importing_again_replaces_and_a_day_off_takes_a_row_away() {
        let first = parse(&csv(&["01/10/2024,40,0,510,80,0,0,0,0,0,10,0,20,,,,", "02/10/2024,40,0,510,80,0,0,0,0,0,11,0,20,,,,"]), "a.csv", &Settings::default()).unwrap();
        let mut file = ImportedFile::default();
        assert_eq!(apply(&mut file, &first, false), Applied { added: 2, replaced: 0, removed: 0 });
        assert_eq!(apply(&mut file, &first, false), Applied { added: 0, replaced: 2, removed: 0 });
        let fix = parse(&csv(&["02/10/2024,40,0,0,0,0,0,0,0,0,0,0,0,,,,", "03/10/2024,40,0,510,80,0,0,0,0,0,9,0,20,,,,"]), "b.csv", &Settings::default()).unwrap();
        assert_eq!(apply(&mut file, &fix, false), Applied { added: 1, replaced: 0, removed: 1 });
        assert_eq!(file.days.keys().copied().collect::<Vec<_>>(), vec![d(2024, 10, 1), d(2024, 10, 3)]);
        assert_eq!(apply(&mut file, &fix, true), Applied { added: 1, replaced: 0, removed: 0 });
        assert_eq!(file.days.len(), 1);
    }
}
