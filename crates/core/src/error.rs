use thiserror::Error;

use crate::domain::CompanionState;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("Invalid state transition from {current} to {requested}.")]
    InvalidTransition {
        current: &'static str,
        requested: &'static str,
    },
    #[error("Personality id and name must not be empty.")]
    InvalidPersonality,
    #[error("The companion state lock is unavailable.")]
    StateUnavailable,
}

impl CoreError {
    pub(crate) fn invalid_transition(current: CompanionState, requested: CompanionState) -> Self {
        Self::InvalidTransition {
            current: current.as_str(),
            requested: requested.as_str(),
        }
    }
}
