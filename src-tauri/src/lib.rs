//! Tauri 진입점과 커맨드. 로직은 `cheongso-core`에 두고 여기서는 호출만 한다.
//!
//! 폴더·파일 선택 대화상자와 탐색기 열기는 이 계층에서 수행한다.
//! WebView에는 파일 시스템이나 대화상자 권한을 주지 않는다. (FR-0001-06)

use std::path::PathBuf;
use std::sync::Mutex;

use cheongso_core::browse::{self, Listing};
use cheongso_core::guard::Policy;
use cheongso_core::library::stats_of;
use cheongso_core::model::{
    ClassifySettings, DedupeSettings, Directory, DirectoryEdit, DirectoryStats, DirectoryView,
    Preset, VersionSettings,
};
use cheongso_core::{CoreError, Library, preset};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// 앱 데이터를 열지 못했으면 그 오류를 보관해 모든 커맨드가 같은 오류를 돌려주게 한다.
struct AppState(Mutex<Result<Library, CoreError>>);

type CommandResult<T> = Result<T, CoreError>;

fn with_library<T>(
    state: &State<'_, AppState>,
    action: impl FnOnce(&mut Library) -> CommandResult<T>,
) -> CommandResult<T> {
    let mut guard = state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match guard.as_mut() {
        Ok(library) => action(library),
        Err(error) => Err(error.clone()),
    }
}

#[tauri::command]
fn core_version() -> &'static str {
    cheongso_core::version()
}

#[tauri::command]
fn directory_list(state: State<'_, AppState>) -> CommandResult<Vec<DirectoryView>> {
    with_library(&state, |library| Ok(library.directories()))
}

#[tauri::command]
fn directory_suggestions(state: State<'_, AppState>) -> CommandResult<Vec<PathBuf>> {
    with_library(&state, |library| Ok(library.suggestions()))
}

/// 폴더 선택 대화상자를 연다. 취소하면 `None`.
#[tauri::command]
async fn directory_pick(app: AppHandle) -> CommandResult<Option<PathBuf>> {
    Ok(app
        .dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|picked| picked.into_path().ok()))
}

#[tauri::command]
fn directory_add(
    state: State<'_, AppState>,
    path: PathBuf,
    allow_overlap: bool,
) -> CommandResult<Directory> {
    with_library(&state, |library| {
        library.add_directory(&path, allow_overlap)
    })
}

#[tauri::command]
fn directory_update(
    state: State<'_, AppState>,
    id: String,
    edit: DirectoryEdit,
) -> CommandResult<Directory> {
    with_library(&state, |library| library.update_directory(&id, edit))
}

#[tauri::command]
fn directory_remove(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    with_library(&state, |library| library.remove_directory(&id))
}

/// 파일 수와 용량을 센다. 오래 걸릴 수 있어 잠금을 풀고 별도 스레드에서 수행한다.
#[tauri::command]
async fn directory_stats(state: State<'_, AppState>, id: String) -> CommandResult<DirectoryStats> {
    let directory = with_library(&state, |library| library.directory(&id).cloned())?;
    tauri::async_runtime::spawn_blocking(move || {
        stats_of(&directory.path, directory.include_subdirs)
    })
    .await
    .map_err(|e| CoreError::DirectoryUnavailable {
        detail: e.to_string(),
    })?
}

/// 등록된 디렉터리 안의 폴더 하나를 읽는다. 위치는 디렉터리 기준 경로 조각으로 받는다.
#[tauri::command]
async fn browse_list(
    state: State<'_, AppState>,
    id: String,
    location: Vec<String>,
) -> CommandResult<Listing> {
    let (root, categories) = with_library(&state, |library| library.browse_context(&id))?;
    tauri::async_runtime::spawn_blocking(move || browse::list(&root, &location, &categories))
        .await
        .map_err(|e| CoreError::DirectoryUnavailable {
            detail: e.to_string(),
        })?
}

/// 등록된 디렉터리 안의 항목을 OS 기본 프로그램으로 연다.
#[tauri::command]
fn browse_open(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    location: Vec<String>,
) -> CommandResult<()> {
    let (root, _) = with_library(&state, |library| library.browse_context(&id))?;
    let path = browse::resolve(&root, &location)?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| CoreError::DirectoryUnavailable {
            detail: e.to_string(),
        })
}

/// 등록된 디렉터리 안의 항목을 OS 파일 탐색기에서 선택해 보여준다.
#[tauri::command]
fn browse_reveal(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    location: Vec<String>,
) -> CommandResult<()> {
    let (root, _) = with_library(&state, |library| library.browse_context(&id))?;
    let path = browse::resolve(&root, &location)?;
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|e| CoreError::DirectoryUnavailable {
            detail: e.to_string(),
        })
}

/// 등록된 디렉터리를 OS 파일 탐색기에서 연다. 임의 경로는 받지 않는다.
#[tauri::command]
fn directory_reveal(app: AppHandle, state: State<'_, AppState>, id: String) -> CommandResult<()> {
    let directory = with_library(&state, |library| library.directory(&id).cloned())?;
    app.opener()
        .open_path(directory.path.to_string_lossy(), None::<&str>)
        .map_err(|e| CoreError::DirectoryUnavailable {
            detail: e.to_string(),
        })
}

#[tauri::command]
fn preset_list(state: State<'_, AppState>) -> CommandResult<Vec<Preset>> {
    with_library(&state, |library| Ok(library.presets()))
}

/// 작업을 새로 켤 때 쓰는 기본 설정.
#[derive(serde::Serialize)]
struct PresetDefaults {
    dedupe: DedupeSettings,
    versions: VersionSettings,
    classify: ClassifySettings,
    variables: [&'static str; 5],
}

#[tauri::command]
fn preset_defaults() -> PresetDefaults {
    PresetDefaults {
        dedupe: preset::default_dedupe(),
        versions: preset::default_versions(),
        classify: preset::default_classify(),
        variables: preset::VARIABLES,
    }
}

#[tauri::command]
fn preset_save(state: State<'_, AppState>, preset: Preset) -> CommandResult<Preset> {
    with_library(&state, |library| library.save_preset(preset))
}

#[tauri::command]
fn preset_duplicate(state: State<'_, AppState>, id: String, name: String) -> CommandResult<Preset> {
    with_library(&state, |library| library.duplicate_preset(&id, &name))
}

/// 프리셋을 삭제하고 연결이 끊긴 디렉터리 ID를 돌려준다.
#[tauri::command]
fn preset_delete(state: State<'_, AppState>, id: String) -> CommandResult<Vec<String>> {
    with_library(&state, |library| library.delete_preset(&id))
}

/// 저장 대화상자로 위치를 고르게 한 뒤 프리셋을 내보낸다. 취소하면 `false`.
#[tauri::command]
async fn preset_export(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    file_name: String,
) -> CommandResult<bool> {
    let picked = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .set_file_name(file_name)
        .blocking_save_file()
        .and_then(|picked| picked.into_path().ok());
    let Some(destination) = picked else {
        return Ok(false);
    };
    with_library(&state, |library| library.export_preset(&id, &destination))?;
    Ok(true)
}

/// 파일 선택 대화상자로 프리셋 파일을 골라 가져온다. 취소하면 `None`.
#[tauri::command]
async fn preset_import(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Option<Preset>> {
    let picked = app
        .dialog()
        .file()
        .add_filter("JSON", &["json"])
        .blocking_pick_file()
        .and_then(|picked| picked.into_path().ok());
    let Some(source) = picked else {
        return Ok(None);
    };
    with_library(&state, |library| library.import_preset(&source)).map(Some)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let library = app
                .path()
                .app_data_dir()
                .map_err(|e| CoreError::Storage {
                    detail: e.to_string(),
                })
                .and_then(|dir| Library::open(dir, Policy::for_current_os()));
            app.manage(AppState(Mutex::new(library)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            core_version,
            directory_list,
            directory_suggestions,
            directory_pick,
            directory_add,
            directory_update,
            directory_remove,
            directory_stats,
            directory_reveal,
            browse_list,
            browse_open,
            browse_reveal,
            preset_list,
            preset_defaults,
            preset_save,
            preset_duplicate,
            preset_delete,
            preset_export,
            preset_import,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
