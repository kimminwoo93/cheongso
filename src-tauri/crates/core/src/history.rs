//! 실행 이력과 되돌리기. (FR-0000-04/05)
//!
//! 실행 하나는 `index.json`의 `Run` 한 건과 `<runId>.jsonl` 저널 파일 하나다.
//! 저널은 변경 하나를 수행할 때마다 한 줄씩 추가 기록하므로, 실행 도중 앱이 죽어도
//! 수행된 변경이 남는다. (NFR-0000-03)

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::CoreError;
use crate::job::{Job, Progress, Stage};
use crate::scan::now_ms;
use crate::settings::Retention;
use crate::store;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Task {
    Dedupe,
    Versions,
    Classify,
}

/// 코어가 파일 시스템에 가하는 변경의 전부. 영구 삭제는 없다. (FR-0000-03)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Move { from: PathBuf, to: PathBuf },
    Trash { path: PathBuf },
    CreateDir { path: PathBuf },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkipReason {
    /// 스캔 이후 파일이 사라졌다.
    Missing,
    /// 스캔 이후 파일이 바뀌었다.
    Changed,
    /// 남기기로 한 파일이 사라졌거나 바뀌어, 이 파일을 제거하면 사본이 남지 않을 수 있다.
    KeepChanged,
    /// 옮길 자리에 이미 다른 파일이 있다.
    TargetExists,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Outcome {
    /// 변경을 시작한다고 기록했지만 결과를 기록하지 못했다. 실행 도중 앱이 죽었을 때만 남는다.
    Pending,
    Done,
    Skipped {
        reason: SkipReason,
    },
    Failed {
        detail: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub seq: u64,
    pub directory_id: String,
    pub task: Task,
    pub action: Action,
    pub result: Outcome,
    /// 이 변경이 다룬 파일의 크기.
    pub bytes: u64,
    #[serde(default)]
    pub undone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub done: u64,
    pub skipped: u64,
    pub failed: u64,
    /// 휴지통으로 보내 확보한 용량. 보관 폴더로 옮긴 파일은 포함하지 않는다.
    pub reclaimed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDirectory {
    pub directory_id: String,
    pub alias: String,
    pub path: PathBuf,
    pub summary: RunSummary,
    /// 작업별 집계. 변경이 한 건이라도 기록된 작업만 들어간다. (FR-0006-23)
    #[serde(default)]
    pub tasks: Vec<TaskSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSummary {
    pub task: Task,
    pub summary: RunSummary,
}

impl RunSummary {
    fn count(&mut self, entry: &JournalEntry) {
        match (&entry.result, &entry.action) {
            (Outcome::Done, Action::Trash { .. }) => {
                self.done += 1;
                self.reclaimed_bytes += entry.bytes;
            }
            (Outcome::Done, _) => self.done += 1,
            (Outcome::Skipped { .. }, _) => self.skipped += 1,
            (Outcome::Failed { .. }, _) => self.failed += 1,
            (Outcome::Pending, _) => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub started_ms: i64,
    /// `None`이면 실행이 비정상 종료됐다.
    pub finished_ms: Option<i64>,
    pub cancelled: bool,
    pub directories: Vec<RunDirectory>,
    /// 되돌릴 수 있는 변경(이동)의 수.
    pub undoable: u64,
    /// 휴지통으로 보낸 파일 수. 앱에서 되돌릴 수 없다.
    pub trashed: u64,
    pub undone_ms: Option<i64>,
}

/// 디렉터리 리스트에 보여줄 마지막 실행 요약. (FR-0002-05)
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    pub run_id: String,
    pub finished_ms: i64,
    pub summary: RunSummary,
    /// 이 디렉터리의 변경을 되돌렸는지. 요약의 건수는 되돌리기 전 그대로다.
    pub undone: Undone,
}

/// 한 디렉터리의 변경이 얼마나 되돌려졌는지.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Undone {
    No,
    /// 되돌린 것이 있지만, 되돌리지 못한 이동이나 휴지통으로 보낸 파일이 남았다.
    Partly,
    /// 이 디렉터리의 변경을 모두 되돌렸다.
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoReport {
    pub run: Run,
    pub restored: u64,
    /// 되돌리지 못한 항목과 사유.
    pub problems: Vec<UndoProblem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoProblem {
    pub path: PathBuf,
    pub result: Outcome,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IndexFile {
    format_version: u32,
    runs: Vec<Run>,
}

pub struct History {
    dir: PathBuf,
    retention: Retention,
}

impl History {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            retention: Retention::default(),
        }
    }

    /// 이력을 남길 기간을 정한다. 정하지 않으면 기본값이다.
    pub fn with_retention(mut self, retention: Retention) -> Self {
        self.retention = retention;
        self
    }

    /// 최근 실행부터 돌려준다.
    pub fn runs(&self) -> Result<Vec<Run>, CoreError> {
        let mut runs = self.load()?;
        // 비정상 종료한 실행은 요약이 갱신되지 못했으므로 저널에서 다시 센다.
        for run in runs.iter_mut().filter(|run| run.finished_ms.is_none()) {
            if let Ok(entries) = read_journal(&self.journal_path(&run.id)) {
                run.undoable = count_undoable(&entries);
            }
        }
        runs.sort_by_key(|run| std::cmp::Reverse(run.started_ms));
        Ok(runs)
    }

    pub fn entries(&self, run_id: &str) -> Result<Vec<JournalEntry>, CoreError> {
        if !self.load()?.iter().any(|run| run.id == run_id) {
            return Err(CoreError::RunNotFound);
        }
        read_journal(&self.journal_path(run_id))
    }

    /// 디렉터리별 마지막으로 끝난 실행.
    pub fn last_runs(&self) -> Result<HashMap<String, LastRun>, CoreError> {
        let mut last = HashMap::new();
        let mut undone_runs = HashSet::new();
        for run in self.runs()?.into_iter().rev() {
            let Some(finished_ms) = run.finished_ms else {
                continue;
            };
            if run.undone_ms.is_some() {
                undone_runs.insert(run.id.clone());
            }
            for directory in run.directories {
                last.insert(
                    directory.directory_id,
                    LastRun {
                        run_id: run.id.clone(),
                        finished_ms,
                        summary: directory.summary,
                        undone: Undone::No,
                    },
                );
            }
        }
        // 되돌린 적이 있는 실행만 저널을 읽는다. 어느 디렉터리를 되돌렸는지는 저널에만 있다.
        let mut journals: HashMap<String, Vec<JournalEntry>> = HashMap::new();
        for (directory_id, run) in last.iter_mut() {
            if !undone_runs.contains(&run.run_id) {
                continue;
            }
            if !journals.contains_key(&run.run_id) {
                // 저널을 읽지 못하면 되돌렸는지 알 수 없다. 요약만 보여준다.
                let entries = read_journal(&self.journal_path(&run.run_id)).unwrap_or_default();
                journals.insert(run.run_id.clone(), entries);
            }
            run.undone = undone_state(&journals[&run.run_id], directory_id);
        }
        Ok(last)
    }

    /// 실행을 시작한다. 끝나지 않은 상태로 먼저 기록해 둔다.
    pub fn begin(&self, directories: Vec<RunDirectory>) -> Result<RunWriter<'_>, CoreError> {
        let run = Run {
            id: Uuid::new_v4().to_string(),
            started_ms: now_ms(),
            finished_ms: None,
            cancelled: false,
            directories,
            undoable: 0,
            trashed: 0,
            undone_ms: None,
        };
        fs::create_dir_all(&self.dir).map_err(|e| CoreError::storage("history", e))?;
        let journal = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(self.journal_path(&run.id))
            .map_err(|e| CoreError::storage("journal", e))?;
        self.upsert(&run)?;
        Ok(RunWriter {
            history: self,
            run,
            journal,
            seq: 0,
        })
    }

    /// 실행의 이동을 역순으로 되돌린다. 휴지통으로 보낸 항목은 되돌리지 않는다.
    /// `directory_id`가 있으면 그 디렉터리의 변경만 되돌린다. (FR-0006-24)
    pub fn undo(
        &self,
        run_id: &str,
        directory_id: Option<&str>,
        job: &Job,
    ) -> Result<UndoReport, CoreError> {
        let mut run = self
            .load()?
            .into_iter()
            .find(|run| run.id == run_id)
            .ok_or(CoreError::RunNotFound)?;
        let journal_path = self.journal_path(run_id);
        let mut entries = read_journal(&journal_path)?;
        let selected = |entry: &JournalEntry| {
            matches!(entry.result, Outcome::Done | Outcome::Pending)
                && !entry.undone
                && directory_id.is_none_or(|id| entry.directory_id == id)
        };
        let total = entries.iter().filter(|e| selected(e)).count() as u64;

        let mut restored = 0;
        let mut problems = Vec::new();
        for (done, entry) in entries.iter_mut().rev().filter(|e| selected(e)).enumerate() {
            if job.is_cancelled() {
                break;
            }
            job.report(Progress::new(Stage::Undo, "").count(done as u64, total));
            match &entry.action {
                Action::Move { from, to } => match move_back(to, from) {
                    Outcome::Done => {
                        entry.undone = true;
                        restored += 1;
                    }
                    // 결과가 기록되지 않은 이동이 실제로는 일어나지 않았다. 되돌릴 것이 없다.
                    Outcome::Skipped {
                        reason: SkipReason::Missing,
                    } if entry.result == Outcome::Pending => entry.undone = true,
                    result => problems.push(UndoProblem {
                        path: from.clone(),
                        result,
                    }),
                },
                // 이 실행이 만든 폴더는 비어 있을 때만 지운다. 비어 있지 않으면 그대로 둔다.
                Action::CreateDir { path } => {
                    if fs::remove_dir(path).is_ok() {
                        entry.undone = true;
                    }
                }
                Action::Trash { .. } => {}
            }
        }

        write_journal(&journal_path, &entries)?;
        run.undoable = count_undoable(&entries);
        run.undone_ms = Some(now_ms());
        self.upsert(&run)?;
        Ok(UndoReport {
            run,
            restored,
            problems,
        })
    }

    /// 보존 기간이 지난 이력을 지운다. 기간 안의 실행과 최근 몇 건을 모두 남긴다. (PRD-0000 Q3)
    pub fn prune(&self) -> Result<(), CoreError> {
        self.prune_keeping(None)
    }

    /// `keep`은 기간과 상관없이 남긴다. 방금 끝낸 실행이 오래 걸렸거나 시계가 바뀌어도
    /// 그 실행을 되돌릴 수 있어야 한다.
    fn prune_keeping(&self, keep: Option<&str>) -> Result<(), CoreError> {
        let runs = self.runs()?;
        let cutoff = now_ms().saturating_sub(i64::from(self.retention.days) * 86_400_000);
        let min_runs = self.retention.min_runs as usize;
        let (kept, dropped): (Vec<_>, Vec<_>) =
            runs.into_iter().enumerate().partition(|(index, run)| {
                *index < min_runs || run.started_ms >= cutoff || keep == Some(run.id.as_str())
            });
        if dropped.is_empty() {
            return Ok(());
        }
        self.save(kept.into_iter().map(|(_, run)| run).collect())?;
        for (_, run) in dropped {
            let _ = fs::remove_file(self.journal_path(&run.id));
        }
        Ok(())
    }

    /// 이력을 모두 지우고 지운 실행 수를 돌려준다. 지난 실행은 더 이상 되돌릴 수 없다.
    /// 정리된 파일은 건드리지 않는다. 목록이 손상됐어도 지울 수 있다.
    pub fn clear(&self) -> Result<usize, CoreError> {
        let listed = self.load().map(|runs| runs.len()).unwrap_or(0);
        let journals: Vec<PathBuf> = match fs::read_dir(&self.dir) {
            Ok(entries) => entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|x| x == "jsonl"))
                .collect(),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(CoreError::storage("history", e)),
        };
        if listed == 0 && journals.is_empty() {
            return Ok(0);
        }
        // 목록을 먼저 비운다. 도중에 멈춰도 목록에 없는 저널만 남는다.
        self.save(Vec::new())?;
        // 목록에 없는 저널도 지운다. 저널에는 파일 경로가 들어 있다.
        for journal in &journals {
            fs::remove_file(journal).map_err(|e| CoreError::storage("journal", e))?;
        }
        Ok(listed.max(journals.len()))
    }

    fn journal_path(&self, run_id: &str) -> PathBuf {
        self.dir.join(format!("{run_id}.jsonl"))
    }

    fn load(&self) -> Result<Vec<Run>, CoreError> {
        let file: Option<IndexFile> = store::read(&self.dir.join("index.json"))?;
        Ok(file.map(|f| f.runs).unwrap_or_default())
    }

    fn save(&self, runs: Vec<Run>) -> Result<(), CoreError> {
        let file = IndexFile {
            format_version: store::FORMAT_VERSION,
            runs,
        };
        store::write(&self.dir.join("index.json"), &file)
    }

    fn upsert(&self, run: &Run) -> Result<(), CoreError> {
        let mut runs = self.load()?;
        match runs.iter_mut().find(|r| r.id == run.id) {
            Some(slot) => *slot = run.clone(),
            None => runs.push(run.clone()),
        }
        self.save(runs)
    }
}

/// 진행 중인 실행의 저널에 변경을 기록한다.
pub struct RunWriter<'a> {
    history: &'a History,
    run: Run,
    journal: File,
    seq: u64,
}

impl RunWriter<'_> {
    pub fn run_id(&self) -> &str {
        &self.run.id
    }

    /// 파일을 건드리지 않고 끝난 항목(건너뜀 등)을 기록한다.
    pub fn record(
        &mut self,
        directory_id: &str,
        task: Task,
        action: Action,
        result: Outcome,
        bytes: u64,
    ) -> Result<JournalEntry, CoreError> {
        let pending = self.next(directory_id, task, action, bytes);
        self.complete(pending, result)
    }

    /// 변경을 수행하기 **전에** 의도를 기록한다. 수행 직후 앱이 죽어도 저널에 흔적이 남아
    /// 되돌릴 수 있다. (NFR-0000-03) 수행한 뒤 `complete`로 결과를 기록한다.
    pub fn begin(
        &mut self,
        directory_id: &str,
        task: Task,
        action: Action,
        bytes: u64,
    ) -> Result<JournalEntry, CoreError> {
        let entry = self.next(directory_id, task, action, bytes);
        self.append(&entry)?;
        Ok(entry)
    }

    /// 결과를 같은 `seq`로 한 줄 더 쓴다. 읽을 때는 마지막 줄이 이긴다.
    pub fn complete(
        &mut self,
        mut entry: JournalEntry,
        result: Outcome,
    ) -> Result<JournalEntry, CoreError> {
        entry.result = result;
        self.append(&entry)?;

        // 폴더 생성은 파일 변경을 위한 준비일 뿐이라 건수에 넣지 않는다.
        if !matches!(entry.action, Action::CreateDir { .. })
            && let Some(directory) = self
                .run
                .directories
                .iter_mut()
                .find(|d| d.directory_id == entry.directory_id)
        {
            directory.summary.count(&entry);
            let slot = match directory.tasks.iter().position(|t| t.task == entry.task) {
                Some(index) => index,
                None => {
                    directory.tasks.push(TaskSummary {
                        task: entry.task,
                        summary: RunSummary::default(),
                    });
                    directory.tasks.len() - 1
                }
            };
            directory.tasks[slot].summary.count(&entry);
            match (&entry.result, &entry.action) {
                (Outcome::Done, Action::Trash { .. }) => self.run.trashed += 1,
                (Outcome::Done, _) => self.run.undoable += 1,
                _ => {}
            }
        }
        Ok(entry)
    }

    fn next(&mut self, directory_id: &str, task: Task, action: Action, bytes: u64) -> JournalEntry {
        self.seq += 1;
        JournalEntry {
            seq: self.seq,
            directory_id: directory_id.to_string(),
            task,
            action,
            result: Outcome::Pending,
            bytes,
            undone: false,
        }
    }

    fn append(&mut self, entry: &JournalEntry) -> Result<(), CoreError> {
        let mut line = serde_json::to_vec(entry).map_err(|e| CoreError::storage("journal", e))?;
        line.push(b'\n');
        self.journal
            .write_all(&line)
            .and_then(|()| self.journal.sync_data())
            .map_err(|e| CoreError::storage("journal", e))
    }

    /// 실행을 끝낸 것으로 기록하고 오래된 이력을 정리한다.
    pub fn finish(mut self, cancelled: bool) -> Result<Run, CoreError> {
        self.run.finished_ms = Some(now_ms());
        self.run.cancelled = cancelled;
        self.history.upsert(&self.run)?;
        self.history.prune_keeping(Some(&self.run.id))?;
        Ok(self.run)
    }
}

/// 파일을 옮긴다. 대상이 이미 있으면 덮어쓰지 않는다. (FR-0000-06)
///
/// `rename`은 대상을 말없이 덮어쓰므로 쓰지 않는다. 같은 볼륨이면 하드링크를 만든 뒤
/// 원본 이름을 지운다. 링크 생성은 대상이 있으면 실패하므로 확인과 이동 사이에 끼어든
/// 파일도 덮어쓰지 않는다. 링크를 만들 수 없으면(다른 볼륨, FAT 계열) 새 파일로만
/// 복사 → 크기 확인 → 원본 제거로 옮긴다. (NFR-0005-01)
pub fn move_file(from: &Path, to: &Path) -> Outcome {
    let target_exists = || Outcome::Skipped {
        reason: SkipReason::TargetExists,
    };
    let fail = |e: std::io::Error| Outcome::Failed {
        detail: e.to_string(),
    };
    match fs::hard_link(from, to) {
        Ok(()) => {
            return match fs::remove_file(from) {
                Ok(()) => Outcome::Done,
                Err(e) => {
                    // 원본 이름을 지우지 못했으면 새 이름을 거둬 원래 상태로 둔다.
                    let _ = fs::remove_file(to);
                    fail(e)
                }
            };
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return target_exists(),
        Err(_) => {}
    }

    let mut target = match OpenOptions::new().write(true).create_new(true).open(to) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return target_exists(),
        Err(e) => return fail(e),
    };
    let copied = File::open(from).and_then(|mut source| {
        let written = std::io::copy(&mut source, &mut target)?;
        target.sync_all()?;
        let metadata = source.metadata()?;
        if written != metadata.len() {
            return Err(std::io::Error::other("copied size differs"));
        }
        // 보존 대상 선택과 되돌린 뒤의 재스캔이 수정 시각에 기대므로 그대로 옮긴다.
        if let Ok(modified) = metadata.modified() {
            let _ = target.set_modified(modified);
        }
        Ok(())
    });
    drop(target);
    match copied.and_then(|()| fs::remove_file(from)) {
        Ok(()) => Outcome::Done,
        Err(e) => {
            // 반쯤 복사된 파일을 남기지 않는다. 원본이 그대로일 때만 지운다.
            if fs::symlink_metadata(from).is_ok() {
                let _ = fs::remove_file(to);
            }
            fail(e)
        }
    }
}

fn move_back(current: &Path, original: &Path) -> Outcome {
    if fs::symlink_metadata(current).is_err() {
        return Outcome::Skipped {
            reason: SkipReason::Missing,
        };
    }
    if let Some(parent) = original.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        return Outcome::Failed {
            detail: e.to_string(),
        };
    }
    move_file(current, original)
}

fn undone_state(entries: &[JournalEntry], directory_id: &str) -> Undone {
    let moves = || {
        entries.iter().filter(move |e| {
            e.directory_id == directory_id
                && matches!(e.result, Outcome::Done | Outcome::Pending)
                && matches!(e.action, Action::Move { .. })
        })
    };
    // 휴지통으로 보낸 파일은 앱이 되돌리지 못한다. 하나라도 있으면 다 되돌린 것이 아니다.
    let trashed = entries.iter().any(|e| {
        e.directory_id == directory_id
            && e.result == Outcome::Done
            && matches!(e.action, Action::Trash { .. })
    });
    let undone = moves().filter(|e| e.undone).count();
    if undone == 0 {
        Undone::No
    } else if undone == moves().count() && !trashed {
        Undone::All
    } else {
        Undone::Partly
    }
}

fn count_undoable(entries: &[JournalEntry]) -> u64 {
    entries
        .iter()
        .filter(|e| {
            matches!(e.result, Outcome::Done | Outcome::Pending)
                && !e.undone
                && matches!(e.action, Action::Move { .. })
        })
        .count() as u64
}

fn read_journal(path: &Path) -> Result<Vec<JournalEntry>, CoreError> {
    let file = File::open(path).map_err(|e| CoreError::storage("journal", e))?;
    // 변경 하나는 시작 줄과 결과 줄 두 번 기록된다. 같은 `seq`는 마지막 줄이 이긴다.
    let mut entries: Vec<JournalEntry> = Vec::new();
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| CoreError::storage("journal", e))?;
        // 기록 도중 앱이 죽어 잘린 마지막 줄은 버린다.
        let Ok(entry) = serde_json::from_str::<JournalEntry>(&line) else {
            continue;
        };
        match entries.last_mut() {
            Some(last) if last.seq == entry.seq => *last = entry,
            _ => entries.push(entry),
        }
    }
    Ok(entries)
}

fn write_journal(path: &Path, entries: &[JournalEntry]) -> Result<(), CoreError> {
    let fail = |e: std::io::Error| CoreError::storage("journal", e);
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let mut file = File::create(&temporary).map_err(fail)?;
    for entry in entries {
        let mut line = serde_json::to_vec(entry).map_err(|e| CoreError::storage("journal", e))?;
        line.push(b'\n');
        file.write_all(&line).map_err(fail)?;
    }
    file.sync_all().map_err(fail)?;
    drop(file);
    fs::rename(&temporary, path).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(directory_id: &str, action: Action, undone: bool) -> JournalEntry {
        JournalEntry {
            seq: 0,
            directory_id: directory_id.into(),
            task: Task::Dedupe,
            action,
            result: Outcome::Done,
            bytes: 0,
            undone,
        }
    }

    fn moved(directory_id: &str, undone: bool) -> JournalEntry {
        let action = Action::Move {
            from: "a".into(),
            to: "b".into(),
        };
        entry(directory_id, action, undone)
    }

    fn trashed(directory_id: &str) -> JournalEntry {
        entry(directory_id, Action::Trash { path: "c".into() }, false)
    }

    #[test]
    fn a_directory_counts_as_undone_only_when_nothing_of_it_is_left_changed() {
        let entries = [moved("d1", true), moved("d1", true), moved("d2", false)];
        assert_eq!(undone_state(&entries, "d1"), Undone::All);
        assert_eq!(undone_state(&entries, "d2"), Undone::No);

        let entries = [moved("d1", true), moved("d1", false)];
        assert_eq!(undone_state(&entries, "d1"), Undone::Partly);
    }

    #[test]
    fn files_left_in_the_trash_make_the_undo_partial() {
        // 이동은 다 되돌렸어도 휴지통으로 보낸 파일은 그대로다.
        let entries = [moved("d1", true), trashed("d1"), trashed("d2")];
        assert_eq!(undone_state(&entries, "d1"), Undone::Partly);
        // 되돌아온 것이 하나도 없으면 되돌렸다고 하지 않는다.
        assert_eq!(undone_state(&entries, "d2"), Undone::No);

        // 다른 디렉터리의 휴지통 항목은 상관없다.
        let entries = [moved("d1", true), trashed("d2")];
        assert_eq!(undone_state(&entries, "d1"), Undone::All);
    }
}
