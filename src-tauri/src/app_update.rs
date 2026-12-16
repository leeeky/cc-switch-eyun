use serde::Serialize;
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyUpdate {
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoUpdateStatus {
    pub supported: bool,
    pub enabled: bool,
    pub downloading: bool,
    pub ready: Option<ReadyUpdate>,
    pub routing_in_use: bool,
}

pub fn is_portable() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("portable.ini").is_file()))
        .unwrap_or(false)
}

pub fn ready() -> Option<ReadyUpdate> {
    None
}

pub fn status(routing_in_use: bool) -> AutoUpdateStatus {
    AutoUpdateStatus {
        supported: false,
        enabled: false,
        downloading: false,
        ready: None,
        routing_in_use,
    }
}

pub fn discard_pending(_app: &AppHandle) {}

pub fn is_installing() -> bool {
    false
}

pub fn spawn_background_loop(_app: AppHandle) {}
