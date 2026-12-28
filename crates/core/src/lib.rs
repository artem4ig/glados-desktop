//! Core domain and state management for the GLaDOS companion.

mod domain;
mod error;
mod manager;
mod personality;

pub use domain::{CompanionState, CompanionStatus, PersonalityProfile};
pub use error::CoreError;
pub use manager::CoreEngine;
pub use personality::{build_system_prompt, glados_profile, PersonalitySpec, GLADOS_PERSONALITY};
