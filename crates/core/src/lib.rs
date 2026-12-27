//! Core domain and state management for the GLaDOS companion.

mod domain;
mod error;
mod manager;

pub use domain::{CompanionState, CompanionStatus, PersonalityProfile};
pub use error::CoreError;
pub use manager::CoreEngine;
