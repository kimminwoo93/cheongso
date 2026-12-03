//! Tauri 진입점과 커맨드. 로직은 `cheongso-core`에 두고 여기서는 호출만 한다.

#[tauri::command]
fn core_version() -> &'static str {
    cheongso_core::version()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![core_version])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
