//! Tauri 진입점과 커맨드. 로직은 `cheongso-core`에 두고 여기서는 호출만 한다.
//!
//! 폴더·파일 선택 대화상자와 탐색기 열기는 이 계층에서 수행한다.
//! WebView에는 파일 시스템이나 대화상자 권한을 주지 않는다. (FR-0001-06)

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cheongso_core::browse::{self, Listing};
use cheongso_core::execute::{self, RunReport, SystemTrash};
use cheongso_core::guard::Policy;
use cheongso_core::history::{History, JournalEntry, Run, UndoReport};
use cheongso_core::job::{Job, Progress};
use cheongso_core::library::stats_of;
use cheongso_core::model::{
    ClassifySettings, DedupeSettings, Directory, DirectoryEdit, DirectoryStats, DirectoryView,
    Preset, VersionSettings,
};
use cheongso_core::plan::{self, Plan, PlanEdit, Target};
use cheongso_core::settings::{Retention, Settings};
use cheongso_core::{CoreError, HashCache, Language, Library, preset};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

struct AppState {
    /// 앱 데이터를 열지 못했으면 그 오류를 보관해 모든 커맨드가 같은 오류를 돌려주게 한다.
    library: Mutex<Result<Library, CoreError>>,
    data_dir: Result<PathBuf, CoreError>,
    /// 미리보기 중인 계획. 계획의 원본은 여기에만 있고 UI는 ID와 편집만 보낸다.
    plans: Mutex<HashMap<String, Plan>>,
    jobs: Jobs,
}

impl AppState {
    fn history(&self) -> CommandResult<History> {
        let data_dir = self.data_dir.clone()?;
        // 설정을 읽지 못하면 이력을 지우지 않는다. 기본값으로 정리하면 사용자가 늘려 둔 이력이 사라진다.
        let retention = Settings::load(&data_dir)
            .map(|settings| settings.history_retention)
            .unwrap_or(Retention::KEEP_ALL);
        Ok(History::new(data_dir.join("history")).with_retention(retention))
    }

    /// 저장된 언어. 설정을 읽지 못하면 영어다. (NFR-0008-03)
    fn language(&self) -> Language {
        self.data_dir
            .as_ref()
            .ok()
            .and_then(|data_dir| Settings::load(data_dir).ok())
            .map(|settings| settings.language)
            .unwrap_or_default()
    }

    fn plans(&self) -> std::sync::MutexGuard<'_, HashMap<String, Plan>> {
        self.plans
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 스캔·실행·되돌리기는 한 번에 하나만 돌린다. (NFR-0006-02)
#[derive(Default)]
struct Jobs {
    running: AtomicBool,
    /// 실행 중인 것이 파일을 정리하는 작업이 아니다. 끝낼 때 확인을 받지 않는다.
    housekeeping: AtomicBool,
    cancel: Mutex<Arc<AtomicBool>>,
    /// 종료 확인을 묻는 중이거나, 끝내기로 하고 작업이 멈추기를 기다리는 중이다.
    quitting: AtomicBool,
}

/// 작업이 끝나면(오류로 끝나도) 실행 중 표시를 푼다.
struct JobGuard<'a>(&'a Jobs);

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        self.0.housekeeping.store(false, Ordering::SeqCst);
        self.0.running.store(false, Ordering::SeqCst);
    }
}

impl Jobs {
    fn start(&self, on_progress: Channel<Progress>) -> CommandResult<(JobGuard<'_>, Job)> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(CoreError::Busy);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.cancel.lock().unwrap_or_else(|e| e.into_inner()) = cancelled.clone();
        let job = Job::new(
            cancelled,
            Box::new(move |progress| {
                let _ = on_progress.send(progress);
            }),
        );
        Ok((JobGuard(self), job))
    }

    /// 진행 상황을 알리지 않는 짧은 작업이 다른 작업과 겹치지 않게 한다.
    fn hold(&self) -> CommandResult<JobGuard<'_>> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(CoreError::Busy);
        }
        self.housekeeping.store(true, Ordering::SeqCst);
        Ok(JobGuard(self))
    }

    /// 끝내기 전에 확인을 받아야 하는 작업이 진행 중인가.
    fn busy(&self) -> bool {
        self.running.load(Ordering::SeqCst) && !self.housekeeping.load(Ordering::SeqCst)
    }

    fn cancel(&self) {
        self.cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .store(true, Ordering::Relaxed);
    }
}

type CommandResult<T> = Result<T, CoreError>;

fn with_library<T>(
    state: &AppState,
    action: impl FnOnce(&mut Library) -> CommandResult<T>,
) -> CommandResult<T> {
    let mut guard = state
        .library
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match guard.as_mut() {
        Ok(library) => action(library),
        Err(error) => Err(error.clone()),
    }
}

/// 오래 걸리는 작업을 별도 스레드에서 돌려 UI가 멈추지 않게 한다. (NFR-0000-01)
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| CoreError::Storage {
            detail: e.to_string(),
        })?
}

#[tauri::command]
fn core_version() -> &'static str {
    cheongso_core::version()
}

#[tauri::command]
fn directory_list(state: State<'_, AppState>) -> CommandResult<Vec<DirectoryView>> {
    let mut directories = with_library(&state, |library| Ok(library.directories()))?;
    // 이력을 읽지 못해도 리스트는 보여준다.
    if let Ok(mut last_runs) = state.history().and_then(|history| history.last_runs()) {
        for view in &mut directories {
            view.last_run = last_runs.remove(&view.directory.id);
        }
    }
    Ok(directories)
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

/// 미리보기에 나온 파일의 실제 경로. 등록된 디렉터리 밖의 경로는 받지 않는다.
fn registered_file(state: &AppState, path: &Path) -> CommandResult<PathBuf> {
    let roots: Vec<PathBuf> = with_library(state, |library| {
        Ok(library
            .directories()
            .into_iter()
            .map(|view| view.directory.path)
            .collect())
    })?;
    browse::locate(roots.iter().map(PathBuf::as_path), path)
}

/// 미리보기의 파일을 OS 기본 프로그램으로 연다. (FR-0004-23)
#[tauri::command]
fn file_open(app: AppHandle, state: State<'_, AppState>, path: PathBuf) -> CommandResult<()> {
    let path = registered_file(&state, &path)?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| CoreError::DirectoryUnavailable {
            detail: e.to_string(),
        })
}

/// 미리보기의 파일을 OS 파일 탐색기에서 선택해 보여준다. (FR-0004-23)
#[tauri::command]
fn file_reveal(app: AppHandle, state: State<'_, AppState>, path: PathBuf) -> CommandResult<()> {
    let path = registered_file(&state, &path)?;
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

/// 디렉터리들을 스캔해 변경 계획을 만든다. 파일을 변경하지 않는다.
#[tauri::command]
async fn plan_create(
    app: AppHandle,
    ids: Vec<String>,
    on_progress: Channel<Progress>,
) -> CommandResult<Plan> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (_guard, job) = state.jobs.start(on_progress)?;
        let targets = with_library(&state, |library| library.targets(&ids))?;
        let cache = HashCache::load(state.data_dir.clone()?.join("hash-cache.json"));
        let plan = plan::create(&targets, &cache, &job)?;
        // 미리보기는 한 번에 하나다. 이전 계획은 버린다.
        let mut plans = state.plans();
        plans.clear();
        plans.insert(plan.id.clone(), plan.clone());
        Ok(plan)
    })
    .await
}

/// 저장하지 않은 프리셋으로 디렉터리 하나를 살펴본 결과를 돌려준다. (FR-0002-27)
/// 계획을 보관하지 않으므로 이 결과는 고치거나 실행할 수 없다.
#[tauri::command]
async fn preset_preview(
    app: AppHandle,
    directory_id: String,
    preset: Preset,
    on_progress: Channel<Progress>,
) -> CommandResult<Plan> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (_guard, job) = state.jobs.start(on_progress)?;
        let target = with_library(&state, |library| {
            library.preview_target(&directory_id, preset)
        })?;
        let cache = HashCache::load(state.data_dir.clone()?.join("hash-cache.json"));
        plan::create(&[target], &cache, &job)
    })
    .await
}

/// 미리보기에서의 편집을 계획에 반영하고 바뀐 계획을 돌려준다.
/// 편집에 따라 뒤 작업을 다시 계산하므로 UI 스레드 밖에서 돌린다.
#[tauri::command]
async fn plan_update(app: AppHandle, plan_id: String, edit: PlanEdit) -> CommandResult<Plan> {
    blocking(move || {
        let state = app.state::<AppState>();
        let mut plans = state.plans();
        let plan = plans.get_mut(&plan_id).ok_or(CoreError::PlanNotFound)?;
        plan.apply(edit)?;
        Ok(plan.clone())
    })
    .await
}

/// 계획의 디렉터리들 사이에서 중복을 찾아 계획에 더한다. 파일을 변경하지 않는다.
#[tauri::command]
async fn plan_cross(
    app: AppHandle,
    plan_id: String,
    on_progress: Channel<Progress>,
) -> CommandResult<Plan> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (_guard, job) = state.jobs.start(on_progress)?;
        // 내용을 비교하는 동안 다른 커맨드가 막히지 않도록 계획을 꺼내서 작업한다.
        let cache = HashCache::load(state.data_dir.clone()?.join("hash-cache.json"));
        let mut plan = state
            .plans()
            .remove(&plan_id)
            .ok_or(CoreError::PlanNotFound)?;
        let found = plan.find_cross(&cache, &job);
        // 취소하거나 실패해도 미리보기는 그대로 이어 간다.
        state.plans().insert(plan_id, plan.clone());
        found.map(|()| plan)
    })
    .await
}

/// 미리보기의 디렉터리 하나를 다른 프리셋으로 다시 살펴본다. 디렉터리에 연결된 프리셋은
/// 바꾸지 않는다. (FR-0006-05)
#[tauri::command]
async fn plan_preset(
    app: AppHandle,
    plan_id: String,
    directory_id: String,
    preset_id: String,
    on_progress: Channel<Progress>,
) -> CommandResult<Plan> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (_guard, job) = state.jobs.start(on_progress)?;
        // 계획을 만든 뒤에 언어를 바꿨어도 계획의 언어로 프리셋을 찾는다. (FR-0008-14)
        let language = state
            .plans()
            .get(&plan_id)
            .ok_or(CoreError::PlanNotFound)?
            .language;
        let target = with_library(&state, |library| {
            Ok(Target {
                directory: library.directory(&directory_id)?.clone(),
                preset: Some(library.preset_in(&preset_id, language)?),
                language,
            })
        })?;
        let cache = HashCache::load(state.data_dir.clone()?.join("hash-cache.json"));
        // 다시 살펴보는 동안 다른 커맨드가 막히지 않도록 계획을 꺼내서 작업한다.
        let mut plan = state
            .plans()
            .remove(&plan_id)
            .ok_or(CoreError::PlanNotFound)?;
        let swapped = plan.swap_preset(&target, &cache, &job);
        // 취소하거나 실패해도 미리보기는 그대로 이어 간다.
        state.plans().insert(plan_id, plan.clone());
        swapped.map(|()| plan)
    })
    .await
}

#[tauri::command]
fn plan_discard(state: State<'_, AppState>, plan_id: String) {
    state.plans().remove(&plan_id);
}

/// 계획을 실행한다. 계획은 한 번만 실행할 수 있다.
#[tauri::command]
async fn plan_execute(
    app: AppHandle,
    plan_id: String,
    on_progress: Channel<Progress>,
) -> CommandResult<RunReport> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (_guard, job) = state.jobs.start(on_progress)?;
        let history = state.history()?;
        let plan = state
            .plans()
            .remove(&plan_id)
            .ok_or(CoreError::PlanNotFound)?;
        let _awake = KeepAwake::start();
        let outcome = execute::run(&plan, &history, &SystemTrash, &job);
        let texts = Texts::of(state.language());
        let (title, body) = match &outcome {
            Ok(report) => finish_notice(report, texts),
            // 도중에 멈춘 실행도 알린다. 기다리던 사용자가 돌아와서 확인해야 한다.
            Err(_) => (texts.failed_title, texts.failed_body.to_string()),
        };
        notify_unwatched(&app, title, body);
        outcome
    })
    .await
}

/// 창을 보고 있지 않을 때 실행이 끝났음을 OS 알림으로 알린다. (FR-0006-27)
/// 알리지 못해도 실행 결과에는 영향이 없다.
fn notify_unwatched(app: &AppHandle, title: &str, body: String) {
    let window = app.get_webview_window("main");
    let focused = window.as_ref().and_then(|w| w.is_focused().ok());
    let minimized = window.as_ref().and_then(|w| w.is_minimized().ok());
    let quitting = app.state::<AppState>().jobs.quitting.load(Ordering::SeqCst);
    if should_notify(focused, minimized, quitting) {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

/// 창이 앞에 있는지 알 수 없으면 알린다. 앱을 끝내는 중이면 사용자가 이미 알고 있으므로 알리지 않는다.
fn should_notify(focused: Option<bool>, minimized: Option<bool>, quitting: bool) -> bool {
    let watching = focused == Some(true) && minimized != Some(true);
    !quitting && !watching
}

/// 화면 밖으로 나가는 글자: OS 알림과 종료 확인 창. 고른 언어를 따른다. (FR-0008-05)
/// 알림은 결과 화면의 제목·요약 줄과 같은 문구다.
/// (`src/i18n`의 `finished`, `stopped`, `resultSummary`, `reclaimed`)
#[derive(Clone, Copy)]
struct Texts {
    app_name: &'static str,
    finished: &'static str,
    stopped: &'static str,
    failed_title: &'static str,
    failed_body: &'static str,
    summary: fn(&str, &str, &str) -> String,
    reclaimed: fn(&str) -> String,
    unprocessed: fn(u64, &str) -> String,
    quit_message: &'static str,
    quit_confirm: &'static str,
    quit_cancel: &'static str,
}

impl Texts {
    fn of(language: Language) -> Self {
        match language {
            Language::En => Self {
                app_name: "Cheongso",
                finished: "Cleanup finished",
                stopped: "Cleanup stopped",
                failed_title: "The cleanup could not finish",
                failed_body: "Open the app to check.",
                summary: |done, skipped, failed| {
                    format!("{done} done · {skipped} skipped · {failed} failed")
                },
                reclaimed: |size| format!(" · {size} freed"),
                unprocessed: |count, text| {
                    if count == 1 {
                        " · 1 directory not processed".to_string()
                    } else {
                        format!(" · {text} directories not processed")
                    }
                },
                quit_message: "A cleanup is in progress. If you quit now, it finishes the file it is working on and then stops. Changes already made stay in the history.",
                quit_confirm: "Stop and quit",
                quit_cancel: "Keep going",
            },
            Language::Ko => Self {
                app_name: "청소",
                finished: "정리 완료",
                stopped: "정리 중단됨",
                failed_title: "정리를 마치지 못했습니다",
                failed_body: "앱에서 확인하세요.",
                summary: |done, skipped, failed| {
                    format!("{done}건 정리 · {skipped}건 건너뜀 · {failed}건 실패")
                },
                reclaimed: |size| format!(" · {size} 확보"),
                unprocessed: |_, text| format!(" · 디렉터리 {text}개는 처리하지 못함"),
                quit_message: "정리가 진행 중입니다. 지금 끝내면 처리 중인 파일까지만 마치고 멈춥니다. 이미 한 변경은 이력에 남습니다.",
                quit_confirm: "멈추고 끝내기",
                quit_cancel: "계속 진행",
            },
        }
    }
}

fn finish_notice(report: &RunReport, texts: Texts) -> (&'static str, String) {
    let title = if report.run.cancelled {
        texts.stopped
    } else {
        texts.finished
    };
    let (mut done, mut skipped, mut failed, mut reclaimed) = (0, 0, 0, 0);
    for directory in &report.run.directories {
        done += directory.summary.done;
        skipped += directory.summary.skipped;
        failed += directory.summary.failed;
        reclaimed += directory.summary.reclaimed_bytes;
    }
    let mut body = (texts.summary)(&count(done), &count(skipped), &count(failed));
    if reclaimed > 0 {
        body.push_str(&(texts.reclaimed)(&bytes(reclaimed)));
    }
    if !report.skipped.is_empty() {
        let skipped = report.skipped.len() as u64;
        body.push_str(&(texts.unprocessed)(skipped, &count(skipped)));
    }
    (title, body)
}

/// "12,345". UI의 `formatCount`와 같다.
fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// "1.5MB". UI의 `formatBytes`와 같다.
fn bytes(value: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = value as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    // 딱 절반인 값은 올린다. JS의 `toFixed`와 맞춘다.
    if unit == 0 || size >= 100.0 {
        format!("{:.0}{}", size.round(), UNITS[unit])
    } else {
        format!("{:.1}{}", (size * 10.0).round() / 10.0, UNITS[unit])
    }
}

/// 실행하는 동안 시스템이 절전으로 들어가지 않게 한다. (NFR-0006-04)
/// 막지 못해도 실행은 그대로 진행한다.
struct KeepAwake {
    #[cfg(target_os = "macos")]
    caffeinate: Option<std::process::Child>,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    safe fn SetThreadExecutionState(flags: u32) -> u32;
}

#[cfg(windows)]
const ES_CONTINUOUS: u32 = 0x8000_0000;
#[cfg(windows)]
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

impl KeepAwake {
    /// 만든 스레드에서 버려야 한다. Windows의 절전 방지 상태는 스레드에 묶여 있다.
    fn start() -> Self {
        #[cfg(windows)]
        SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        Self {
            // `-w`로 이 프로세스가 끝나면 caffeinate도 끝나게 한다.
            #[cfg(target_os = "macos")]
            caffeinate: std::process::Command::new("/usr/bin/caffeinate")
                .args(["-i", "-w", &std::process::id().to_string()])
                .spawn()
                .ok(),
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        SetThreadExecutionState(ES_CONTINUOUS);
        #[cfg(target_os = "macos")]
        if let Some(mut child) = self.caffeinate.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// 실행 리포트를 사용자가 고른 위치에 저장한다. 취소하면 `false`. (FR-0006-25)
/// 확장자는 `file_name`의 것으로 정한다.
#[tauri::command]
async fn report_save(app: AppHandle, file_name: String, contents: String) -> CommandResult<bool> {
    let extension = match file_name.rsplit_once('.') {
        Some((_, "csv")) => "csv",
        _ => "txt",
    };
    let picked = app
        .dialog()
        .file()
        .add_filter(extension.to_uppercase(), &[extension])
        .set_file_name(file_name)
        .blocking_save_file()
        .and_then(|picked| picked.into_path().ok());
    let Some(destination) = picked else {
        return Ok(false);
    };
    std::fs::write(&destination, contents).map_err(|e| CoreError::Storage {
        detail: e.to_string(),
    })?;
    Ok(true)
}

/// 작업이 도는 중에 앱을 끝내려 하면 확인을 받는다. (NFR-0006-03)
/// 끝내기로 하면 처리 중인 파일 하나를 마치게 한 뒤 앱을 끝낸다.
fn confirm_quit(app: &AppHandle) {
    // 확인을 이미 묻고 있거나 멈추기를 기다리는 중이면 다시 묻지 않는다.
    if app
        .state::<AppState>()
        .jobs
        .quitting
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let handle = app.clone();
    let texts = Texts::of(app.state::<AppState>().language());
    let mut dialog = app
        .dialog()
        .message(texts.quit_message)
        .title(texts.app_name)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            texts.quit_confirm.into(),
            texts.quit_cancel.into(),
        ));
    // 앱 창에 붙여 띄운다. 따로 뜨면 창 뒤에 가려지고, 앱이 먼저 끝나도 화면에 남는다.
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.parent(&window);
    }
    dialog.show(move |confirmed| {
        if !confirmed {
            let jobs = &handle.state::<AppState>().jobs;
            jobs.quitting.store(false, Ordering::SeqCst);
            return;
        }
        std::thread::spawn(move || {
            let jobs = &handle.state::<AppState>().jobs;
            jobs.cancel();
            // 처리 중인 파일을 마칠 때까지 기다린다. 도중에 끝내면 반쯤 복사된 파일이 남는다.
            while jobs.running.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            handle.exit(0);
        });
    });
}

/// macOS 앱 메뉴의 "Quit" 항목을 앱이 직접 처리하는 항목으로 바꾼다.
/// 기본 항목은 앱에 묻지 않고 바로 끝내서, 작업 중에도 확인 없이 꺼진다. (NFR-0006-03)
#[cfg(target_os = "macos")]
fn install_quit_item(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, MenuItemKind};

    let menu = Menu::default(app)?;
    // 첫 하위 메뉴가 앱 메뉴이고, 그 마지막 항목이 기본 "Quit"이다.
    if let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.into_iter().next() {
        if let Some(MenuItemKind::Predefined(quit)) = app_menu.items()?.last() {
            app_menu.remove(quit)?;
        }
        let label = format!("Quit {}", app.package_info().name);
        app_menu.append(&MenuItem::with_id(
            app,
            QUIT_MENU_ID,
            label,
            true,
            Some("Cmd+Q"),
        )?)?;
    }
    app.set_menu(menu)?;
    Ok(())
}

const QUIT_MENU_ID: &str = "quit";

/// 메뉴나 단축키로 앱을 끝낸다. 작업이 도는 중이면 먼저 확인을 받는다.
fn request_quit(app: &AppHandle) {
    if app.state::<AppState>().jobs.busy() {
        confirm_quit(app);
    } else {
        app.exit(0);
    }
}

/// 진행 중인 스캔·실행·되돌리기를 취소한다.
#[tauri::command]
fn job_cancel(state: State<'_, AppState>) {
    state.jobs.cancel();
}

#[tauri::command]
fn history_list(state: State<'_, AppState>) -> CommandResult<Vec<Run>> {
    state.history()?.runs()
}

#[tauri::command]
fn history_entries(state: State<'_, AppState>, run_id: String) -> CommandResult<Vec<JournalEntry>> {
    state.history()?.entries(&run_id)
}

/// 실행을 되돌린다. `directory_id`가 있으면 그 디렉터리의 변경만 되돌린다.
#[tauri::command]
async fn history_undo(
    app: AppHandle,
    run_id: String,
    directory_id: Option<String>,
    on_progress: Channel<Progress>,
) -> CommandResult<UndoReport> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (_guard, job) = state.jobs.start(on_progress)?;
        state
            .history()?
            .undo(&run_id, directory_id.as_deref(), &job)
    })
    .await
}

/// 작업을 새로 켤 때 쓰는 기본 설정.
#[derive(serde::Serialize)]
struct PresetDefaults {
    dedupe: DedupeSettings,
    versions: VersionSettings,
    classify: ClassifySettings,
    variables: [&'static str; 5],
}

/// 앱과 코어의 버전. (SCR-06)
#[tauri::command]
fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
fn settings_get(state: State<'_, AppState>) -> CommandResult<Settings> {
    Settings::load(&state.data_dir.clone()?)
}

/// 설정을 저장한다. 이력 보존 기간을 줄여도 바로 지우지 않고 다음 실행 때 정리한다.
/// 언어는 바로 적용한다. 이미 만든 계획은 만들 때의 언어를 그대로 쓴다. (FR-0008-03/14)
#[tauri::command]
fn settings_save(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> CommandResult<Settings> {
    settings.save(&state.data_dir.clone()?)?;
    apply_language(&app, settings.language);
    Ok(settings)
}

/// 코어가 만드는 이름과 창 제목을 고른 언어에 맞춘다. (FR-0008-07/12)
fn apply_language(app: &AppHandle, language: Language) {
    let state = app.state::<AppState>();
    if let Ok(library) = state
        .library
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_mut()
    {
        library.set_language(language);
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_title(Texts::of(language).app_name);
    }
}

/// 실행 이력을 모두 지운다. 지운 건수를 돌려준다. 정리 작업 중에는 지우지 않는다.
#[tauri::command]
async fn history_clear(app: AppHandle) -> CommandResult<usize> {
    blocking(move || {
        let state = app.state::<AppState>();
        let _running = state.jobs.hold()?;
        state.history()?.clear()
    })
    .await
}

/// 해시 캐시를 지운다. 정리 작업 중에는 지우지 않는다. (NFR-0004-05)
#[tauri::command]
async fn cache_clear(app: AppHandle) -> CommandResult<()> {
    blocking(move || {
        let state = app.state::<AppState>();
        let _running = state.jobs.hold()?;
        HashCache::clear(&state.data_dir.clone()?.join("hash-cache.json"))
    })
    .await
}

/// 앱 데이터 폴더를 OS 파일 탐색기에서 연다. (NFR-0000-05)
#[tauri::command]
fn data_reveal(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    let data_dir = state.data_dir.clone()?;
    std::fs::create_dir_all(&data_dir).map_err(|e| CoreError::Storage {
        detail: e.to_string(),
    })?;
    app.opener()
        .open_path(data_dir.to_string_lossy(), None::<&str>)
        .map_err(|e| CoreError::Storage {
            detail: e.to_string(),
        })
}

/// 새 프리셋에 미리 채울 값. 폴더와 범주 이름, 변수 표기는 지금 언어를 따른다. (FR-0008-08/09)
#[tauri::command]
fn preset_defaults(state: State<'_, AppState>) -> PresetDefaults {
    let language = state.language();
    PresetDefaults {
        dedupe: preset::default_dedupe(),
        versions: preset::default_versions(language),
        classify: preset::default_classify(language),
        variables: language.variables(),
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
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().map_err(|e| CoreError::Storage {
                detail: e.to_string(),
            });
            let library = data_dir
                .clone()
                .and_then(|dir| Library::open(dir, Policy::for_current_os()));
            app.manage(AppState {
                library: Mutex::new(library),
                data_dir,
                plans: Mutex::default(),
                jobs: Jobs::default(),
            });
            let language = app.state::<AppState>().language();
            apply_language(app.handle(), language);
            #[cfg(target_os = "macos")]
            install_quit_item(app.handle())?;
            Ok(())
        })
        .on_menu_event(|app, event| {
            if event.id() == QUIT_MENU_ID {
                request_quit(app);
            }
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<AppState>().jobs.busy()
            {
                api.prevent_close();
                confirm_quit(window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            core_version,
            app_version,
            settings_get,
            settings_save,
            history_clear,
            cache_clear,
            data_reveal,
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
            file_open,
            file_reveal,
            preset_list,
            preset_defaults,
            preset_save,
            preset_duplicate,
            preset_delete,
            preset_export,
            preset_import,
            plan_create,
            preset_preview,
            plan_update,
            plan_cross,
            plan_preset,
            plan_discard,
            plan_execute,
            report_save,
            job_cancel,
            history_list,
            history_entries,
            history_undo,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            // 창이 모두 닫혀 끝나는 경우. `code`가 있으면 앱이 스스로 끝내는 중이다.
            if let RunEvent::ExitRequested {
                api, code: None, ..
            } = event
                && app.state::<AppState>().jobs.busy()
            {
                api.prevent_exit();
                confirm_quit(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cheongso_core::execute::SkippedDirectory;
    use cheongso_core::history::{RunDirectory, RunSummary};
    use cheongso_core::plan::SkipDirectory;

    fn report(cancelled: bool, summaries: &[RunSummary], skipped: usize) -> RunReport {
        RunReport {
            run: Run {
                id: "r1".into(),
                started_ms: 0,
                finished_ms: Some(1),
                cancelled,
                directories: summaries
                    .iter()
                    .map(|summary| RunDirectory {
                        directory_id: "d".into(),
                        alias: "다운로드".into(),
                        path: PathBuf::from("/data/dl"),
                        summary: *summary,
                        tasks: Vec::new(),
                    })
                    .collect(),
                undoable: 0,
                trashed: 0,
                undone_ms: None,
            },
            problems: Vec::new(),
            skipped: (0..skipped)
                .map(|_| SkippedDirectory {
                    directory_id: "d9".into(),
                    alias: "외장".into(),
                    reason: SkipDirectory::Unavailable,
                })
                .collect(),
        }
    }

    fn summary(done: u64, skipped: u64, failed: u64, reclaimed_bytes: u64) -> RunSummary {
        RunSummary {
            done,
            skipped,
            failed,
            reclaimed_bytes,
        }
    }

    #[test]
    fn the_notice_adds_up_every_directory() {
        let report = report(
            false,
            &[
                summary(1200, 2, 0, 1024 * 1024),
                summary(34, 0, 1, 512 * 1024),
            ],
            1,
        );

        assert_eq!(
            finish_notice(&report, Texts::of(Language::Ko)),
            (
                "정리 완료",
                "1,234건 정리 · 2건 건너뜀 · 1건 실패 · 1.5MB 확보 · 디렉터리 1개는 처리하지 못함"
                    .to_string()
            )
        );
    }

    #[test]
    fn the_notice_follows_the_language() {
        let many = report(
            false,
            &[
                summary(1200, 2, 0, 1024 * 1024),
                summary(34, 0, 1, 512 * 1024),
            ],
            2,
        );
        assert_eq!(
            finish_notice(&many, Texts::of(Language::En)),
            (
                "Cleanup finished",
                "1,234 done · 2 skipped · 1 failed · 1.5MB freed · 2 directories not processed"
                    .to_string()
            )
        );

        let one = report(true, &[summary(3, 0, 0, 0)], 1);
        assert_eq!(
            finish_notice(&one, Texts::of(Language::En)),
            (
                "Cleanup stopped",
                "3 done · 0 skipped · 0 failed · 1 directory not processed".to_string()
            )
        );
    }

    #[test]
    fn the_notice_leaves_out_what_did_not_happen() {
        let report = report(true, &[summary(3, 0, 0, 0)], 0);

        assert_eq!(
            finish_notice(&report, Texts::of(Language::Ko)),
            (
                "정리 중단됨",
                "3건 정리 · 0건 건너뜀 · 0건 실패".to_string()
            )
        );
    }

    #[test]
    fn numbers_read_like_the_result_screen() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1000), "1,000");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(bytes(1023), "1023B");
        assert_eq!(bytes(2048), "2.0KB");
        assert_eq!(bytes(150 * 1024 * 1024), "150MB");
        // 딱 절반인 값은 화면처럼 올린다.
        assert_eq!(bytes(1280), "1.3KB");
        assert_eq!(bytes(1_310_720), "1.3MB");
        assert_eq!(bytes(102_912), "101KB");
        assert_eq!(bytes(1024), "1.0KB");
        assert_eq!(bytes(1_048_575), "1024KB");
        assert_eq!(bytes(5 * 1024_u64.pow(5)), "5120TB");
    }

    #[test]
    fn notifies_only_when_the_window_is_not_being_watched() {
        // 앞에 있는 창
        assert!(!should_notify(Some(true), Some(false), false));
        // 다른 앱을 보고 있거나 최소화했다
        assert!(should_notify(Some(false), Some(false), false));
        assert!(should_notify(Some(true), Some(true), false));
        // 창의 상태를 알 수 없으면 알린다
        assert!(should_notify(None, None, false));
        assert!(!should_notify(Some(true), None, false));
        // 앱을 끝내는 중이면 알리지 않는다
        assert!(!should_notify(Some(false), Some(false), true));
    }
}
