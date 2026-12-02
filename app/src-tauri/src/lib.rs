//! Thin Tauri layer. Every command forwards to `engine::Session`, which holds
//! the logic and is tested without a window. Nothing here makes decisions.

use engine::{App, CmdError, CmdResult, ExportProgress, ExtractResult, FileSecretStore, ImportReport, OpenInfo, Overview, ScannerStatus, Session};
use extract::{Event, GeminiTransport};
use std::sync::Arc;
use tauri::ipc::Channel;
use tauri::{Manager, State, WindowEvent};

struct AppState {
    session: Arc<Session>,
    transport: GeminiTransport,
}

type S<'a> = State<'a, AppState>;

/// Runs blocking work (scanner, Excel, disk) off the UI thread.
async fn blocking<T, F>(state: &S<'_>, f: F) -> CmdResult<T>
where
    T: Send + 'static,
    F: FnOnce(Arc<Session>) -> CmdResult<T> + Send + 'static,
{
    let s = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || f(s))
        .await
        .map_err(|e| CmdError::new(format!("Internal error: {e}")))?
}

#[tauri::command]
async fn overview(state: S<'_>) -> CmdResult<Overview> { blocking(&state, |s| s.overview()).await }
#[tauri::command]
async fn scanner_refresh(state: S<'_>) -> CmdResult<ScannerStatus> {
    let s = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || s.scanner_status()).await.map_err(|e| CmdError::new(e.to_string()))
}
#[tauri::command]
async fn create_book(state: S<'_>, name: String) -> CmdResult<()> { blocking(&state, move |s| s.create_book(&name)).await }
#[tauri::command]
async fn rename_book(state: S<'_>, old_name: String, new_name: String) -> CmdResult<()> { blocking(&state, move |s| s.rename_book(&old_name, &new_name)).await }
#[tauri::command]
async fn open_book(state: S<'_>, name: String) -> CmdResult<OpenInfo> { blocking(&state, move |s| s.open_book(&name)).await }
#[tauri::command]
async fn close_book(state: S<'_>) -> CmdResult<()> { blocking(&state, |s| s.close_book()).await }
#[tauri::command]
async fn pages(state: S<'_>, sort: store::PageSort) -> CmdResult<Vec<domain::Page>> { blocking(&state, move |s| s.pages(sort)).await }
#[tauri::command]
async fn groups(state: S<'_>) -> CmdResult<Vec<store::PartGroup>> { blocking(&state, |s| s.groups()).await }
#[tauri::command]
async fn page_image(state: S<'_>, id: i64) -> CmdResult<String> { blocking(&state, move |s| s.page_image(id)).await }
#[tauri::command]
async fn plan_name(state: S<'_>, part_no: String) -> CmdResult<String> { blocking(&state, move |s| s.plan_name(&part_no)).await }
#[tauri::command]
async fn suggest(state: S<'_>, query: String) -> CmdResult<Vec<domain::Suggestion>> { blocking(&state, move |s| s.suggest(&query)).await }
#[tauri::command]
async fn scan_preview(state: S<'_>) -> CmdResult<String> { blocking(&state, |s| s.scan_preview()).await }
#[tauri::command]
async fn discard_scan(state: S<'_>) -> CmdResult<()> { state.session.discard_scan(); Ok(()) }
#[tauri::command]
async fn save_scan(state: S<'_>, page_no: String, part_no: String) -> CmdResult<domain::Page> { blocking(&state, move |s| s.save_scan(&page_no, &part_no)).await }
#[tauri::command]
async fn get_page(state: S<'_>, id: i64) -> CmdResult<domain::Page> { blocking(&state, move |s| s.get_page(id)).await }
#[tauri::command]
async fn transactions(state: S<'_>, id: i64) -> CmdResult<Vec<domain::Tx>> { blocking(&state, move |s| s.transactions(id)).await }
#[tauri::command]
async fn save_rows(state: S<'_>, id: i64, rows: Vec<domain::TxInput>) -> CmdResult<Vec<domain::Tx>> { blocking(&state, move |s| s.save_rows(id, &rows)).await }
#[tauri::command]
async fn mark_empty(state: S<'_>, id: i64, empty: bool) -> CmdResult<domain::Page> { blocking(&state, move |s| s.mark_empty(id, empty)).await }
#[tauri::command]
async fn mark_verified(state: S<'_>, id: i64) -> CmdResult<domain::Page> { blocking(&state, move |s| s.mark_verified(id)).await }
#[tauri::command]
async fn mark_unverified(state: S<'_>, id: i64) -> CmdResult<domain::Page> { blocking(&state, move |s| s.mark_unverified(id)).await }
#[tauri::command]
async fn next_unverified(state: S<'_>, after_id: Option<i64>, sort: store::PageSort) -> CmdResult<Option<domain::Page>> { blocking(&state, move |s| s.next_unverified(after_id, sort)).await }
#[tauri::command]
async fn update_tags(state: S<'_>, id: i64, page_no: String, part_no: String) -> CmdResult<domain::Page> { blocking(&state, move |s| s.update_tags(id, &page_no, &part_no)).await }
#[tauri::command]
async fn rescan_page(state: S<'_>, id: i64) -> CmdResult<domain::Page> { blocking(&state, move |s| s.rescan_page(id)).await }

#[tauri::command]
async fn extract_page(state: S<'_>, id: i64, on_event: Channel<Event>) -> CmdResult<ExtractResult> {
    let emit = move |e: Event| { let _ = on_event.send(e); };
    state.session.extract_page(id, &state.transport, &emit).await
}
#[tauri::command]
async fn extract_try_now(state: S<'_>) -> CmdResult<()> { state.session.extract_try_now(); Ok(()) }
#[tauri::command]
async fn extract_cancel(state: S<'_>) -> CmdResult<()> { state.session.extract_cancel(); Ok(()) }
#[tauri::command]
async fn recent_log(state: S<'_>, page_id: i64) -> CmdResult<Vec<store::LogRow>> { blocking(&state, move |s| s.recent_log(page_id)).await }

#[tauri::command]
async fn unlock(state: S<'_>, password: String) -> CmdResult<()> { blocking(&state, move |s| Ok(s.app.unlock(&password)?)).await }
#[tauri::command]
async fn lock(state: S<'_>) -> CmdResult<()> { state.session.app.lock(); Ok(()) }
#[tauri::command]
async fn unlock_state(state: S<'_>) -> CmdResult<bool> { Ok(state.session.app.is_unlocked()) }
#[tauri::command]
async fn get_settings(state: S<'_>) -> CmdResult<domain::Settings> { blocking(&state, |s| s.settings()).await }
#[tauri::command]
async fn save_settings(state: S<'_>, settings: domain::Settings) -> CmdResult<()> { blocking(&state, move |s| Ok(s.app.save_settings(&settings)?)).await }
#[tauri::command]
async fn keys(state: S<'_>) -> CmdResult<Vec<engine::KeyView>> { blocking(&state, |s| Ok(s.app.keys()?)).await }
#[tauri::command]
async fn add_key(state: S<'_>, label: String, secret: String) -> CmdResult<i64> { blocking(&state, move |s| Ok(s.app.add_key(&label, &secret)?)).await }
#[tauri::command]
async fn update_key(state: S<'_>, number: i64, label: String, secret: Option<String>) -> CmdResult<()> { blocking(&state, move |s| Ok(s.app.update_key(number, &label, secret.as_deref())?)).await }
#[tauri::command]
async fn delete_key(state: S<'_>, number: i64) -> CmdResult<()> { blocking(&state, move |s| Ok(s.app.delete_key(number)?)).await }

#[derive(serde::Serialize)]
struct InstructionView { version: Option<i64>, text: String }

#[tauri::command]
async fn instruction(state: S<'_>) -> CmdResult<InstructionView> {
    blocking(&state, |s| { let (version, text) = s.app.active_instruction()?; Ok(InstructionView { version, text }) }).await
}
#[tauri::command]
async fn save_instruction(state: S<'_>, text: String) -> CmdResult<i64> { blocking(&state, move |s| Ok(s.app.save_instruction(&text)?)).await }
#[tauri::command]
async fn reset_instruction(state: S<'_>) -> CmdResult<i64> { blocking(&state, |s| Ok(s.app.reset_instruction()?)).await }
#[tauri::command]
async fn equipment_count(state: S<'_>) -> CmdResult<usize> { blocking(&state, |s| Ok(s.app.equipment_numbers()?.len())).await }
#[tauri::command]
async fn equipment_preview(state: S<'_>, path: String, sheet: Option<String>) -> CmdResult<xlsx_preview::SheetPreview> {
    blocking(&state, move |s| s.equipment_preview(&path, sheet.as_deref())).await
}
#[tauri::command]
async fn equipment_import(state: S<'_>, path: String, sheet: Option<String>, number_col: usize, keep_cols: Vec<usize>) -> CmdResult<ImportReport> {
    blocking(&state, move |s| s.equipment_import(&path, sheet.as_deref(), number_col, &keep_cols)).await
}
#[tauri::command]
async fn export_all(state: S<'_>, path: String, on_progress: Channel<ExportProgress>) -> CmdResult<()> {
    blocking(&state, move |s| s.export_all(&path, &|p| { let _ = on_progress.send(p); })).await
}

mod xlsx_preview {
    pub use engine::SheetPreview;
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            #[cfg(windows)]
            let secrets: Box<dyn engine::SecretStore> = Box::new(engine::WindowsSecretStore);
            #[cfg(not(windows))]
            let secrets: Box<dyn engine::SecretStore> = Box::new(FileSecretStore::new(data_dir.join("secrets.json")));
            let app_core = App::open(&data_dir, secrets).map_err(|e| e.to_string())?;
            // REGSCAN_DEMO_IMAGES=<folder> serves that folder's images instead of a real scanner.
            let scanner: Arc<dyn scan::Scanner> = match std::env::var("REGSCAN_DEMO_IMAGES") {
                Ok(dir) => Arc::new(scan::MockScanner::from_folder(std::path::Path::new(&dir)).map_err(|e| e.to_string())?),
                Err(_) => Arc::new(scan::WiaScanner::new()),
            };
            app.manage(AppState { session: Arc::new(Session::new(app_core, scanner)), transport: GeminiTransport::new() });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.try_state::<AppState>() {
                    let _ = state.session.close_book();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            overview, scanner_refresh, create_book, rename_book, open_book, close_book, pages, groups, page_image, plan_name, suggest,
            scan_preview, discard_scan, save_scan, get_page, transactions, save_rows, mark_empty, mark_verified, mark_unverified,
            next_unverified, update_tags, rescan_page, extract_page, extract_try_now, extract_cancel, recent_log, unlock, lock,
            unlock_state, get_settings, save_settings, keys, add_key, update_key, delete_key, instruction, save_instruction,
            reset_instruction, equipment_count, equipment_preview, equipment_import, export_all
        ])
        .run(tauri::generate_context!())
        .expect("error while running the application");
}
