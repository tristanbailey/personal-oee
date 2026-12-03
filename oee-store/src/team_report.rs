//! One team's figures for a range of dates (docs/TEAM_PLAN.md, T-05, T-06):
//! pooled totals, a row per member, a row per day, and what was left out.
//! Shared by `office-oee team report` and the app's Team screen.

use std::io;

use chrono::NaiveDate;
use oee_core::{LostCategory, MemberId, Metrics, TeamAggregate, TeamTotals};

use crate::team::{MemberInfo, TeamChannel, TeamConfig, TeamDaySummary};

/// One member's row.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberRow {
    pub id: MemberId,
    pub name: String,
    /// Left the team before the report's last day.
    pub former: bool,
    pub totals: TeamTotals,
}

/// A day left out of the figures, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedRow {
    pub member: MemberId,
    pub name: String,
    pub date: NaiveDate,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TeamReport {
    pub config: TeamConfig,
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub pooled: TeamTotals,
    pub members: Vec<MemberRow>,
    pub days: Vec<(NaiveDate, TeamTotals)>,
    pub skipped: Vec<SkippedRow>,
    /// Scoring-rules versions among the days counted; more than one is a mix (T-07).
    pub rules_versions: Vec<u32>,
    /// Day files there but not readable yet.
    pub not_ready: usize,
}

impl TeamReport {
    pub fn mixed_rules(&self) -> bool {
        self.rules_versions.len() > 1
    }
}

fn name_of(infos: &[MemberInfo], id: &MemberId) -> String {
    infos.iter().find(|i| &i.id == id).map_or_else(|| id.to_string(), |i| i.name.clone())
}

/// Build the report for `from..=to` from a team's channel.
pub fn team_report(ch: &impl TeamChannel, from: NaiveDate, to: NaiveDate) -> io::Result<TeamReport> {
    let config = ch.team()?;
    let infos = ch.members()?;
    let fetched = ch.fetch(from, to)?;
    let (ours, theirs): (Vec<&TeamDaySummary>, Vec<&TeamDaySummary>) =
        fetched.summaries.iter().partition(|s| s.team == config.id);
    let days: Vec<_> = ours.iter().map(|s| s.to_team_day()).collect();
    let agg = TeamAggregate::new(&config.id, &days, |d| config.cycle_on(d)).expect("only this team's days");

    let mut skipped: Vec<SkippedRow> = agg
        .skipped()
        .iter()
        .map(|k| SkippedRow {
            member: k.day.member.clone(),
            name: name_of(&infos, &k.day.member),
            date: k.day.date,
            reason: k.reason.to_string(),
        })
        .collect();
    skipped.extend(theirs.iter().map(|s| SkippedRow {
        member: s.member.clone(),
        name: name_of(&infos, &s.member),
        date: s.date,
        reason: format!("belongs to team {}, not {}", s.team, config.id),
    }));
    skipped.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));

    let members = agg
        .by_member(|_| true)
        .into_iter()
        .map(|(id, totals)| {
            let info = infos.iter().find(|i| i.id == id);
            MemberRow {
                name: info.map_or_else(|| id.to_string(), |i| i.name.clone()),
                former: info.and_then(|i| i.left).is_some_and(|l| l < to),
                id,
                totals,
            }
        })
        .collect();

    Ok(TeamReport {
        pooled: agg.pooled(|_| true),
        days: agg.grouped(|d| d),
        rules_versions: agg.rules_versions(|_| true).into_iter().collect(),
        members,
        skipped,
        not_ready: fetched.not_ready.len(),
        config,
        from,
        to,
    })
}

/// One CSV field, quoted when it needs to be (RFC 4180).
fn field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn pct(x: f64) -> String {
    format!("{:.1}", x * 100.0)
}

fn row(name: &str, t: &TeamTotals) -> String {
    let i = &t.inputs;
    let m: &Metrics = &t.metrics;
    let mut cols = vec![field(name), t.member_days.to_string(), i.day_minutes.to_string(), i.planned_minutes.to_string(), i.downtime_minutes().to_string()];
    cols.extend(LostCategory::ALL.iter().map(|c| i.losses.get(*c).to_string()));
    cols.extend([
        i.work_points.to_string(),
        i.target_points.to_string(),
        i.rework_points.to_string(),
        pct(m.availability),
        pct(m.efficiency),
        pct(m.quality),
        pct(m.oee),
    ]);
    cols.join(",")
}

impl TeamReport {
    /// A row per member, then the pooled team row. Percentages to one decimal place.
    pub fn csv(&self) -> String {
        let mut out = String::from(
            "Member,Days,Day minutes,Planned minutes,Downtime minutes,System down,Change over,Idle,Management,Wait,Points,Target,Rework,Availability %,Efficiency %,Quality %,OEE %\r\n",
        );
        for m in &self.members {
            let label = if m.former { format!("{} (former)", m.name) } else { m.name.clone() };
            out.push_str(&row(&label, &m.totals));
            out.push_str("\r\n");
        }
        out.push_str(&row(&format!("{} (pooled)", self.config.name), &self.pooled));
        out.push_str("\r\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team::{FolderChannel, SavedInputs, SavedLosses};
    use oee_core::TeamId;

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    fn summary(team: &str, member: &str, d: u32, planned: u32, losses: SavedLosses, points: u32, rework: u32) -> TeamDaySummary {
        TeamDaySummary {
            team: TeamId::new(team).unwrap(),
            member: MemberId::new(member).unwrap(),
            date: date(d),
            time_zone: String::new(),
            revision: 1,
            cycle_minutes: 20,
            rules_version: 1,
            app_version: String::new(),
            inputs: SavedInputs { day_minutes: 520, planned_minutes: planned, losses, work_points: points, rework_points: rework, target_points: 20 },
        }
    }

    fn l(sd: u32, co: u32, idle: u32, mg: u32, wait: u32) -> SavedLosses {
        SavedLosses { system_down: sd, change_over: co, idle, management: mg, wait }
    }

    fn folder(name: &str) -> (std::path::PathBuf, FolderChannel) {
        let dir = std::env::temp_dir().join(format!("oee-team-report-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ch = FolderChannel::create(&dir, &TeamConfig::new(TeamId::new("team-a").unwrap(), "Team A", date(1), 20, 20)).unwrap();
        for (id, n, left) in [("ana-1", "Ana", None), ("ben-1", "Ben", Some(date(5))), ("cai-1", "Cai, Jr", None)] {
            ch.save_member(&MemberInfo { id: MemberId::new(id).unwrap(), name: n.into(), joined: date(1), left }).unwrap();
        }
        (dir, ch)
    }

    #[test]
    fn appendix_a_shared_between_three_members_reports_58_4_percent() {
        let (dir, ch) = folder("appendix");
        // PRD Appendix A, Week 4, as three members' days.
        ch.publish(&summary("team-a", "ana-1", 4, 150, l(0, 20, 0, 80, 0), 14, 0)).unwrap();
        ch.publish(&summary("team-a", "ben-1", 4, 110, l(60, 10, 0, 50, 0), 11, 1)).unwrap();
        ch.publish(&summary("team-a", "cai-1", 5, 110, l(0, 30, 20, 0, 20), 15, 2)).unwrap();
        ch.publish(&summary("team-a", "ana-1", 6, 90, l(0, 20, 0, 0, 0), 18, 0)).unwrap();
        ch.publish(&summary("team-a", "cai-1", 7, 90, l(0, 30, 40, 20, 0), 16, 0)).unwrap();
        let r = team_report(&ch, date(4), date(10)).unwrap();
        assert_eq!(format!("{:.1}", r.pooled.metrics.oee * 100.0), "58.4");
        assert_eq!((r.pooled.member_days, r.pooled.members), (5, 3));
        assert_eq!(r.members.iter().map(|m| (m.name.as_str(), m.totals.member_days, m.former)).collect::<Vec<_>>(),
            [("Ana", 2, false), ("Ben", 1, true), ("Cai, Jr", 2, false)]);
        assert_eq!(r.days.len(), 4);
        assert!(!r.mixed_rules());
        let csv = r.csv();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 5);
        assert!(lines[2].starts_with("Ben (former),1,"));
        assert!(lines[3].starts_with("\"Cai, Jr\",2,"));
        assert!(lines[4].starts_with("Team A (pooled),5,2600,550,400,60,110,60,150,20,74,100,3,80.5,74.0,98.0,58.4"), "{}", lines[4]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn skipped_days_are_listed_with_reasons_and_mixed_rules_are_flagged() {
        let (dir, ch) = folder("skipped");
        let mut wrong = summary("team-a", "ben-1", 5, 100, l(0, 0, 0, 0, 0), 15, 0);
        wrong.cycle_minutes = 40;
        ch.publish(&wrong).unwrap();
        let mut v2 = summary("team-a", "cai-1", 5, 100, l(0, 0, 0, 0, 0), 15, 0);
        v2.rules_version = 2;
        ch.publish(&v2).unwrap();
        ch.publish(&summary("team-a", "ana-1", 4, 100, l(0, 0, 0, 0, 0), 15, 0)).unwrap();
        // A summary from another team copied into this folder.
        let stray = summary("team-b", "ana-1", 6, 100, l(0, 0, 0, 0, 0), 15, 0);
        crate::store::write_json(&dir.join("members/ana-1/days/2027-01-06.json"), &stray).unwrap();
        let r = team_report(&ch, date(4), date(10)).unwrap();
        assert_eq!(r.pooled.member_days, 2);
        assert_eq!(r.skipped.len(), 2);
        assert_eq!((r.skipped[0].name.as_str(), r.skipped[0].reason.as_str()), ("Ben", "scored with 40-minute blocks; the team uses 20"));
        assert!(r.skipped[1].reason.contains("belongs to team team-b"));
        assert_eq!(r.rules_versions, [1, 2]);
        assert!(r.mixed_rules());
        let _ = std::fs::remove_dir_all(dir);
    }
}
