mod analyzer;
mod beatmap;
mod monitor;
mod official;
mod replay;
mod store;

use analyzer::{analyze, AnalysisReport};
use beatmap::BeatmapInfo;
use replay::ReplayInfo;
use store::{HistoryItem, OfficialDashboard, PerformanceDashboard, SessionDashboard, SessionStore};
use tauri::{Manager, State};

struct AppState {
    store: SessionStore,
}

#[tauri::command]
fn inspect_replay(path: String) -> Result<ReplayInfo, String> {
    replay::parse_replay(&path)
        .map(|replay| replay.info)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn inspect_beatmap(path: String) -> Result<BeatmapInfo, String> {
    beatmap::parse_beatmap(&path)
        .map(|beatmap| beatmap.info)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn analyze_replay(replay_path: String, beatmap_path: String) -> Result<AnalysisReport, String> {
    let replay = replay::parse_replay(&replay_path).map_err(|error| error.to_string())?;
    let beatmap = beatmap::parse_beatmap(&beatmap_path).map_err(|error| error.to_string())?;
    analyze(replay, beatmap).map_err(|error| error.to_string())
}

#[tauri::command]
fn get_session_dashboard(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<SessionDashboard, String> {
    state
        .store
        .dashboard(limit.unwrap_or(120))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn get_session_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<HistoryItem>, String> {
    state
        .store
        .history(limit.unwrap_or(200))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn get_session_report(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<AnalysisReport>, String> {
    state.store.report(&id).map_err(|error| error.to_string())
}

#[tauri::command]
fn get_performance_dashboard(
    state: State<'_, AppState>,
    range_days: Option<usize>,
    beatmap_hash: Option<String>,
) -> Result<PerformanceDashboard, String> {
    state
        .store
        .performance(range_days.unwrap_or(30), beatmap_hash)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn rescan_library(app: tauri::AppHandle, state: State<'_, AppState>) -> bool {
    monitor::request_rescan(app, state.store.clone())
}

#[tauri::command]
fn get_official_status(state: State<'_, AppState>) -> Result<official::OfficialStatus, String> {
    official::status(&state.store)
}

#[tauri::command]
fn configure_official_api(
    state: State<'_, AppState>,
    client_id: i64,
    client_secret: String,
    user_id: i64,
) -> Result<official::OfficialStatus, String> {
    official::configure(&state.store, client_id, &client_secret, user_id)
}

#[tauri::command]
async fn sync_official_scores(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<official::OfficialSyncResult, String> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || official::sync(&store, limit.unwrap_or(20)))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
fn get_official_dashboard(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<OfficialDashboard, String> {
    state
        .store
        .official_dashboard(limit.unwrap_or(200))
        .map_err(|error| error.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let database_path = app.path().app_data_dir()?.join("session-lens.sqlite3");
            let lazer_root = store::default_lazer_files_root()?;
            let store = SessionStore::new(database_path, lazer_root)?;
            app.manage(AppState {
                store: store.clone(),
            });
            monitor::start(app.handle().clone(), store);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            inspect_replay,
            inspect_beatmap,
            analyze_replay,
            get_session_dashboard,
            get_session_history,
            get_session_report,
            get_performance_dashboard,
            get_official_status,
            configure_official_api,
            sync_official_scores,
            get_official_dashboard,
            rescan_library
        ])
        .run(tauri::generate_context!())
        .expect("failed to run osu! Session Lens");
}
