//! Which team each date belongs to, kept in the member's own data folder
//! (`teams.json`; docs/TEAM_PLAN.md "Moving to another team").
//!
//! A person is in one team on any date, or in none. Joining, moving and
//! leaving take effect today if today's day hasn't been started, and the next
//! day if it has (T-Q11), so a started day never changes team.

use std::path::PathBuf;

use chrono::NaiveDate;
use oee_core::{MemberId, TeamId};
use serde::{Deserialize, Serialize};

/// One stretch of time in one team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub team: TeamId,
    pub team_name: String,
    /// This person's id in that team (new for each team).
    pub member: MemberId,
    /// The name shown to the team.
    pub name: String,
    /// The team's shared folder on this machine.
    pub folder: PathBuf,
    /// First day that counts for the team.
    pub from: NaiveDate,
    /// Last day that counts, once they leave or move.
    #[serde(default)]
    pub to: Option<NaiveDate>,
    /// T-09: the membership (by its member id) this one's move ended, so
    /// cancelling the move reopens that one and no other. `None` for a first
    /// join, a join after leaving, and entries saved before T-09.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<MemberId>,
    /// T-12: the person's own cycle time and target before this join, kept
    /// while it waits to start so cancelling it can put them back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_before: Option<CycleAndTarget>,
}

/// The two settings a team decides for its members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CycleAndTarget {
    pub cycle_minutes: u32,
    pub base_target: u32,
}

impl Membership {
    pub fn covers(&self, date: NaiveDate) -> bool {
        self.from <= date && self.to.map_or(true, |t| date <= t)
    }
}

/// `teams.json`: every membership, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memberships {
    #[serde(default)]
    pub entries: Vec<Membership>,
}

/// Why a change of team was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveError {
    AlreadyIn(String),
    NotInATeam,
    MovePending { team_name: String, from: NaiveDate },
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MoveError::AlreadyIn(t) => write!(f, "You're already in {t}."),
            MoveError::NotInATeam => write!(f, "You're not in a team."),
            MoveError::MovePending { team_name, from } => {
                write!(f, "A move to {team_name} from {from} is already waiting. Cancel it first.")
            }
        }
    }
}

impl std::error::Error for MoveError {}

/// When a join, move or leave takes effect: today if today's day hasn't been
/// started, otherwise tomorrow (T-Q11).
pub fn effective_date(today: NaiveDate, today_started: bool) -> NaiveDate {
    if today_started {
        today.succ_opt().unwrap_or(today)
    } else {
        today
    }
}

impl Memberships {
    /// The membership covering `date`.
    pub fn on(&self, date: NaiveDate) -> Option<&Membership> {
        self.entries.iter().find(|m| m.covers(date))
    }

    /// The membership with no end, if any (it may start after today).
    pub fn open(&self) -> Option<&Membership> {
        self.entries.iter().find(|m| m.to.is_none())
    }

    /// A membership that starts after `today`: a move waiting for midnight.
    pub fn pending(&self, today: NaiveDate) -> Option<&Membership> {
        self.entries.iter().find(|m| m.from > today)
    }

    /// Join `new.team` from `new.from`. Any open membership ends the day
    /// before, and the new one records it in `replaces`. Returns the
    /// membership that was ended, so its team can be told.
    pub fn join(&mut self, mut new: Membership, today: NaiveDate) -> Result<Option<Membership>, MoveError> {
        if let Some(p) = self.pending(today) {
            return Err(MoveError::MovePending { team_name: p.team_name.clone(), from: p.from });
        }
        if let Some(open) = self.open() {
            if open.team == new.team {
                return Err(MoveError::AlreadyIn(open.team_name.clone()));
            }
        }
        let ended = self.end_open(new.from);
        // Only a membership still kept can be reopened by a cancel.
        new.replaces = ended.as_ref().filter(|e| self.entries.iter().any(|m| m.member == e.member)).map(|e| e.member.clone());
        self.entries.push(new);
        Ok(ended)
    }

    /// Leave the current team from `from` (its last day is the day before).
    /// Refused while a move is waiting (T-16): the open membership would be
    /// the waiting one, so cancel the move first, as for a join.
    pub fn leave(&mut self, from: NaiveDate, today: NaiveDate) -> Result<Membership, MoveError> {
        if let Some(p) = self.pending(today) {
            return Err(MoveError::MovePending { team_name: p.team_name.clone(), from: p.from });
        }
        if self.open().is_none() {
            return Err(MoveError::NotInATeam);
        }
        Ok(self.end_open(from).expect("an open membership"))
    }

    /// Undo a move that hasn't started: drop it and reopen the membership
    /// that move ended, if it ended one. A membership the person left on
    /// their own stays ended (T-09). Returns (the dropped move, the reopened membership).
    pub fn cancel_pending(&mut self, today: NaiveDate) -> Option<(Membership, Option<Membership>)> {
        let ix = self.entries.iter().position(|m| m.from > today)?;
        let dropped = self.entries.remove(ix);
        let day_before = dropped.from.pred_opt()?;
        let replaced = dropped.replaces.as_ref();
        let reopened = self
            .entries
            .iter_mut()
            .find(|m| Some(&m.member) == replaced && m.to == Some(day_before))
            .map(|m| {
                m.to = None;
                m.clone()
            });
        Some((dropped, reopened))
    }

    /// End the open membership so its last day is the day before `from`. A
    /// membership that would end before it began is removed. Returns it as ended.
    fn end_open(&mut self, from: NaiveDate) -> Option<Membership> {
        let ix = self.entries.iter().position(|m| m.to.is_none())?;
        let last = from.pred_opt()?;
        let mut ended = self.entries[ix].clone();
        ended.to = Some(last);
        if last < ended.from {
            self.entries.remove(ix);
        } else {
            self.entries[ix].to = Some(last);
        }
        Some(ended)
    }
}

/// A new member id from a display name and some randomness: "ana-3f9a".
pub fn new_member_id(name: &str, random: u64) -> MemberId {
    let mut slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    slug.truncate(30);
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "member" } else { slug };
    MemberId::new(format!("{slug}-{:04x}", random & 0xffff)).expect("a valid id")
}

/// A team id from its name: "Team A" → "team-a".
pub fn team_id_from_name(name: &str) -> Option<TeamId> {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let mut slug = slug;
    slug.truncate(oee_core::team::MAX_ID_LEN);
    TeamId::new(slug.trim_end_matches('-')).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
    }

    fn m(team: &str, from: u32) -> Membership {
        Membership {
            team: TeamId::new(team).unwrap(),
            team_name: format!("Team {team}"),
            member: MemberId::new(format!("ana-{team}")).unwrap(),
            name: "Ana".into(),
            folder: format!("/shared/{team}").into(),
            from: date(from),
            to: None,
            replaces: None,
            settings_before: None,
        }
    }

    #[test]
    fn a_move_takes_effect_today_only_if_today_has_not_started() {
        assert_eq!(effective_date(date(11), false), date(11));
        assert_eq!(effective_date(date(11), true), date(12));
    }

    #[test]
    fn moving_ends_the_old_team_the_day_before_and_each_date_has_one_team() {
        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        let ended = ms.join(m("b", 12), date(11)).unwrap().unwrap();
        assert_eq!((ended.team.as_str(), ended.to), ("a", Some(date(11))));
        assert_eq!(ms.on(date(11)).unwrap().team.as_str(), "a");
        assert_eq!(ms.on(date(12)).unwrap().team.as_str(), "b");
        assert_eq!(ms.on(date(3)), None);
        assert_eq!(ms.pending(date(11)).unwrap().team.as_str(), "b");
    }

    #[test]
    fn joining_the_same_team_or_a_second_pending_move_is_refused() {
        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        assert!(matches!(ms.join(m("a", 5), date(5)), Err(MoveError::AlreadyIn(_))));
        ms.join(m("b", 12), date(11)).unwrap();
        assert!(matches!(ms.join(m("c", 12), date(11)), Err(MoveError::MovePending { .. })));
    }

    #[test]
    fn a_pending_move_can_be_cancelled() {
        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        ms.join(m("b", 12), date(11)).unwrap();
        let (dropped, reopened) = ms.cancel_pending(date(11)).unwrap();
        assert_eq!(dropped.team.as_str(), "b");
        assert_eq!(reopened.unwrap().to, None);
        assert_eq!(ms.entries.len(), 1);
        assert_eq!(ms.on(date(20)).unwrap().team.as_str(), "a");
        assert_eq!(ms.cancel_pending(date(11)), None);
    }

    #[test]
    fn cancelling_a_join_after_leaving_does_not_reopen_the_team_that_was_left() {
        // T-09: leave after starting today (last day the 11th), then join B
        // from the 12th. Cancelling the join leaves the person in no team.
        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        ms.leave(date(12), date(11)).unwrap();
        assert_eq!(ms.join(m("b", 12), date(11)).unwrap(), None);
        let (dropped, reopened) = ms.cancel_pending(date(11)).unwrap();
        assert_eq!(dropped.team.as_str(), "b");
        assert_eq!(reopened, None);
        assert_eq!(ms.open(), None);
        assert_eq!(ms.on(date(11)).unwrap().to, Some(date(11)), "the left team keeps its last day");
        assert_eq!(ms.on(date(12)), None);
    }

    #[test]
    fn leaving_keeps_the_past_and_a_same_day_leave_before_starting_removes_it() {
        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        assert_eq!(ms.leave(date(9), date(8)).unwrap().to, Some(date(8)));
        assert_eq!(ms.on(date(8)).unwrap().team.as_str(), "a");
        assert_eq!(ms.on(date(9)), None);
        assert_eq!(ms.leave(date(10), date(9)), Err(MoveError::NotInATeam));

        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        ms.leave(date(4), date(4)).unwrap();
        assert!(ms.entries.is_empty());
    }

    #[test]
    fn leaving_with_a_move_waiting_is_refused_until_the_move_is_cancelled() {
        let mut ms = Memberships::default();
        ms.join(m("a", 4), date(4)).unwrap();
        ms.join(m("b", 12), date(11)).unwrap();
        let before = ms.clone();
        assert_eq!(ms.leave(date(12), date(11)), Err(MoveError::MovePending { team_name: "Team b".into(), from: date(12) }));
        assert_eq!(ms, before, "nothing changed");
        ms.cancel_pending(date(11)).unwrap();
        assert_eq!(ms.leave(date(12), date(11)).unwrap().team.as_str(), "a");
    }

    #[test]
    fn ids_come_from_names() {
        assert_eq!(new_member_id("Ana Ruiz", 0x3f9a).as_str(), "ana-ruiz-3f9a");
        assert_eq!(new_member_id("  ", 1).as_str(), "member-0001");
        assert_eq!(new_member_id("Zoë!", 0x12345).as_str(), "zo-2345");
        assert_eq!(team_id_from_name("Team A").unwrap().as_str(), "team-a");
        assert_eq!(team_id_from_name("!!!"), None);
    }
}
