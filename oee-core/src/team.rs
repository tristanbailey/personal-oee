//! Team figures (docs/TEAM_PLAN.md, T-01).
//!
//! Each member publishes one [`TeamDay`] per worked day: the day's totals
//! ([`DayInputs`]) and who and when, never the day itself. A team's figures
//! pool those totals and apply the formulas once, as a week pools its days
//! (FR-051). Pooling takes one team only: [`TeamAggregate::new`] refuses a day
//! from any other team, so figures from two teams can never be mixed.
//!
//! Dates are generic (`D`) so this crate stays free of a date library; the
//! store uses `chrono::NaiveDate`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::metrics::{DayInputs, Metrics};

/// Longest id. Ids are folder names, so they stay short.
pub const MAX_ID_LEN: usize = 40;

/// Why an id was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdError(pub String);

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"{}\" is not a valid id: use 1 to {MAX_ID_LEN} lowercase letters, digits or '-'",
            self.0
        )
    }
}

impl std::error::Error for IdError {}

fn check_id(s: &str) -> Result<(), IdError> {
    let ok = !s.is_empty()
        && s.len() <= MAX_ID_LEN
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(IdError(s.to_string()))
    }
}

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Result<Self, IdError> {
                let s = s.into();
                check_id(&s)?;
                Ok(Self(s))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(s: String) -> Result<Self, IdError> {
                Self::new(s)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

id_type!(
    /// A team. Also the team's folder name.
    TeamId
);
id_type!(
    /// One person in one team. A person gets a new id in each team they join,
    /// so nothing links their days in one team to their days in another.
    MemberId
);

/// One member's published totals for one day.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamDay<D> {
    pub team: TeamId,
    pub member: MemberId,
    pub date: D,
    /// Goes up each time the member's day changes; the highest wins.
    pub revision: u32,
    /// The day's own cycle time. Must match the team's on that date.
    pub cycle_minutes: u32,
    /// The scoring rules the totals were worked out with (T-07).
    pub rules_version: u32,
    pub inputs: DayInputs,
}

/// A day from another team was offered for pooling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherTeam {
    pub expected: TeamId,
    pub found: TeamId,
}

impl fmt::Display for OtherTeam {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a day from team {} can't be pooled into team {}: teams are never pooled together",
            self.found, self.expected
        )
    }
}

impl std::error::Error for OtherTeam {}

/// Why a day was left out of the team's figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The day was scored with a different cycle time from the team's on that date.
    WrongCycle { day: u32, team: u32 },
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SkipReason::WrongCycle { day, team } => {
                write!(f, "scored with {day}-minute blocks; the team uses {team}")
            }
        }
    }
}

/// A day left out, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Skipped<'a, D> {
    pub day: &'a TeamDay<D>,
    pub reason: SkipReason,
}

/// Pooled figures for a set of member-days.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeamTotals {
    /// Member-days that counted. Days off are never published, so never counted.
    pub member_days: usize,
    /// Different members among them.
    pub members: usize,
    pub inputs: DayInputs,
    pub metrics: Metrics,
}

impl TeamTotals {
    fn of<'a, D: 'a>(days: impl IntoIterator<Item = &'a TeamDay<D>>) -> Self {
        let mut inputs = DayInputs::default();
        let mut member_days = 0;
        let mut members = BTreeSet::new();
        for d in days {
            inputs += d.inputs;
            member_days += 1;
            members.insert(&d.member);
        }
        let metrics = if member_days == 0 {
            Metrics::ZERO
        } else {
            Metrics::from_inputs(&inputs)
        };
        TeamTotals {
            member_days,
            members: members.len(),
            inputs,
            metrics,
        }
    }
}

/// One team's published days, checked and ready to pool.
#[derive(Debug, Clone)]
pub struct TeamAggregate<'a, D> {
    team: TeamId,
    included: Vec<&'a TeamDay<D>>,
    skipped: Vec<Skipped<'a, D>>,
}

impl<'a, D: Ord + Copy> TeamAggregate<'a, D> {
    /// Check `days` for `team`.
    ///
    /// - Any day from another team is an error, and nothing is pooled.
    /// - Where a member has more than one copy of a date, the highest revision is kept.
    /// - A day whose cycle time differs from `cycle_on(date)` is skipped and listed.
    pub fn new(
        team: &TeamId,
        days: &'a [TeamDay<D>],
        cycle_on: impl Fn(D) -> u32,
    ) -> Result<Self, OtherTeam> {
        if let Some(d) = days.iter().find(|d| d.team != *team) {
            return Err(OtherTeam {
                expected: team.clone(),
                found: d.team.clone(),
            });
        }
        let mut latest: BTreeMap<(&MemberId, D), &TeamDay<D>> = BTreeMap::new();
        for d in days {
            let slot = latest.entry((&d.member, d.date)).or_insert(d);
            if d.revision > slot.revision {
                *slot = d;
            }
        }
        let mut included = Vec::new();
        let mut skipped = Vec::new();
        for d in latest.into_values() {
            let expected = cycle_on(d.date);
            if d.cycle_minutes == expected {
                included.push(d);
            } else {
                skipped.push(Skipped {
                    day: d,
                    reason: SkipReason::WrongCycle {
                        day: d.cycle_minutes,
                        team: expected,
                    },
                });
            }
        }
        included.sort_by(|a, b| (a.date, &a.member).cmp(&(b.date, &b.member)));
        skipped.sort_by(|a, b| (a.day.date, &a.day.member).cmp(&(b.day.date, &b.day.member)));
        Ok(Self {
            team: team.clone(),
            included,
            skipped,
        })
    }

    pub fn team(&self) -> &TeamId {
        &self.team
    }

    /// The days that count, oldest first.
    pub fn included(&self) -> &[&'a TeamDay<D>] {
        &self.included
    }

    /// The days left out, oldest first.
    pub fn skipped(&self) -> &[Skipped<'a, D>] {
        &self.skipped
    }

    /// Pooled figures for the days that `keep` accepts.
    pub fn pooled(&self, keep: impl Fn(D) -> bool) -> TeamTotals {
        TeamTotals::of(self.included.iter().copied().filter(|d| keep(d.date)))
    }

    /// Pooled figures for each member, for the days that `keep` accepts.
    /// Members with no such day are left out.
    pub fn by_member(&self, keep: impl Fn(D) -> bool) -> Vec<(MemberId, TeamTotals)> {
        let mut groups: BTreeMap<&MemberId, Vec<&TeamDay<D>>> = BTreeMap::new();
        for d in self.included.iter().copied().filter(|d| keep(d.date)) {
            groups.entry(&d.member).or_default().push(d);
        }
        groups
            .into_iter()
            .map(|(m, days)| (m.clone(), TeamTotals::of(days)))
            .collect()
    }

    /// Pooled figures per group, oldest first: `key` gives each date its group,
    /// for example the date itself (per day) or its Monday (per week). Groups
    /// with no days are left out.
    pub fn grouped<K: Ord + Copy>(&self, key: impl Fn(D) -> K) -> Vec<(K, TeamTotals)> {
        let mut groups: BTreeMap<K, Vec<&TeamDay<D>>> = BTreeMap::new();
        for d in self.included.iter().copied() {
            groups.entry(key(d.date)).or_default().push(d);
        }
        groups
            .into_iter()
            .map(|(k, days)| (k, TeamTotals::of(days)))
            .collect()
    }

    /// The scoring-rules versions among the days that `keep` accepts. More than
    /// one means the figures mix rules (T-07).
    pub fn rules_versions(&self, keep: impl Fn(D) -> bool) -> BTreeSet<u32> {
        self.included
            .iter()
            .filter(|d| keep(d.date))
            .map(|d| d.rules_version)
            .collect()
    }
}
