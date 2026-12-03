//! The top-level screens and which one was open last (D-29).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Today,
    Week,
    /// T-06: the team's figures.
    Team,
    Calendar,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Today, Tab::Week, Tab::Team, Tab::Calendar, Tab::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Today => "Today",
            Tab::Week => "Week",
            Tab::Team => "Team",
            Tab::Calendar => "Calendar",
            Tab::Settings => "Settings",
        }
    }
}

/// Remembered between launches, in `ui.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiState {
    #[serde(default)]
    pub tab: Tab,
}
