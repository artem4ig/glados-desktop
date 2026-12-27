use glados_core::{CompanionState, CompanionStatus, CoreEngine, PersonalityProfile};
use tauri::State;

#[tauri::command]
pub fn get_companion_status(engine: State<'_, CoreEngine>) -> Result<CompanionStatus, String> {
    engine.status().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_companion_state(
    engine: State<'_, CoreEngine>,
    state: CompanionState,
) -> Result<CompanionStatus, String> {
    engine.set_state(state).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_personality(
    engine: State<'_, CoreEngine>,
    personality: PersonalityProfile,
) -> Result<CompanionStatus, String> {
    engine
        .set_personality(personality)
        .map_err(|error| error.to_string())
}
