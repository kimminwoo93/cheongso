//! 승인된 계획을 파일 시스템에 적용한다. (FR-0000-01/03/06/07)
//!
//! 변경마다 실행 직전에 전제 조건을 다시 확인하고, 결과를 저널에 기록한다.
//! 항목 하나가 실패해도 나머지는 계속 진행한다.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::error::CoreError;
use crate::history::{
    Action, History, JournalEntry, Outcome, Run, RunDirectory, RunSummary, RunWriter, SkipReason,
    Task, move_file,
};
use crate::job::{Job, Progress, Stage};
use crate::model::Removal;
use crate::name;
use crate::plan::{DirectoryPlan, Plan};
use crate::scan::FileEntry;

/// OS 휴지통으로 보내는 동작. 테스트에서는 가짜 구현으로 바꾼다.
pub trait Trasher: Send + Sync {
    fn trash(&self, path: &Path) -> std::io::Result<()>;
}

pub struct SystemTrash;

impl Trasher for SystemTrash {
    fn trash(&self, path: &Path) -> std::io::Result<()> {
        trash::delete(path).map_err(|e| std::io::Error::other(e.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    pub run: Run,
    /// 건너뛰었거나 실패한 항목.
    pub problems: Vec<JournalEntry>,
}

/// 계획에서 실행 대상인 디렉터리.
fn active(plan: &Plan) -> impl Iterator<Item = &DirectoryPlan> {
    plan.directories
        .iter()
        .filter(|d| d.included && d.skipped.is_none())
}

/// 계획이 실행하면 제거할 파일의 수.
pub fn count_changes(plan: &Plan) -> u64 {
    active(plan)
        .filter_map(|d| d.dedupe.as_ref())
        .flat_map(|dedupe| dedupe.groups.iter().filter(|g| g.included))
        .map(|group| group.removals().count() as u64)
        .sum()
}

pub fn run(
    plan: &Plan,
    history: &History,
    trasher: &dyn Trasher,
    job: &Job,
) -> Result<RunReport, CoreError> {
    let directories = active(plan)
        .map(|d| RunDirectory {
            directory_id: d.directory_id.clone(),
            alias: d.alias.clone(),
            path: d.path.clone(),
            summary: RunSummary::default(),
        })
        .collect();
    let mut writer = history.begin(directories)?;
    let mut problems = Vec::new();
    let applied = apply(plan, &mut writer, trasher, job, &mut problems);
    // 저널을 쓰지 못해 중단됐더라도 실행은 끝난 것으로 남긴다.
    let finished = writer.finish(matches!(applied, Ok(true)));
    applied?;
    Ok(RunReport {
        run: finished?,
        problems,
    })
}

/// 계획의 변경을 차례로 수행한다. 취소로 멈췄으면 `true`.
fn apply(
    plan: &Plan,
    writer: &mut RunWriter<'_>,
    trasher: &dyn Trasher,
    job: &Job,
    problems: &mut Vec<JournalEntry>,
) -> Result<bool, CoreError> {
    let total = count_changes(plan);
    let mut done = 0;
    for directory in active(plan) {
        let Some(dedupe) = &directory.dedupe else {
            continue;
        };
        for group in dedupe.groups.iter().filter(|g| g.included) {
            // 남기기로 한 파일이 하나도 온전하지 않으면 이 그룹에서는 아무것도 제거하지 않는다.
            let keep_intact = group
                .files
                .iter()
                .any(|f| group.keep.contains(&f.path) && f.is_intact());
            for file in group.removals() {
                // 취소는 파일 하나의 처리 사이에서만 확인한다. (FR-0006-21)
                if job.is_cancelled() {
                    return Ok(true);
                }
                job.report(
                    Progress::new(Stage::Execute, &directory.alias)
                        .count(done, total)
                        .current(&file.name),
                );
                let entry = remove_duplicate(
                    writer,
                    directory,
                    &dedupe.removal,
                    file,
                    keep_intact,
                    trasher,
                )?;
                if entry.result != Outcome::Done {
                    problems.push(entry);
                }
                done += 1;
            }
        }
    }
    job.report_now(Progress::new(Stage::Execute, "").count(done, total));
    Ok(false)
}

fn failed(error: impl ToString) -> Outcome {
    Outcome::Failed {
        detail: error.to_string(),
    }
}

/// 제거 대상 하나를 처리한다. 파일을 건드리기 전에 의도를 저널에 먼저 남긴다. (NFR-0000-03)
fn remove_duplicate(
    writer: &mut RunWriter<'_>,
    directory: &DirectoryPlan,
    removal: &Removal,
    file: &FileEntry,
    keep_intact: bool,
    trasher: &dyn Trasher,
) -> Result<JournalEntry, CoreError> {
    let id = &directory.directory_id;
    let trash = || Action::Trash {
        path: file.path.clone(),
    };
    let skipped = |reason| Outcome::Skipped { reason };

    // 계획은 코어가 만들지만, 등록한 디렉터리 밖의 파일은 어떤 경우에도 건드리지 않는다.
    let Ok(relative) = file.path.strip_prefix(&directory.path) else {
        let outcome = failed("outside the registered directory");
        return writer.record(id, Task::Dedupe, trash(), outcome, file.size);
    };
    let precondition = if !keep_intact {
        Some(SkipReason::KeepChanged)
    } else if fs::symlink_metadata(&file.path).is_err() {
        Some(SkipReason::Missing)
    } else if !file.is_intact() {
        Some(SkipReason::Changed)
    } else {
        None
    };

    match removal {
        Removal::Trash => {
            if let Some(reason) = precondition {
                return writer.record(id, Task::Dedupe, trash(), skipped(reason), file.size);
            }
            let pending = writer.begin(id, Task::Dedupe, trash(), file.size)?;
            let outcome = match trasher.trash(&file.path) {
                Ok(()) => Outcome::Done,
                Err(e) => failed(e),
            };
            writer.complete(pending, outcome)
        }
        Removal::Archive { folder } => {
            // 보관 폴더 안에서 원래의 하위 경로를 유지한다.
            let mut target_dir = directory.path.clone();
            target_dir.extend(folder.split(['/', '\\']));
            // 빈 경로를 붙이면 끝에 구분자가 생겨, 보관 폴더가 링크일 때 링크를 따라가게 된다.
            if let Some(parent) = relative.parent().filter(|p| !p.as_os_str().is_empty()) {
                target_dir.push(parent);
            }
            let exists = |path: &Path| fs::symlink_metadata(path).is_ok();
            let to = name::available(&target_dir, &file.name, exists);
            let action = Action::Move {
                from: file.path.clone(),
                to: to.clone(),
            };
            if let Some(reason) = precondition {
                return writer.record(id, Task::Dedupe, action, skipped(reason), file.size);
            }
            if let Err(e) = create_dirs(writer, id, &directory.path, &target_dir) {
                return writer.record(id, Task::Dedupe, action, failed(e), file.size);
            }
            let pending = writer.begin(id, Task::Dedupe, action, file.size)?;
            let outcome = move_file(&file.path, &to);
            writer.complete(pending, outcome)
        }
    }
}

/// `root` 아래에서 `target`까지 없는 폴더를 위에서부터 만들고, 만든 폴더를 저널에 남긴다.
/// 되돌릴 때 이 실행이 만든 빈 폴더만 지우기 위해서다.
///
/// 경로 중간에 심볼릭 링크가 있으면 거부한다. 링크를 따라가면 등록한 디렉터리 밖으로
/// 파일이 옮겨질 수 있기 때문이다.
fn create_dirs(
    writer: &mut RunWriter<'_>,
    directory_id: &str,
    root: &Path,
    target: &Path,
) -> std::io::Result<()> {
    let mut dirs: Vec<&Path> = target
        .ancestors()
        .take_while(|dir| *dir != root && dir.starts_with(root))
        .collect();
    dirs.reverse();
    for dir in dirs {
        match fs::symlink_metadata(dir) {
            Ok(metadata) if metadata.is_dir() => continue,
            Ok(_) => {
                return Err(std::io::Error::other(
                    "the archive folder is a link or a file",
                ));
            }
            Err(_) => {}
        }
        let journal = |e: CoreError| std::io::Error::other(e.to_string());
        let action = Action::CreateDir {
            path: dir.to_path_buf(),
        };
        let pending = writer
            .begin(directory_id, Task::Dedupe, action, 0)
            .map_err(journal)?;
        let outcome = match fs::create_dir(dir) {
            Ok(()) => Outcome::Done,
            Err(e) => failed(&e),
        };
        let created = outcome == Outcome::Done;
        writer.complete(pending, outcome).map_err(journal)?;
        if !created {
            return Err(std::io::Error::other("could not create the archive folder"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash_cache::HashCache;
    use crate::model::Directory;
    use crate::plan::{self, PlanEdit, Target};
    use crate::preset;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use tempfile::TempDir;

    /// 휴지통 대신 임시 폴더로 옮기는 가짜.
    struct FakeTrash {
        bin: PathBuf,
        trashed: Mutex<Vec<PathBuf>>,
        fail_on: Option<&'static str>,
    }

    impl Trasher for FakeTrash {
        fn trash(&self, path: &Path) -> std::io::Result<()> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if self.fail_on == Some(name.as_str()) {
                return Err(std::io::Error::other("file is in use"));
            }
            let mut trashed = self.trashed.lock().unwrap();
            fs::rename(path, self.bin.join(format!("{}-{name}", trashed.len())))?;
            trashed.push(path.to_path_buf());
            Ok(())
        }
    }

    struct Sandbox {
        temp: TempDir,
        root: PathBuf,
        history: History,
        trash: FakeTrash,
    }

    impl Sandbox {
        /// `dir/`에 내용이 같은 a.txt, b.txt, sub/c.txt 와 다른 내용의 unique.txt 를 둔다.
        fn new() -> Self {
            let temp = TempDir::new().unwrap();
            let root = fs::canonicalize(temp.path()).unwrap().join("dir");
            fs::create_dir_all(root.join("sub")).unwrap();
            fs::create_dir_all(temp.path().join("bin")).unwrap();
            for name in ["a.txt", "b.txt", "sub/c.txt"] {
                fs::write(root.join(name), "duplicate content").unwrap();
            }
            fs::write(root.join("unique.txt"), "unique").unwrap();
            Self {
                history: History::new(temp.path().join("history")),
                trash: FakeTrash {
                    bin: temp.path().join("bin"),
                    trashed: Mutex::new(Vec::new()),
                    fail_on: None,
                },
                root,
                temp,
            }
        }

        fn plan(&self, removal: Removal) -> Plan {
            let mut preset = preset::built_ins().remove(0);
            preset.dedupe.as_mut().unwrap().removal = removal;
            let target = Target {
                directory: Directory {
                    id: "d1".into(),
                    path: self.root.clone(),
                    alias: "테스트".into(),
                    preset_id: Some(preset.id.clone()),
                    include_subdirs: true,
                },
                preset: Some(preset),
            };
            plan::create(&[target], &HashCache::in_memory(), &Job::silent()).unwrap()
        }

        fn run(&self, plan: &Plan) -> RunReport {
            run(plan, &self.history, &self.trash, &Job::silent()).unwrap()
        }

        fn exists(&self, relative: &str) -> bool {
            self.root.join(relative).exists()
        }

        fn files(&self) -> Vec<String> {
            let mut found = Vec::new();
            let mut pending = vec![self.root.clone()];
            while let Some(dir) = pending.pop() {
                for entry in fs::read_dir(dir).unwrap().flatten() {
                    if entry.file_type().unwrap().is_dir() {
                        pending.push(entry.path());
                    } else {
                        let relative = entry.path().strip_prefix(&self.root).unwrap().to_path_buf();
                        found.push(relative.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            found.sort();
            found
        }
    }

    fn archive() -> Removal {
        Removal::Archive {
            folder: "_중복".into(),
        }
    }

    fn summary(report: &RunReport) -> RunSummary {
        report.run.directories[0].summary
    }

    #[test]
    fn trashes_every_duplicate_except_the_kept_file() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        assert_eq!(count_changes(&plan), 2);

        let report = sandbox.run(&plan);

        assert_eq!(sandbox.files(), ["a.txt", "unique.txt"]);
        assert_eq!(sandbox.trash.trashed.lock().unwrap().len(), 2);
        assert!(report.problems.is_empty());
        assert_eq!(
            summary(&report),
            RunSummary {
                done: 2,
                skipped: 0,
                failed: 0,
                reclaimed_bytes: 34
            }
        );
        assert!(report.run.finished_ms.is_some());
        assert_eq!((report.run.trashed, report.run.undoable), (2, 0));
    }

    #[test]
    fn the_run_is_recorded_in_history() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Trash));

        let runs = sandbox.history.runs().unwrap();
        assert_eq!(runs, vec![report.run.clone()]);
        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].seq, 1);
        assert_eq!(
            entries[0].action,
            Action::Trash {
                path: sandbox.root.join("b.txt")
            }
        );
        assert_eq!(entries[0].result, Outcome::Done);

        let last = sandbox.history.last_runs().unwrap();
        assert_eq!(last["d1"].run_id, report.run.id);
        assert_eq!(last["d1"].summary.done, 2);
        assert_eq!(sandbox.history.entries("nope"), Err(CoreError::RunNotFound));
    }

    #[test]
    fn excluded_groups_and_directories_are_left_untouched() {
        let sandbox = Sandbox::new();
        let before = sandbox.files();

        let mut plan = sandbox.plan(Removal::Trash);
        let group_id = plan.directories[0].dedupe.as_ref().unwrap().groups[0]
            .id
            .clone();
        plan.apply(PlanEdit::Group {
            directory_id: "d1".into(),
            group_id,
            included: false,
        })
        .unwrap();
        assert_eq!(summary(&sandbox.run(&plan)).done, 0);
        assert_eq!(sandbox.files(), before);

        let mut plan = sandbox.plan(Removal::Trash);
        plan.apply(PlanEdit::Directory {
            directory_id: "d1".into(),
            included: false,
        })
        .unwrap();
        assert!(sandbox.run(&plan).run.directories.is_empty());
        assert_eq!(sandbox.files(), before);
    }

    #[test]
    fn a_file_changed_after_the_scan_is_skipped() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        fs::write(sandbox.root.join("b.txt"), "edited after the scan").unwrap();
        fs::remove_file(sandbox.root.join("sub/c.txt")).unwrap();

        let report = sandbox.run(&plan);

        assert!(sandbox.exists("b.txt"));
        assert_eq!(summary(&report).skipped, 2);
        let reasons: Vec<_> = report.problems.iter().map(|p| p.result.clone()).collect();
        assert_eq!(
            reasons,
            [
                Outcome::Skipped {
                    reason: SkipReason::Changed
                },
                Outcome::Skipped {
                    reason: SkipReason::Missing
                }
            ]
        );
    }

    #[test]
    fn nothing_is_removed_when_the_kept_file_is_no_longer_intact() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        fs::write(sandbox.root.join("a.txt"), "the kept file changed").unwrap();

        let report = sandbox.run(&plan);

        assert_eq!(
            sandbox.files(),
            ["a.txt", "b.txt", "sub/c.txt", "unique.txt"]
        );
        assert_eq!(summary(&report).skipped, 2);
        assert!(report.problems.iter().all(|p| p.result
            == Outcome::Skipped {
                reason: SkipReason::KeepChanged
            }));
    }

    #[test]
    fn a_failed_item_does_not_stop_the_rest() {
        let mut sandbox = Sandbox::new();
        sandbox.trash.fail_on = Some("b.txt");

        let report = sandbox.run(&sandbox.plan(Removal::Trash));

        assert_eq!(sandbox.files(), ["a.txt", "b.txt", "unique.txt"]);
        let result = summary(&report);
        assert_eq!((result.done, result.failed), (1, 1));
        assert_eq!(
            report.problems[0].result,
            Outcome::Failed {
                detail: "file is in use".into()
            }
        );
    }

    #[test]
    fn archiving_moves_duplicates_and_keeps_their_subfolders() {
        let sandbox = Sandbox::new();

        let report = sandbox.run(&sandbox.plan(archive()));

        assert_eq!(
            sandbox.files(),
            ["_중복/b.txt", "_중복/sub/c.txt", "a.txt", "unique.txt"]
        );
        let result = summary(&report);
        assert_eq!((result.done, result.reclaimed_bytes), (2, 0));
        assert_eq!((report.run.undoable, report.run.trashed), (2, 0));
        assert!(sandbox.trash.trashed.lock().unwrap().is_empty());
    }

    #[test]
    fn archiving_never_overwrites_an_existing_file() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(archive());
        fs::create_dir_all(sandbox.root.join("_중복")).unwrap();
        fs::write(sandbox.root.join("_중복/b.txt"), "already here").unwrap();

        sandbox.run(&plan);

        assert!(sandbox.exists("_중복/b (2).txt"));
        let untouched = fs::read_to_string(sandbox.root.join("_중복/b.txt")).unwrap();
        assert_eq!(untouched, "already here");
    }

    #[cfg(unix)]
    #[test]
    fn an_archive_folder_that_is_a_link_is_never_followed() {
        let sandbox = Sandbox::new();
        let outside = sandbox.temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, sandbox.root.join("_중복")).unwrap();
        let plan = sandbox.plan(archive());

        let report = sandbox.run(&plan);

        assert_eq!(summary(&report).failed, 2);
        assert!(sandbox.exists("b.txt") && sandbox.exists("sub/c.txt"));
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn a_change_interrupted_before_its_result_was_recorded_can_still_be_undone() {
        let sandbox = Sandbox::new();
        let before = sandbox.files();
        let report = sandbox.run(&sandbox.plan(archive()));
        // 결과 줄을 지워, 이동 직후 앱이 죽은 상황을 만든다.
        let journal = sandbox
            .temp
            .path()
            .join("history")
            .join(format!("{}.jsonl", report.run.id));
        let text = fs::read_to_string(&journal).unwrap();
        let pending_only: Vec<&str> = text
            .lines()
            .filter(|line| line.contains("\"pending\""))
            .collect();
        assert_eq!(pending_only.len() * 2, text.lines().count());
        fs::write(&journal, pending_only.join("\n")).unwrap();

        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert!(entries.iter().all(|e| e.result == Outcome::Pending));
        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 2);
        assert_eq!(sandbox.files(), before);
        assert!(!sandbox.exists("_중복"));
    }

    #[test]
    fn undo_restores_archived_files_and_removes_the_folders_it_created() {
        let sandbox = Sandbox::new();
        let before = sandbox.files();
        let report = sandbox.run(&sandbox.plan(archive()));

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(sandbox.files(), before);
        assert!(!sandbox.exists("_중복"));
        assert_eq!(undone.restored, 2);
        assert!(undone.problems.is_empty());
        assert_eq!(undone.run.undoable, 0);
        assert!(undone.run.undone_ms.is_some());
        let entries = sandbox.history.entries(&report.run.id).unwrap();
        assert!(entries.iter().all(|e| e.undone));

        // 이미 되돌린 실행을 다시 되돌려도 아무 일도 일어나지 않는다.
        let again = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();
        assert_eq!(again.restored, 0);
        assert_eq!(sandbox.files(), before);
    }

    #[test]
    fn undo_keeps_an_archive_folder_that_already_existed() {
        let sandbox = Sandbox::new();
        fs::create_dir_all(sandbox.root.join("_중복")).unwrap();
        let report = sandbox.run(&sandbox.plan(archive()));

        sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert!(sandbox.exists("_중복"));
        assert!(!sandbox.exists("_중복/sub"));
    }

    #[test]
    fn undo_does_not_overwrite_a_file_that_took_the_original_place() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(archive()));
        fs::write(sandbox.root.join("b.txt"), "a new file").unwrap();

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 1);
        assert_eq!(
            undone.problems,
            vec![crate::history::UndoProblem {
                path: sandbox.root.join("b.txt"),
                result: Outcome::Skipped {
                    reason: SkipReason::TargetExists
                }
            }]
        );
        assert_eq!(
            fs::read_to_string(sandbox.root.join("b.txt")).unwrap(),
            "a new file"
        );
        assert!(sandbox.exists("_중복/b.txt"));
        assert_eq!(undone.run.undoable, 1);
    }

    #[test]
    fn trashed_files_are_not_restored_by_undo() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Trash));

        let undone = sandbox
            .history
            .undo(&report.run.id, None, &Job::silent())
            .unwrap();

        assert_eq!(undone.restored, 0);
        assert_eq!(undone.run.trashed, 2);
        assert_eq!(sandbox.files(), ["a.txt", "unique.txt"]);
    }

    /// 파일 하나를 휴지통으로 보낸 직후 작업을 취소한다.
    struct CancellingTrash<'a> {
        inner: &'a FakeTrash,
        cancelled: Arc<AtomicBool>,
    }

    impl Trasher for CancellingTrash<'_> {
        fn trash(&self, path: &Path) -> std::io::Result<()> {
            self.inner.trash(path)?;
            self.cancelled.store(true, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn cancelling_stops_between_files_and_keeps_what_was_done() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        let cancelled = Arc::new(AtomicBool::new(false));
        let trasher = CancellingTrash {
            inner: &sandbox.trash,
            cancelled: cancelled.clone(),
        };
        let job = Job::new(cancelled, Box::new(|_| {}));

        let report = run(&plan, &sandbox.history, &trasher, &job).unwrap();

        assert!(report.run.cancelled);
        assert!(report.run.finished_ms.is_some());
        assert_eq!(summary(&report).done, 1);
        assert_eq!(sandbox.files(), ["a.txt", "sub/c.txt", "unique.txt"]);
        assert_eq!(sandbox.history.entries(&report.run.id).unwrap().len(), 1);
    }

    #[test]
    fn a_job_cancelled_before_it_starts_changes_nothing() {
        let sandbox = Sandbox::new();
        let plan = sandbox.plan(Removal::Trash);
        let job = Job::silent();
        job.cancel();

        let report = run(&plan, &sandbox.history, &sandbox.trash, &job).unwrap();

        assert!(report.run.cancelled);
        assert_eq!(summary(&report).done, 0);
        assert_eq!(sandbox.files().len(), 4);
        assert_eq!(sandbox.history.runs().unwrap().len(), 1);
    }

    #[test]
    fn a_truncated_last_journal_line_is_ignored() {
        let sandbox = Sandbox::new();
        let report = sandbox.run(&sandbox.plan(Removal::Trash));
        let journal = sandbox
            .temp
            .path()
            .join("history")
            .join(format!("{}.jsonl", report.run.id));
        let mut text = fs::read_to_string(&journal).unwrap();
        text.push_str("{\"seq\":3,\"directoryId\":\"d1\",\"tas");
        fs::write(&journal, text).unwrap();

        assert_eq!(sandbox.history.entries(&report.run.id).unwrap().len(), 2);
    }

    #[test]
    fn old_runs_beyond_the_retention_window_are_pruned() {
        let sandbox = Sandbox::new();
        let empty = Plan {
            id: "p".into(),
            created_ms: 0,
            directories: Vec::new(),
        };
        let ids: Vec<String> = (0..102).map(|_| sandbox.run(&empty).run.id).collect();
        let history_dir = sandbox.temp.path().join("history");
        let journals = || {
            fs::read_dir(&history_dir)
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
                .count()
        };
        assert_eq!(journals(), 102);

        // 모든 실행을 40일 전 것으로 바꾼다. 가장 오래된 순서가 유지되도록 간격을 둔다.
        let index = history_dir.join("index.json");
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&index).unwrap()).unwrap();
        let old = crate::scan::now_ms() - 40 * 86_400_000;
        for (offset, run) in value["runs"].as_array_mut().unwrap().iter_mut().enumerate() {
            run["startedMs"] = (old + offset as i64).into();
        }
        fs::write(&index, value.to_string()).unwrap();

        sandbox.history.prune().unwrap();

        let remaining = sandbox.history.runs().unwrap();
        assert_eq!(remaining.len(), 100);
        assert_eq!(journals(), 100);
        assert!(!remaining.iter().any(|r| r.id == ids[0] || r.id == ids[1]));
    }
}
