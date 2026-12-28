use std::{
    future::Future,
    sync::RwLock,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{
    domain::{CompanionState, CompanionStatus, PersonalityProfile},
    error::CoreError,
};

/// Owns companion state and enforces valid domain transitions.
pub struct CoreEngine {
    status: RwLock<CompanionStatus>,
}

impl CoreEngine {
    pub fn new(active_personality: PersonalityProfile) -> Self {
        Self {
            status: RwLock::new(CompanionStatus {
                state: CompanionState::Idle,
                active_personality,
                last_activity_timestamp_ms: None,
            }),
        }
    }

    pub fn status(&self) -> Result<CompanionStatus, CoreError> {
        self.status
            .read()
            .map(|status| status.clone())
            .map_err(|_| CoreError::StateUnavailable)
    }

    pub fn set_state(&self, requested: CompanionState) -> Result<CompanionStatus, CoreError> {
        let mut status = self
            .status
            .write()
            .map_err(|_| CoreError::StateUnavailable)?;
        if status.state == requested {
            return Ok(status.clone());
        }
        if !is_valid_transition(status.state, requested) {
            return Err(CoreError::invalid_transition(status.state, requested));
        }

        status.state = requested;
        status.last_activity_timestamp_ms = Some(now_unix_ms());
        Ok(status.clone())
    }

    /// Runs an asynchronous operation while the companion is Thinking and restores Idle
    /// regardless of whether the operation succeeds or returns an error.
    pub async fn while_thinking<T, E, F>(&self, operation: F) -> Result<Result<T, E>, CoreError>
    where
        F: Future<Output = Result<T, E>>,
    {
        self.set_state(CompanionState::Thinking)?;
        let outcome = operation.await;
        self.set_state(CompanionState::Idle)?;
        Ok(outcome)
    }

    /// Marks local speech playback as Speaking and restores Idle after it ends.
    pub async fn while_speaking<T, E, F>(&self, operation: F) -> Result<Result<T, E>, CoreError>
    where
        F: Future<Output = Result<T, E>>,
    {
        self.set_state(CompanionState::Thinking)?;
        self.set_state(CompanionState::Speaking)?;
        let outcome = operation.await;
        self.set_state(CompanionState::Idle)?;
        Ok(outcome)
    }

    pub fn set_personality(
        &self,
        personality: PersonalityProfile,
    ) -> Result<CompanionStatus, CoreError> {
        if personality.id.trim().is_empty()
            || personality.name.trim().is_empty()
            || personality.system_prompt.trim().is_empty()
        {
            return Err(CoreError::InvalidPersonality);
        }

        let mut status = self
            .status
            .write()
            .map_err(|_| CoreError::StateUnavailable)?;
        if status.active_personality == personality {
            return Ok(status.clone());
        }

        status.active_personality = personality;
        status.last_activity_timestamp_ms = Some(now_unix_ms());
        Ok(status.clone())
    }
}

impl Default for CoreEngine {
    fn default() -> Self {
        Self::new(PersonalityProfile::glados())
    }
}

fn is_valid_transition(current: CompanionState, requested: CompanionState) -> bool {
    use CompanionState::{Error, Idle, Listening, Speaking, Thinking};

    if requested == Error {
        return true;
    }

    matches!(
        (current, requested),
        (Idle, Listening | Thinking)
            | (Listening, Idle | Thinking)
            | (Thinking, Idle | Listening | Speaking)
            | (Speaking, Idle | Listening | Thinking)
            | (Error, Idle)
    )
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_idle_with_glados_personality() {
        let engine = CoreEngine::default();
        let status = engine.status().expect("status should be available");

        assert_eq!(status.state, CompanionState::Idle);
        assert_eq!(status.active_personality.id, "glados");
        assert_eq!(status.active_personality.name, "GLaDOS");
        assert_eq!(status.last_activity_timestamp_ms, None);
    }

    #[test]
    fn accepts_valid_state_transitions_and_updates_activity_time() {
        let engine = CoreEngine::default();

        let status = engine
            .set_state(CompanionState::Listening)
            .expect("idle can transition to listening");

        assert_eq!(status.state, CompanionState::Listening);
        assert!(status.last_activity_timestamp_ms.is_some());
    }

    #[test]
    fn rejects_invalid_transitions_without_mutating_status() {
        let engine = CoreEngine::default();
        let before = engine.status().expect("status should be available");

        let error = engine
            .set_state(CompanionState::Speaking)
            .expect_err("idle cannot transition directly to speaking");

        assert_eq!(
            error,
            CoreError::InvalidTransition {
                current: "idle",
                requested: "speaking",
            }
        );
        assert_eq!(engine.status().expect("status should be available"), before);
    }

    #[test]
    fn repeated_state_is_idempotent() {
        let engine = CoreEngine::default();
        let before = engine.status().expect("status should be available");

        let after = engine
            .set_state(CompanionState::Idle)
            .expect("setting the current state is allowed");

        assert_eq!(after, before);
    }

    #[test]
    fn error_state_can_only_recover_to_idle() {
        let engine = CoreEngine::default();
        engine
            .set_state(CompanionState::Error)
            .expect("any state can transition to error");

        assert!(engine.set_state(CompanionState::Thinking).is_err());
        assert_eq!(
            engine
                .set_state(CompanionState::Idle)
                .expect("error can recover to idle")
                .state,
            CompanionState::Idle
        );
    }

    #[test]
    fn switches_personality_and_rejects_invalid_profiles() {
        let engine = CoreEngine::default();
        let alternate = PersonalityProfile {
            id: "focused".to_owned(),
            name: "Focused".to_owned(),
            description: "A focused testing personality.".to_owned(),
            system_prompt: "Be concise and focused.".to_owned(),
        };

        let status = engine
            .set_personality(alternate.clone())
            .expect("valid personality should be accepted");
        assert_eq!(status.active_personality, alternate);

        let invalid = PersonalityProfile {
            id: " ".to_owned(),
            name: "No id".to_owned(),
            description: String::new(),
            system_prompt: "Prompt".to_owned(),
        };
        assert_eq!(
            engine
                .set_personality(invalid)
                .expect_err("empty id is invalid"),
            CoreError::InvalidPersonality
        );
    }

    #[tokio::test]
    async fn restores_idle_after_successful_operation() {
        let engine = CoreEngine::default();

        let outcome = engine
            .while_thinking(async { Ok::<_, &'static str>("response") })
            .await
            .expect("state transitions should succeed");

        assert_eq!(outcome, Ok("response"));
        assert_eq!(
            engine.status().expect("status should be available").state,
            CompanionState::Idle
        );
    }

    #[tokio::test]
    async fn restores_idle_after_failed_operation() {
        let engine = CoreEngine::default();

        let outcome = engine
            .while_thinking(async { Err::<(), _>("provider unavailable") })
            .await
            .expect("state restoration should succeed");

        assert_eq!(outcome, Err("provider unavailable"));
        assert_eq!(
            engine.status().expect("status should be available").state,
            CompanionState::Idle
        );
    }
}
