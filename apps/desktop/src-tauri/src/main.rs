#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod state;

fn main() {
    tauri::Builder::default()
        .manage(state::DesktopState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_companion_status,
            commands::set_companion_state,
            commands::set_personality,
            commands::send_message,
            commands::get_conversation_history,
            commands::clear_conversation,
            commands::get_ollama_models,
            commands::set_active_model,
            commands::stop_generation,
            commands::get_audio_status,
            commands::set_audio_settings,
            commands::start_voice_recording,
            commands::finish_voice_recording,
            commands::cancel_voice_input,
            commands::stop_speaking,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run GLaDOS Desktop");
}
