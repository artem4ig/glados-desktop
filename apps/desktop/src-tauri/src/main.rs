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
        ])
        .run(tauri::generate_context!())
        .expect("failed to run GLaDOS Desktop");
}
