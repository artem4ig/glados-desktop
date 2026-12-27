#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    tauri::Builder::default()
        .manage(glados_core::CoreEngine::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_companion_status,
            commands::set_companion_state,
            commands::set_personality,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run GLaDOS Desktop");
}
